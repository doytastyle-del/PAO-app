// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! Read aloud: which titles are voiced, where each read lands and how
//! fast, for every caller - the window's Read aloud and an agent through
//! the API - so a voice fits its title the same whoever asked for it.
//!
//! A title is read where its words begin. A read longer than its title is
//! read again faster, up to [`MAX_RATE`] times the pace asked for and no
//! faster than the voice reads ([`max_rate`]), by a voice that honours a
//! pace; longer still, it runs over its title's end by what
//! [`Fitted::overflow`] says. A script, a voice-over in words of its own
//! ([`Line::script`]), is read once where it is to start. Nothing here
//! speaks: the caller hands [`read_to_fit`] the speaking.

use concat_project::model;

/// The fastest a read is sped up to fit its title.
pub const MAX_RATE: f32 = 1.3;

/// The most a read at `pace`, 1 being the voice's own, is sped up to fit
/// its title: [`MAX_RATE`] times, short of `fastest`, the quickest pace
/// the voice reads at - asked for more, it reads no faster, and the rate a
/// read is said to be sped up by would not be the one heard. 1, a read
/// asked for once, at `fastest` itself.
pub fn max_rate(pace: f32, fastest: f32) -> f32 {
    (fastest / pace).clamp(1.0, MAX_RATE)
}

/// How far past its title's end a read may run and still be taken to fit:
/// a few hundredths of a second nobody hears.
const NEAR_ENOUGH: f64 = 0.05;

/// One title to voice, or a script.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// The title's clip; `None` for a script, which is no title's words.
    pub clip_id: Option<String>,
    /// Where it starts, in seconds on the timeline: where its read lands.
    pub start: f64,
    /// How long it shows, in seconds: the room its read has. A script's is
    /// endless, so it is read once, at the pace asked for.
    pub duration: f64,
    /// Its words.
    pub text: String,
}

impl Line {
    /// A script read from `start`: no title's words, and all the room it
    /// needs, however long it runs.
    pub fn script(start: f64, text: &str) -> Line {
        Line {
            clip_id: None,
            start,
            duration: f64::INFINITY,
            text: text.to_owned(),
        }
    }
}

/// Where a read goes, and how fast.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    /// Where it starts, in seconds on the timeline.
    pub start: f64,
    /// How many times the pace asked for it is read at.
    pub rate: f32,
    /// Seconds it runs past its title's end even so.
    pub overflow: f64,
}

/// How each of `lines` is to be read, given how long each took at the
/// pace asked for (`measured`, one per line): as it was when it fits,
/// faster by as much as it needs up to `max_rate`, and what still runs
/// over. The order is the lines'.
pub fn plan_reads(lines: &[Line], measured: &[f64], max_rate: f32) -> Vec<Placement> {
    lines
        .iter()
        .zip(measured)
        .map(|(line, &seconds)| {
            let room = line.duration.max(1e-6);
            let wanted = (seconds / room) as f32;
            let rate = wanted.clamp(1.0, max_rate.max(1.0));
            Placement {
                start: line.start,
                rate,
                overflow: past(seconds / f64::from(rate), room),
            }
        })
        .collect()
}

/// The titles of `clips` worth reading, in timeline order: a text clip's
/// words, blank ones left out.
pub fn lines_of<'a>(clips: impl IntoIterator<Item = &'a model::Clip>) -> Vec<Line> {
    let mut lines: Vec<Line> = clips
        .into_iter()
        .filter(|clip| clip.kind == model::ClipKind::Text)
        .filter_map(|clip| {
            let text = clip.text.as_ref()?.content.trim().to_owned();
            (!text.is_empty()).then(|| Line {
                clip_id: Some(clip.id.clone()),
                start: clip.start,
                duration: clip.duration,
                text,
            })
        })
        .collect();
    lines.sort_by(|a, b| a.start.total_cmp(&b.start));
    lines
}

/// A line read to fit its title.
#[derive(Clone, Debug, PartialEq)]
pub struct Fitted<T> {
    /// What the speaking handed back for the read kept.
    pub spoken: T,
    /// How many times the pace asked for it was read at: 1 when it fitted
    /// as it was.
    pub rate: f32,
    /// Seconds it runs past its title's end even so; 0 when it fits.
    pub overflow: f64,
}

