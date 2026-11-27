// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! Audio › Cut silences: the pauses of the selected take cut out.
//!
//! The listening runs on the project's background lane - Silero over the
//! stretch of the file the clip shows (`concat_speech::silence`) - and the
//! cut lands back here as one `keepSpans` edit, the lane closed up behind
//! it. The clip is named by id and checked again when the answer lands:
//! a clip moved, trimmed or gone meanwhile is not cut by an answer heard
//! for what it was.

use std::sync::atomic::AtomicBool;

use concat_project::model;
use concat_speech::silence::{self, Listen};

use super::*;
use crate::i18n::{t, tf};

/// What the listening heard, for the clip as it was asked.
pub(crate) struct Heard {
    clip_id: String,
    /// The clip's stretch of its file when it was asked: the answer is
    /// for that and nothing else.
    asked: (f64, f64),
    keep: Result<Vec<(f64, f64)>, String>,
}

impl Studio {
    /// Starts listening to the selected video or sound clip, and cuts its
    /// silences when the answer comes: pauses of `min_silence` seconds or
    /// more go, `pad` seconds of air stay either side of the speech.
    pub(crate) fn cut_silences(&mut self, min_silence: f64, pad: f64) {
        if self.silence_busy {
            return;
        }
        let Some(clip) = self.sole_selection().and_then(|id| self.clip(&id).cloned()) else {
            return;
        };
        if !matches!(clip.kind, model::ClipKind::Video | model::ClipKind::Audio) {
            return;
        }
        let Some(item) = self
            .project()
            .media
            .iter()
            .find(|item| item.id == clip.media_id)
        else {
            return;
        };
        if !item.has_audio {
            self.notify(&t("silence.noSound"), true);
            return;
        }
        if clip.speed_curve.is_some() || clip.speed <= 0.0 {
            self.notify(&t("silence.speedCurve"), true);
            return;
        }
        let listen = Listen {
            path: item.path.clone().into(),
            audio_stream: clip.audio_stream,
            source_start: clip.source_start,
            window: clip.duration * clip.speed,
        };
        let asked = (listen.source_start, listen.window);
        let dirs = self.host.dirs.clone();
        let clip_id = clip.id.clone();
        self.silence_busy = true;
        log::info!(
            "silence: listening to {clip_id} ({:.1} s), pauses from {min_silence:.2} s, {pad:.2} s of air",
            listen.window
        );
        crate::host::spawn_long_in_project(
            move || {
                let keep = silence::speech_spans_of(&dirs, &listen, &AtomicBool::new(false))
                    .map(|speech| {
                        let window = (listen.source_start, listen.source_start + listen.window);
                        silence::keep_spans(&speech, window, min_silence, pad)
                    })
                    .map_err(|halt| halt.to_string());
                Heard {
                    clip_id,
                    asked,
                    keep,
                }
            },
            |studio, _, _, heard: Heard| studio.silences_heard(heard),
        );
    }

    fn silences_heard(&mut self, heard: Heard) {
        self.silence_busy = false;
        let spans = match heard.keep {
            Ok(spans) => spans,
            Err(error) => {
                log::warn!("silence: could not listen to {}: {error}", heard.clip_id);
                self.notify(&tf("silence.failed", &[&error]), true);
                return;
            }
        };
        let Some(clip) = self.clip(&heard.clip_id).cloned() else {
            return;
        };
        let now = (clip.source_start, clip.duration * clip.speed);
        let moved = (now.0 - heard.asked.0).abs() > 1e-6 || (now.1 - heard.asked.1).abs() > 1e-6;
        if moved {
            self.notify(&t("silence.clipChanged"), true);
            return;
        }
        let pauses = cuts_in(&spans, (now.0, now.0 + now.1));
        if pauses == 0 {
            self.notify(&t("silence.nothing"), false);
            return;
        }
        log::info!("silence: cutting {pauses} pause(s) out of {}", clip.id);
        if self
            .try_apply(Command::KeepSpans {
                clip_id: clip.id,
                spans,
                ripple: true,
            })
            .is_some_and(|applied| applied.is_ok())
        {
            self.notify(&tf("silence.cutDone", &[&pauses]), false);
        }
    }
}

/// How many stretches of `window` the `kept` spans leave out: the pauses
/// a cut takes away, counting a head and a tail.
fn cuts_in(kept: &[(f64, f64)], window: (f64, f64)) -> usize {
    const EDGE: f64 = 1e-3;
    if kept.is_empty() {
        return 0;
    }
    let mut cuts = 0;
    let mut at = window.0;
    for &(start, end) in kept {
        if start - at > EDGE {
            cuts += 1;
        }
        at = at.max(end);
    }
    if window.1 - at > EDGE {
        cuts += 1;
    }
    cuts
}

#[cfg(test)]
mod tests {
    use super::cuts_in;

    #[test]
    fn the_pauses_a_cut_takes_out_are_counted_head_and_tail_included() {
        assert_eq!(cuts_in(&[(0.0, 10.0)], (0.0, 10.0)), 0);
        assert_eq!(cuts_in(&[], (0.0, 10.0)), 0);
        assert_eq!(cuts_in(&[(1.0, 3.0), (5.0, 9.0)], (0.0, 10.0)), 3);
        assert_eq!(cuts_in(&[(0.0, 3.0), (5.0, 10.0)], (0.0, 10.0)), 1);
        assert_eq!(cuts_in(&[(12.0, 13.0)], (10.0, 20.0)), 2);
    }
}
