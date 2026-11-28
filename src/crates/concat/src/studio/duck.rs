// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! Duck music under speech: a sound clip's level dipped wherever someone
//! speaks over it, as one undo step, and the dips taken off again.
//!
//! The listening runs on the project's background lane - Silero over the
//! stretch of every clip heard with the music (`concat_speech::silence`) -
//! and the dips land back here as keys on the clip's level, worked out by
//! `concat_host::duck`. The clips are named and checked again when the
//! answer lands: music or a voice moved, trimmed or gone meanwhile is not
//! ducked by an answer heard for what they were.

use std::sync::atomic::AtomicBool;

use concat_host::duck::{self, Dip, Voice};
use concat_project::model;

use super::*;
use crate::i18n::{t, tf};

/// What the listening heard, for the clips as they were asked.
pub(crate) struct Heard {
    clip_id: String,
    /// The clip's start and length when it was asked.
    asked: (f64, f64),
    /// The clips listened to, as they were.
    voices: Vec<Voice>,
    /// Where they speak, in timeline seconds.
    speech: Result<Vec<(f64, f64)>, String>,
}

impl Studio {
    /// Starts listening to every clip heard with sound clip `id`, and ducks
    /// it under their speech when the answer comes; see the module's
    /// comment.
    pub(crate) fn duck_under_speech(&mut self, id: &str) {
        if self.duck_busy {
            return;
        }
        let Some(clip) = self.clip(id).cloned() else {
            return;
        };
        if clip.kind != model::ClipKind::Audio {
            return;
        }
        let dip = Dip::default();
        if !dip.lowers(duck::loudest(&clip)) {
            self.notify(&t("duck.alreadyQuiet"), true);
            return;
        }
        let voices = duck::voices(self.project(), &clip.id, (dip.release, dip.attack));
        if voices.is_empty() {
            self.notify(&t("duck.noVoices"), true);
            return;
        }
        let dirs = self.host.dirs.clone();
        let asked = (clip.start, clip.duration);
        let clip_id = clip.id;
        self.duck_busy = true;
        self.notify(&t("duck.listening"), false);
        log::info!(
            "duck: listening to {} clip(s) heard with {clip_id}",
            voices.len()
        );
        crate::host::spawn_long_in_project(
            move || {
                let speech = concat_speech::silence::speech_of_voices(
                    &dirs,
                    &voices,
                    &AtomicBool::new(false),
                )
                .map_err(|halt| halt.to_string());
                Heard {
                    clip_id,
                    asked,
                    voices,
                    speech,
                }
            },
            |studio, _, _, heard: Heard| studio.duck_heard(heard),
        );
    }

    fn duck_heard(&mut self, heard: Heard) {
        self.duck_busy = false;
        let speech = match heard.speech {
            Ok(speech) => speech,
            Err(error) => {
                log::warn!(
                    "duck: could not listen to the clips heard with {}: {error}",
                    heard.clip_id
                );
                self.notify(&tf("duck.failed", &[&error]), true);
                return;
            }
        };
        let Some(clip) = self.clip(&heard.clip_id).cloned() else {
            return;
        };
        let dip = Dip::default();
        let moved = (clip.start - heard.asked.0).abs() > 1e-6
            || (clip.duration - heard.asked.1).abs() > 1e-6
            || duck::voices(self.project(), &clip.id, (dip.release, dip.attack)) != heard.voices;
        if moved {
            self.notify(&t("duck.clipChanged"), true);
            return;
        }
        // Laid over any ride the clip's volume already has, not in place of it.
        let keys = duck::duck_clip(&speech, &clip, dip);
        if keys.is_empty() {
            self.notify(&t("duck.nothing"), false);
            return;
        }
        let dips = duck::dips_on(&speech, &clip, dip);
        log::info!("duck: {dips} dip(s) under the speech over {}", clip.id);
        match self.try_apply(duck::duck_command(&clip.id, &keys)) {
            Some(Ok(_)) => self.notify(&tf("duck.done", &[&dips]), false),
            Some(Err(error)) => self.notify(&error, true),
            None => {}
        }
    }

    /// Takes the dips off sound clip `id`: every key on its level, so it
    /// plays at its own volume throughout again.
    pub(crate) fn unduck(&mut self, id: &str) {
        let clear = Command::ClearClipKeys {
            clip_id: id.to_owned(),
            property: model::KeyProperty::Volume,
        };
        match self.try_apply(clear) {
            Some(Ok(_)) => self.notify(&t("duck.cleared"), false),
            Some(Err(error)) => self.notify(&error, true),
            None => {}
        }
    }
}