/// Reads `line` to fit its title: once at the pace asked for and, when
/// that runs long, again faster by as much as it needs, up to `max_rate`.
/// `speak` reads the line's words at a rate - a multiple of the pace
/// asked for - and hands back what it made and how many seconds it lasts.
/// A voice that reads at its own pace is given a `max_rate` of 1, and is
/// asked once.
pub fn read_to_fit<T, E>(
    line: &Line,
    max_rate: f32,
    mut speak: impl FnMut(f32) -> Result<(T, f64), E>,
) -> Result<Fitted<T>, E> {
    let (first, seconds) = speak(1.0)?;
    let rate = plan_reads(std::slice::from_ref(line), &[seconds], max_rate)[0].rate;
    let (spoken, seconds) = if rate > 1.0 {
        speak(rate)?
    } else {
        (first, seconds)
    };
    Ok(Fitted {
        spoken,
        rate,
        overflow: past(seconds, line.duration),
    })
}

/// How far `seconds` of speech runs past `room`, nothing when it is near
/// enough to fit.
fn past(seconds: f64, room: f64) -> f64 {
    let over = (seconds - room).max(0.0);
    if over < NEAR_ENOUGH { 0.0 } else { over }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(start: f64, duration: f64, text: &str) -> Line {
        Line {
            clip_id: Some(format!("c{start}")),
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
    fn a_read_is_sped_up_no_further_than_the_voice_reads() {
        assert_eq!(max_rate(1.0, 2.0), MAX_RATE);
        assert_eq!(max_rate(0.5, 2.0), MAX_RATE);
        let quick = max_rate(1.8, 2.0);
        assert!((quick - 2.0 / 1.8).abs() < 1e-6, "{quick}");
        assert_eq!(max_rate(2.0, 2.0), 1.0, "read once at the fastest");
        let mut asked = Vec::new();
        let read = read_to_fit(&line(0.0, 1.0, "a"), quick, voice(3.0, &mut asked)).expect("read");
        assert_eq!(read.rate, quick, "the rate said is the rate asked for");
        assert!(
            read.overflow > 0.0,
            "and what still runs over is said: {read:?}"
        );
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
        assert_eq!(
            lines,
            [Line {
                clip_id: Some("c2".to_owned()),
                ..line(1.0, 1.0, "Giá chỉ 199k")
            }]
        );
    }

    /// A voice that reads in proportion to its rate: `seconds` long at the
    /// pace asked for. Each ask is kept.
    fn voice(seconds: f64, asked: &mut Vec<f32>) -> impl FnMut(f32) -> Result<(f32, f64), ()> {
        move |rate| {
            asked.push(rate);
            Ok((rate, seconds / f64::from(rate)))
        }
    }

    #[test]
    fn a_read_that_runs_long_is_read_again_faster_and_then_fits() {
        let mut asked = Vec::new();
        let read =
            read_to_fit(&line(0.0, 2.0, "a"), MAX_RATE, voice(2.4, &mut asked)).expect("read");
        assert_eq!(asked.len(), 2, "once at the pace, once faster: {asked:?}");
        assert!((read.rate - 1.2).abs() < 1e-4, "{read:?}");
        assert_eq!(read.spoken, read.rate, "the faster read is the one kept");
        assert_eq!(read.overflow, 0.0);
    }

    #[test]
    fn a_read_that_fits_is_asked_for_once() {
        let mut asked = Vec::new();
        let read =
            read_to_fit(&line(0.0, 3.0, "a"), MAX_RATE, voice(2.0, &mut asked)).expect("read");
        assert_eq!(asked, [1.0]);
        assert_eq!((read.rate, read.overflow), (1.0, 0.0));
    }

    #[test]
    fn a_script_is_read_once_at_the_pace_asked_for_however_long_it_runs() {
        let mut asked = Vec::new();
        let script = Line::script(2.5, "Giảm 50% hôm nay");
        let read = read_to_fit(&script, MAX_RATE, voice(40.0, &mut asked)).expect("read");
        assert_eq!(asked, [1.0]);
        assert_eq!((read.rate, read.overflow), (1.0, 0.0));
        assert_eq!((script.clip_id, script.start), (None, 2.5));
    }

    #[test]
    fn a_voice_at_its_own_pace_is_read_once_and_says_how_far_it_runs_over() {
        let mut asked = Vec::new();
        let read = read_to_fit(&line(0.0, 2.0, "a"), 1.0, voice(2.5, &mut asked)).expect("read");
        assert_eq!(asked, [1.0]);
        assert_eq!(read.rate, 1.0);
        assert!((read.overflow - 0.5).abs() < 1e-9, "{read:?}");
    }

    #[test]
    fn a_failed_read_is_the_speakings_error() {
        let read = read_to_fit(&line(0.0, 2.0, "a"), MAX_RATE, |_| {
            Err::<((), f64), _>("no voice")
        });
        assert_eq!(read, Err("no voice"));
    }
}
