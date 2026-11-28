// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! Reframe to follow the person: a wide take in a tall frame enlarged to
//! fill it and moved across with the person in it, as one undo step, and
//! the moves taken off again.
//!
//! The looking runs on the project's background lane - the compiled-in
//! selfie model over a few frames a second of the clip
//! (`concat_host::reframe::look`) - and the moves land back here as keys on
//! the clip's offset across, worked out by `concat_host::reframe`. The clip
//! is named and checked again when the answer lands: a take trimmed,
//! cropped, mirrored or gone meanwhile is not moved by an answer found for
//! what it was. A project closed meanwhile stops the looking at its next
//! frame.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use concat_core::Halt;
use concat_host::reframe::{self, Refusal, Shot};
use concat_project::model;

use super::*;
use crate::i18n::{t, tf};

/// Where the person was through the clip, for the clip as it was asked.
pub(crate) struct Looked {
    asked: Shot,
    /// The timeline the clip was asked on, the one showing then.
    timeline: String,
    /// Seconds into the clip, each with the person's centre across the
    /// picture or none.
    looks: Result<Vec<(f64, Option<f64>)>, Halt>,
}

impl Studio {
    /// Starts looking for the person through video clip `id`, and reframes
    /// it to follow them when the answer comes; see the module's comment.
    pub(crate) fn reframe(&mut self, id: &str) {
        if self.reframe_busy {
            return;
        }
        let shot = match reframe::shot(self.project(), id) {
            Ok(shot) => shot,
            Err(Refusal::Animated) => {
                self.notify(&t("reframe.animated"), true);
                return;
            }
            // The menu offers the row only for a take wider than the frame.
            Err(Refusal::Missing | Refusal::NotVideo | Refusal::Unsized | Refusal::Narrow) => {
                return;
            }
        };
        let cutouts = Arc::clone(&self.host.cutouts);
        let timeline = self.project().active_timeline_id.clone();
        let epoch = crate::host::project_epoch();
        self.reframe_busy = true;
        self.notify(&t("reframe.looking"), false);
        log::info!(
            "reframe: looking for the person through {} ({:.1} s)",
            shot.clip.id,
            shot.clip.duration
        );
        crate::host::spawn_long_in_project(
            move || {
                let cancel = AtomicBool::new(false);
                let looks = cutouts.selfie().map_err(Halt::from).and_then(|segmenter| {
                    reframe::look(&segmenter, &shot, &cancel, &mut |_| {
                        // The project this is for has closed: stop at
                        // the next frame rather than look on for nobody.
                        if crate::host::project_epoch() != epoch {
                            cancel.store(true, Ordering::Relaxed);
                        }
                    })
                });
                Looked {
                    asked: shot,
                    timeline,
                    looks,
                }
            },
            |studio, _, _, looked: Looked| studio.reframe_looked(looked),
        );
    }

    fn reframe_looked(&mut self, looked: Looked) {
        self.reframe_busy = false;
        let id = looked.asked.clip.id.clone();
        let looks = match looked.looks {
            Ok(looks) => looks,
            Err(Halt::Cancelled) => return,
            Err(Halt::Failed(error)) => {
                log::warn!("reframe: could not look for the person through {id}: {error}");
                self.notify(&tf("reframe.failed", &[&error]), true);
                return;
            }
        };
        let now = match reframe::shot(self.project(), &id) {
            Ok(now) if now.same_footage(&looked.asked) => now,
            Err(Refusal::Missing) => {
                // Not on the timeline showing: another tab was opened while
                // it looked, and an edit lands only on the one on screen.
                // A clip gone from the project is let go without a word.
                let project = self.project();
                let elsewhere = project.active_timeline_id != looked.timeline
                    && project.timelines.iter().any(|timeline| {
                        timeline.id == looked.timeline && timeline.clip(&id).is_some()
                    });
                if elsewhere {
                    self.notify(&t("reframe.otherTimeline"), true);
                }
                return;
            }
            Ok(_) | Err(_) => {
                self.notify(&t("reframe.clipChanged"), true);
                return;
            }
        };
        let found = looks.iter().filter(|(_, centre)| centre.is_some()).count();
        let keys = reframe::reframe_keys(&looks, now.clip.duration, now.placement);
        if keys.is_empty() {
            log::info!(
                "reframe: no one found in {} looks through {id}",
                looks.len()
            );
            self.notify(&t("reframe.noPerson"), true);
            return;
        }
        log::info!(
            "reframe: the person found in {found} of {} looks; {} key(s) on {id}{}",
            looks.len(),
            keys.len(),
            if now.enlarges() {
                format!(", enlarged from {} to {}", now.clip.scale, now.scale)
            } else {
                String::new()
            }
        );
        match self.try_apply(reframe::reframe_command(&now, &keys)) {
            Some(Ok(_)) if now.enlarges() => self.notify(&t("reframe.doneScaled"), false),
            Some(Ok(_)) => self.notify(&t("reframe.done"), false),
            Some(Err(error)) => self.notify(&error, true),
            None => {}
        }
    }

    /// Takes the moves off video clip `id`: every key on its offset across,
    /// so it stays where it was placed. Its scale stays as the reframe left
    /// it, still filling the frame.
    pub(crate) fn unreframe(&mut self, id: &str) {
        let clear = Command::ClearClipKeys {
            clip_id: id.to_owned(),
            property: model::KeyProperty::OffsetX,
        };
        match self.try_apply(clear) {
            Some(Ok(_)) => self.notify(&t("reframe.cleared"), false),
            Some(Err(error)) => self.notify(&error, true),
            None => {}
        }
    }
}
