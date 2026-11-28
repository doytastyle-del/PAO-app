// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! Read aloud: the selected titles and captions voiced, each where its
//! words begin, as one undo step.
//!
//! The reads run one after another on the project's background lane, in
//! the voice the Speech sheet has chosen, which they hold from the first
//! to the last: an agent's reading through the API's servers, sharing the
//! voice, neither begins between two of them nor is cut into. A read
//! longer than its title is read again faster, up to
//! [`MAX_RATE`](concat_host::read_aloud::MAX_RATE) times the sheet's pace
//! and no faster than the voice reads, by a voice that honours a pace
//! (Chatterbox reads at its own); longer still, it runs over and the
//! notice says how many did. Nothing lands until every read is done: a
//! run stopped or failed part-way changes nothing.
//!
//! While a run reads, its row in the clip menu is its Stop, which raises
//! the run's own flag - its hold on the voice's - and so never stops a
//! read of anyone else's: an agent's reading is refused the voice while
//! the run holds it, and is stopped by a flag of its own.

use std::sync::atomic::{AtomicBool, Ordering};

use concat_core::Halt;
use concat_host::media::{self, MediaSummary};
use concat_host::read_aloud::{lines_of, max_rate, read_to_fit};
use concat_project::commands::FileCue;
use concat_project::model::MediaOrigin;

use super::*;
use crate::i18n::{t, tf};

/// One read, done: where it goes and the file it wrote.
pub(crate) struct Read {
    start: f64,
    overflow: f64,
    summary: MediaSummary,
}

impl Studio {
    /// Voices the selected titles in the Speech sheet's voice; see the
    /// module's comment.
    pub(crate) fn read_aloud_selection(&mut self) {
        if self.read_aloud_busy {
            return;
        }
        let lines = lines_of(self.selection.iter().filter_map(|id| self.clip(id)));
        if lines.is_empty() {
            self.notify(&t("readAloud.nothing"), true);
            return;
        }
        let (model_id, voice, pace) = match self.speech.batch_voice(self) {
            Ok(choice) => choice,
            Err(reason) => {
                self.notify(&reason, true);
                return;
            }
        };
        let Some(project) = self
            .session
            .as_ref()
            .map(|session| session.path().to_owned())
        else {
            return;
        };
        // A pace the voice honours: Chatterbox reads at its own.
        let paced =
            concat_speech::tts::family_of(&model_id) != concat_speech::tts::Family::Chatterbox;
        let most = if paced {
            max_rate(pace, concat_speech::tts::FASTEST)
        } else {
            1.0
        };
        // The voice, held from now until the last title is read - its wait
        // for a turn on the lane included - so no other read slips in.
        let held = match self.host.speech.lease() {
            Ok(lease) => lease,
            Err(busy) => {
                self.notify(&tf("readAloud.failed", &[&busy]), true);
                return;
            }
        };
        let stop = held.stop();
        self.read_aloud_stop = Some(Arc::clone(&stop));
        let held = Arc::new(std::sync::Mutex::new(Some(held)));
        self.read_aloud_held = Some(Arc::downgrade(&held));
        let dirs = self.host.dirs.clone();
        let count = lines.len();
        self.read_aloud_busy = true;
        self.notify(&tf("readAloud.started", &[&count]), false);
        log::info!("read aloud: {count} title(s) in {model_id}, voice {voice}");
        crate::host::spawn_long_in_project(
            move || -> Result<Vec<Read>, Halt> {
                // Taken from Studio as the run begins; gone means it was
                // stopped while it waited its turn.
                let Some(held) = held.lock().ok().and_then(|mut slot| slot.take()) else {
                    return Err(Halt::Cancelled);
                };
                let speak = |text: &str, speed: f32| {
                    let request = concat_speech::tts::SpeakRequest {
                        model_id: model_id.clone(),
                        voice,
                        reference: None,
                        text: text.to_owned(),
                        speed,
                        project: project.clone(),
                    };
                    held.speak(&dirs, &request, |_| {})
                };
                let mut reads = Vec::with_capacity(lines.len());
                for line in &lines {
                    let read = read_to_fit(line, most, |rate| {
                        let spoken = speak(&line.text, pace * rate)?;
                        let seconds = spoken.duration;
                        Ok::<_, Halt>((spoken, seconds))
                    })?;
                    reads.push(Read {
                        start: line.start,
                        overflow: read.overflow,
                        summary: media::probe(&read.spoken.path)?,
                    });
                }
                Ok(reads)
            },
            move |studio, _, _, result| studio.read_aloud_done(result, &stop),
        );
    }

    /// Whether the window's Read aloud is reading and has not been asked
    /// to stop: what turns its row in the clip menu into its Stop.
    pub(crate) fn read_aloud_stoppable(&self) -> bool {
        self.read_aloud_stop
            .as_ref()
            .is_some_and(|stop| !stop.load(Ordering::Relaxed))
    }

    /// Stops the window's Read aloud by its own flag; see the module's
    /// comment. It ends as a run stopped part-way does, saying so with
    /// nothing added, and its row comes back then; until it has, the row is
    /// greyed, as it is while any run reads. Nothing reading, or a stop
    /// already asked for, is a no-op.
    pub(crate) fn stop_read_aloud(&mut self) {
        if let Some(stop) = &self.read_aloud_stop {
            stop.store(true, Ordering::Relaxed);
        }
        // Still waiting its turn: the voice goes back now, not when the
        // run reaches a worker only to find itself stopped.
        if let Some(held) = self.read_aloud_held.take().and_then(|held| held.upgrade())
            && let Ok(mut slot) = held.lock()
        {
            slot.take();
        }
    }

    /// The end of the run whose flag is `stop`.
    fn read_aloud_done(&mut self, result: Result<Vec<Read>, Halt>, stop: &AtomicBool) {
        self.read_aloud_busy = false;
        self.read_aloud_stop = None;
        self.read_aloud_held = None;
        // Stopped as its last title was read, a run comes back whole, and
        // is stopped all the same: the person asked for nothing to be
        // added. A failure is said as one, Stop or not.
        let stopped = stop.load(Ordering::Relaxed);
        let reads = match result {
            Ok(reads) if !stopped => reads,
            Ok(_) | Err(Halt::Cancelled) => {
                self.notify(&t("readAloud.stopped"), false);
                return;
            }
            Err(Halt::Failed(error)) => {
                log::warn!("read aloud: {error}");
                self.notify(&tf("readAloud.failed", &[&error]), true);
                return;
            }
        };
        let placed = reads.len();
        let over = reads.iter().filter(|read| read.overflow > 0.0).count();
        // Every file into the bin and every clip onto the timeline as one
        // edit, the one an agent's reading lands as: one undo takes the lot
        // back.
        let files = reads
            .into_iter()
            .map(|read| {
                let mut item = read.summary.to_new_media();
                item.origin = Some(MediaOrigin::Speech);
                FileCue {
                    item,
                    start: read.start,
                }
            })
            .collect();
        if self.apply(Command::PlaceFiles { files }).is_none() {
            return;
        }
        if over > 0 {
            self.notify(&tf("readAloud.doneOver", &[&placed, &over]), false);
        } else {
            self.notify(&tf("readAloud.done", &[&placed]), false);
        }
    }
}
