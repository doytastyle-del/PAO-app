// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! Read aloud: the selected titles and captions voiced, each where its
//! words begin, as one undo step.
//!
//! The reads run one after another on the project's background lane, in
//! the voice the Speech sheet has chosen. A read longer than its title is
//! read again faster, up to [`MAX_RATE`] times the sheet's pace, by a
//! voice that honours a pace (Chatterbox reads at its own); longer still,
//! it runs over and the notice says how many did. Nothing lands until
//! every read is done: a run stopped or failed part-way changes nothing.

use concat_core::Halt;
use concat_host::media::{self, MediaSummary};
use concat_project::model::{self, MediaOrigin};

use super::*;
use crate::i18n::{t, tf};

/// The fastest a read is sped up to fit its title.
pub(crate) const MAX_RATE: f32 = 1.3;

/// One title to voice: where it starts and how long it shows, in timeline
/// seconds, and its words.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Line {
    pub start: f64,
    pub duration: f64,
    pub text: String,
}

/// Where a read goes, and how fast: `rate` times the sheet's own pace,
/// running `overflow` seconds past its title's end even so.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Placement {
    pub start: f64,
    pub rate: f32,
    pub overflow: f64,
}

/// How each of `lines` is to be read, given how long each took at the
/// sheet's pace (`measured`, one per line): as it was when it fits, faster
/// by as much as it needs up to `max_rate`, and what still runs over. The
/// order is the lines'.
pub(crate) fn plan_reads(lines: &[Line], measured: &[f64], max_rate: f32) -> Vec<Placement> {
    lines
        .iter()
        .zip(measured)
        .map(|(line, &seconds)| {
            let room = line.duration.max(1e-6);
            let wanted = (seconds / room) as f32;
            let rate = wanted.clamp(1.0, max_rate.max(1.0));
            let overflow = (seconds / f64::from(rate) - room).max(0.0);
            Placement {
                start: line.start,
                rate,
                overflow: if overflow < 0.05 { 0.0 } else { overflow },
            }
        })
        .collect()
}

