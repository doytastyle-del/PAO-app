// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah

//! A transcription in a process of its own: the [`concat_worker::Job`] the
//! window hands its captions to on a desktop.
//!
//! whisper.cpp is native code, and when it fails it does not return an
//! error: a transcription that overran its stack closed the editor with
//! STATUS_STACK_BUFFER_OVERRUN (#673), and others closed it outright (#736,
//! #715), taking unsaved work along. In a worker the same failure costs the
//! captions one run and the editor nothing: the sheet says the
//! transcription stopped, and the person can try a smaller model.
//!
//! A worker that dies is not run again: whisper fails the same way on the
//! same sound, and a second crash is only a second wait. The model is
//! loaded per run, the price of the worker's separate memory; a phone, which
//! starts no worker, keeps it loaded between runs as before.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use concat_core::Halt;
use concat_host::AppDirs;
use concat_worker::{Context, Event, Policy};
use serde::{Deserialize, Serialize};

use crate::JobStage;
use crate::transcribe::{Segment, TranscribeRequest, Transcriber};

/// The transcription job, as the worker table names it.
pub struct Transcribe;

/// What a worker needs to hear a clip: where the models are, and what to
/// hear.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Order {
    /// [`AppDirs::config`].
    pub config: PathBuf,
    /// [`AppDirs::data`], where the models are.
    pub data: PathBuf,
    /// The clip's sound, and the model and language to hear it with.
    pub request: TranscribeRequest,
}

impl concat_worker::Job for Transcribe {
    const NAME: &'static str = "transcribe";
    type Request = Order;
    type Progress = JobStage;
    type Output = Vec<Segment>;

    fn run(order: Order, context: &Context<JobStage>) -> Result<Vec<Segment>, Halt> {
        let dirs = AppDirs {
            config: order.config,
            data: order.data,
        };
        // The window's cancel reaches the worker as its stop flag, and that
        // flag is the run's own: whisper looks at it as it hears, and one
        // raised before the run began ends it there. A thread that passed
        // it on to the transcriber's lost one raised before the run had
        // claimed the transcriber.
        let report = context.reporter();
        Transcriber::new().transcribe_stopped_by(
            &dirs,
            &order.request,
            context.cancel_handle(),
            move |stage| report(&stage),
        )
    }

    /// whisper reports once per thirty seconds of sound, and on a slow CPU
    /// with a large model thirty seconds takes minutes.
    fn quiet(_last: Option<&JobStage>) -> Duration {
        Duration::from_secs(15 * 60)
    }
}

/// The window's side: hears `request` in a worker of `program`, reporting
/// each stage, and hands back what was heard. `None` when no worker could
/// be started, and the caller transcribes in its own process.
///
/// Stopped by `stop`: a flag the caller made for this run alone and keeps,
/// raised to cancel it. The worker is told within a tenth of a second of
/// its being raised - while the worker is still starting, too - and killed
/// if it does not stop in time. Nothing here lowers it, so a cancel is
/// never lost to the run it was raised for, nor reaches any other.
pub fn transcribe(
    program: &Path,
    dirs: &AppDirs,
    request: &TranscribeRequest,
    stop: &AtomicBool,
    mut progress: impl FnMut(JobStage),
) -> Option<Result<Vec<Segment>, Halt>> {
    let order = Order {
        config: dirs.config.clone(),
        data: dirs.data.clone(),
        request: request.clone(),
    };
    let heard =
        concat_worker::run::<Transcribe>(program, &order, &Policy::once(), stop, |event| {
            if let Event::Progress(stage) = event {
                progress(stage);
            }
        })?;
    Some(heard.map_err(|halt| match halt {
        Halt::Failed(why) if why.contains("stopped each time") => Halt::Failed(format!(
            "The transcription stopped unexpectedly. A smaller model may get through: {why}"
        )),
        other => other,
    }))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::transcribe::tests::{
        a_clip_under_a_folder_named_cancelled, a_second_of_tone, speech_was_looked_for,
    };

    /// The order a worker is handed for a second of tone, with a stand-in
    /// where the model would be - a run gets as far as loading the model,
    /// which fails - and the folders it is under.
    fn a_tone_to_hear(tag: &str) -> (PathBuf, AppDirs, Order) {
        let (scratch, dirs, request) = a_clip_under_a_folder_named_cancelled(tag);
        a_second_of_tone(&request);
        let order = Order {
            config: dirs.config.clone(),
            data: dirs.data.clone(),
            request,
        };
        (scratch, dirs, order)
    }

    /// The job as its worker runs it, on the flag the worker is handed:
    /// raised before the run began - the window's cancel landing as the
    /// worker started - it ends the run before anything is read.
    #[test]
    fn a_worker_told_to_stop_as_it_starts_reads_nothing() {
        let (scratch, _, order) = a_tone_to_hear("apart-starting");
        let said = Arc::new(Mutex::new(Vec::new()));
        let into = Arc::clone(&said);
        let stopped = concat_worker::run_here::<Transcribe>(
            order,
            Arc::new(AtomicBool::new(true)),
            move |stage| {
                into.lock().expect("the reports").push(*stage);
            },
        );
        assert_eq!(stopped, Err(Halt::Cancelled));
        assert!(
            said.lock().expect("the reports").is_empty(),
            "nothing was read"
        );
        let _ = std::fs::remove_dir_all(&scratch);
    }

    /// Raised as the run reads, the worker's flag stops it at its next
    /// look, once the sound is in - before the speech is looked for, let
    /// alone the model loaded - and not after a thread watching the flag
    /// has got round to passing it on.
    #[test]
    fn a_worker_told_to_stop_as_it_reads_loads_no_model() {
        let (scratch, dirs, order) = a_tone_to_hear("apart-reading");
        let stop = Arc::new(AtomicBool::new(false));
        let said = Arc::new(Mutex::new(Vec::new()));
        let (stopper, into) = (Arc::clone(&stop), Arc::clone(&said));
        let stopped = concat_worker::run_here::<Transcribe>(order, stop, move |stage| {
            into.lock().expect("the reports").push(*stage);
            if *stage == JobStage::Reading {
                stopper.store(true, Ordering::Relaxed);
            }
        });
        assert_eq!(stopped, Err(Halt::Cancelled));
        assert_eq!(
            *said.lock().expect("the reports"),
            [JobStage::Reading],
            "no load was begun"
        );
        assert!(
            !speech_was_looked_for(&dirs),
            "nor was the speech looked for"
        );
        let _ = std::fs::remove_dir_all(&scratch);
    }

    /// Left alone, the worker's run reports each stage it reaches and ends
    /// as the run does: here the stand-in model will not load, and that is
    /// what it hands back.
    #[test]
    fn a_worker_left_alone_reports_as_it_goes_and_says_how_it_ended() {
        let (scratch, dirs, order) = a_tone_to_hear("apart-alone");
        let said = Arc::new(Mutex::new(Vec::new()));
        let into = Arc::clone(&said);
        let ended = concat_worker::run_here::<Transcribe>(
            order,
            Arc::new(AtomicBool::new(false)),
            move |stage| {
                into.lock().expect("the reports").push(*stage);
            },
        );
        let failed = ended.expect_err("a stand-in is no model");
        assert!(
            failed
                .failure()
                .is_some_and(|why| why.contains("could not load the model")),
            "{failed:?}"
        );
        assert_eq!(
            *said.lock().expect("the reports"),
            [JobStage::Reading, JobStage::Loading]
        );
        assert!(speech_was_looked_for(&dirs), "the speech was looked for");
        let _ = std::fs::remove_dir_all(&scratch);
    }
}