/// The titles of `clips` worth reading, in timeline order: a text clip's
/// words, blank ones left out.
pub(crate) fn lines_of<'a>(clips: impl IntoIterator<Item = &'a model::Clip>) -> Vec<Line> {
    let mut lines: Vec<Line> = clips
        .into_iter()
        .filter(|clip| clip.kind == model::ClipKind::Text)
        .filter_map(|clip| {
            let text = clip.text.as_ref()?.content.trim().to_owned();
            (!text.is_empty()).then_some(Line {
                start: clip.start,
                duration: clip.duration,
                text,
            })
        })
        .collect();
    lines.sort_by(|a, b| a.start.total_cmp(&b.start));
    lines
}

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
        let dirs = self.host.dirs.clone();
        let speech = std::sync::Arc::clone(&self.host.speech);
        let count = lines.len();
        self.read_aloud_busy = true;
        self.notify(&tf("readAloud.started", &[&count]), false);
        log::info!("read aloud: {count} title(s) in {model_id}, voice {voice}");
        crate::host::spawn_long_in_project(
            move || -> Result<Vec<Read>, Halt> {
                let speak = |text: &str, speed: f32| {
                    let request = concat_speech::tts::SpeakRequest {
                        model_id: model_id.clone(),
                        voice,
                        reference: None,
                        text: text.to_owned(),
                        speed,
                        project: project.clone(),
                    };
                    speech.speak(&dirs, &request, |_| {})
                };
                let mut reads = Vec::with_capacity(lines.len());
                for line in &lines {
                    let first = speak(&line.text, pace)?;
                    let plan = plan_reads(
                        std::slice::from_ref(line),
                        &[first.duration],
                        if paced { MAX_RATE } else { 1.0 },
                    );
                    let placement = &plan[0];
                    let spoken = if placement.rate > 1.0 {
                        speak(&line.text, pace * placement.rate)?
                    } else {
                        first
                    };
                    let overflow = (spoken.duration - line.duration).max(0.0);
                    reads.push(Read {
                        start: line.start,
                        overflow: if overflow < 0.05 { 0.0 } else { overflow },
                        summary: media::probe(&spoken.path)?,
                    });
                }
                Ok(reads)
            },
            |studio, _, _, result| studio.read_aloud_done(result),
        );
    }

    fn read_aloud_done(&mut self, result: Result<Vec<Read>, Halt>) {
        self.read_aloud_busy = false;
        let reads = match result {
            Ok(reads) => reads,
            Err(Halt::Cancelled) => {
                self.notify(&t("readAloud.stopped"), false);
                return;
            }
            Err(Halt::Failed(error)) => {
                log::warn!("read aloud: {error}");
                self.notify(&tf("readAloud.failed", &[&error]), true);
                return;
            }
        };
        // Every file into the bin and every clip onto the timeline as moves
        // of one gesture: one undo takes the lot back.
        let gesture = format!("read-aloud-{}", self.revision);
        let mut placed = 0;
        let mut over = 0;
        for read in reads {
            let mut item = read.summary.to_new_media();
            item.origin = Some(MediaOrigin::Speech);
            let path = item.path.clone();
            let media_id = self
                .apply_within(&gesture, Command::AddMedia { item })
                .or_else(|| {
                    self.project()
                        .media
                        .iter()
                        .find(|media| media.path == path)
                        .map(|media| media.id.clone())
                });
            let Some(media_id) = media_id else {
                continue;
            };
            if self
                .apply_within(
                    &gesture,
                    Command::AddClipAtFirstFree {
                        media_id,
                        start: read.start,
                    },
                )
                .is_some()
            {
                placed += 1;
                if read.overflow > 0.0 {
                    over += 1;
                }
            }
        }
        if let Some(session) = self.session.as_mut() {
            session.end_gesture();
        }
        if over > 0 {
            self.notify(&tf("readAloud.doneOver", &[&placed, &over]), false);
        } else {
            self.notify(&tf("readAloud.done", &[&placed]), false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(start: f64, duration: f64, text: &str) -> Line {
        Line {
            start,
            duration,
            text: text.to_owned(),
        }
    }

    #[test]
    fn a_read_that_fits_is_read_as_it_was() {
        let plan = plan_reads(&[line(1.0, 2.0, "a")], &[2.0], 1.3);
        assert_eq!(plan[0].rate, 1.0);
        assert_eq!(plan[0].overflow, 0.0);
        assert_eq!(plan[0].start, 1.0);
    }

    #[test]
    fn a_read_a_fifth_too_long_is_read_a_fifth_faster() {
        let plan = plan_reads(&[line(0.0, 2.0, "a")], &[2.4], 1.3);
        assert!((plan[0].rate - 1.2).abs() < 1e-4, "{plan:?}");
        assert_eq!(plan[0].overflow, 0.0);
    }

    #[test]
    fn a_read_far_too_long_is_capped_and_runs_over() {
        let plan = plan_reads(&[line(0.0, 2.0, "a")], &[3.2], 1.3);
        assert_eq!(plan[0].rate, 1.3);
        assert!(plan[0].overflow > 0.0, "{plan:?}");
    }

    #[test]
    fn the_plan_keeps_the_lines_order() {
        let lines = [
            line(5.0, 1.0, "b"),
            line(1.0, 1.0, "a"),
            line(9.0, 1.0, "c"),
        ];
        let plan = plan_reads(&lines, &[1.0, 1.0, 1.0], 1.3);
        let starts: Vec<f64> = plan.iter().map(|placement| placement.start).collect();
        assert_eq!(starts, [5.0, 1.0, 9.0]);
    }

    #[test]
    fn blank_titles_and_other_clips_are_not_read() {
        let mut blank = model::Clip::blank("c1", "t1", model::ClipKind::Text, "blank", 3.0, 1.0);
        blank.text = Some(model::TextStyle {
            content: "   ".into(),
            ..Default::default()
        });
        let mut said = blank.clone();
        said.id = "c2".into();
        said.start = 1.0;
        said.text = Some(model::TextStyle {
            content: " Giá chỉ 199k ".into(),
            ..Default::default()
        });
        let video = model::Clip::blank("c3", "t2", model::ClipKind::Video, "take", 0.0, 5.0);
        let lines = lines_of([&blank, &video, &said]);
        assert_eq!(lines, [line(1.0, 1.0, "Giá chỉ 199k")]);
    }
}
