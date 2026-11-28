// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah

//! What was said in a clip, as captions: the one way words heard become
//! captions, for every caller - the desktop's Captions sheet, the phone app
//! and an agent through the API - so captions look and time the same
//! whoever asked for them.
//!
//! Captions go on a caption lane, laid by one `PlaceCaptions`: one edit
//! however many there are, and one look the lane keeps, so restyling them
//! all is one `SetCaptionLook` rather than an edit to every caption.

use std::collections::BTreeMap;

use concat_project::Command;
use concat_project::model::{AppliedFilter, CaptionCue, CaptionLook, KeyEase, ParamKey, TextStyle};

/// Where a caption sits, by the sheet's row: a frame-height fraction from
/// the centre, positive down. Bottom, centre, top.
pub const CAPTION_OFFSETS: [f64; 3] = [0.35, 0.0, -0.35];

/// A caption's cap height by the sheet's row, as a fraction of the frame:
/// small, medium, large.
pub const CAPTION_SIZES: [f64; 3] = [0.04, 0.05, 0.065];

/// The shortest a caption stays up, in seconds: a word on its own is not a
/// flicker.
const SHORTEST: f64 = 0.2;

/// One stretch of speech: when it starts and ends in the clip's own
/// source, in seconds, and its words.
#[derive(Clone, Debug, PartialEq)]
pub struct Heard {
    /// Seconds into the clip's sound.
    pub start: f64,
    /// Seconds into the clip's sound.
    pub end: f64,
    /// What was said.
    pub text: String,
}

/// The cues for what was heard in a clip that starts at `clip_start` on
/// the timeline and plays at `speed`: one a stretch, where it was said and
/// never shorter than a word can be read. Stretches with no words are left
/// out.
pub fn heard_cues(heard: &[Heard], clip_start: f64, speed: f64) -> Vec<CaptionCue> {
    let speed = if speed > 0.0 { speed } else { 1.0 };
    heard
        .iter()
        .filter(|stretch| !stretch.text.trim().is_empty())
        .map(|stretch| CaptionCue {
            start: clip_start + stretch.start / speed,
            duration: ((stretch.end - stretch.start) / speed).max(SHORTEST),
            text: stretch.text.trim().to_owned(),
            effects: Vec::new(),
        })
        .collect()
}

pub use concat_project::word_look::{WORD_HIGHLIGHT, WORD_REVEAL};

/// What a caption does with its words as they are said, by the Captions
/// sheet's Word effect row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WordEffect {
    /// Nothing: the words stand as they are.
    #[default]
    None,
    /// The word being said in a colour of its own.
    Highlight,
    /// Every word said so far in a colour of its own: karaoke.
    Karaoke,
    /// A box of colour behind the word being said.
    Box,
    /// The words come in one at a time as they are said.
    Reveal,
}

impl WordEffect {
    /// Every effect, in the order the sheet lists them.
    pub const ALL: [WordEffect; 5] = [
        WordEffect::None,
        WordEffect::Highlight,
        WordEffect::Karaoke,
        WordEffect::Box,
        WordEffect::Reveal,
    ];

    /// The effect at row `row` of the sheet's list; none past its end.
    pub fn from_row(row: usize) -> WordEffect {
        WordEffect::ALL.get(row).copied().unwrap_or_default()
    }
}

/// One word said, as a caption's effect needs it: when it starts, in
/// seconds on the timeline, and the word.
#[derive(Clone, Debug, PartialEq)]
pub struct SaidWord {
    /// Seconds on the timeline.
    pub start: f64,
    /// The word, with whatever stands against it.
    pub text: String,
}

/// The smallest step between two keys: two words said at the same moment
/// still take a turn each, in order, and stay two keys - the document
/// takes keys closer than `KEY_EPSILON` for one, so a split and a merge of
/// the caption would lose a word.
const KEY_GAP: f64 = concat_project::model::KEY_EPSILON * 1.25;

/// The keys that walk a word effect's reading through a caption from
/// `start` lasting `duration` whose title says `text`, its words said as
/// `words`: one at the moment each word starts, as a fraction of the
/// caption, carrying the number the title gives that word, and one more at
/// the caption's end, one past the title's last word, so the last word's
/// turn runs to the end as the others run to the next word's start.
///
/// Words are numbered by where they stand in `text`, as the title lays
/// them out: a word the title breaks in two, at a hyphen, takes two
/// numbers, and one the title keeps with the word before - a "!" after a
/// space, a word joined by a no-break space - takes none and has no key of
/// its own. A said word not found in `text` is numbered as the next word.
/// The first key is at the caption's start; the keys rise; none for no
/// words or no length.
pub fn progress_keys(text: &str, words: &[SaidWord], start: f64, duration: f64) -> Vec<ParamKey> {
    let mut keys: Vec<ParamKey> = Vec::with_capacity(words.len() + 1);
    if !(duration.is_finite() && duration > 0.0 && start.is_finite()) {
        return keys;
    }
    let push = |keys: &mut Vec<ParamKey>, at: f64, value: f64| {
        let at = match keys.last() {
            Some(last) => at.max(last.at + KEY_GAP),
            None => 0.0,
        };
        if at <= 1.0 {
            keys.push(ParamKey {
                at,
                value,
                ease: KeyEase::LINEAR,
            });
        }
    };
    // How far into `text` the words have been found, and how many of the
    // title's words lie before that.
    let mut cursor = 0;
    let mut counted = 0;
    for word in words {
        let said = word.text.trim();
        if said.is_empty() {
            continue;
        }
        let (before, through) = match text.get(cursor..).and_then(|rest| rest.find(said)) {
            Some(offset) => {
                let begin = cursor + offset;
                cursor = begin + said.len();
                (
                    concat_text::word_count(&text[..begin]),
                    concat_text::word_count(&text[..cursor]),
                )
            }
            None => (counted, counted + concat_text::word_count(said)),
        };
        counted = through.max(counted);
        if through > before && word.start.is_finite() {
            push(
                &mut keys,
                (word.start - start) / duration,
                (before + 1) as f64,
            );
        }
    }
    if !keys.is_empty() {
        let last = concat_text::word_count(text).max(counted);
        push(&mut keys, 1.0, (last + 1) as f64);
    }
    keys
}

/// The effect `effect` puts on a caption in `look` whose title says
/// `text`, its words said as `words`, from `start` for `duration`, keyed to
/// when each word is said; None for no effect or nothing to key. A
/// highlight takes a colour the caption's own is not, one that reads on its
/// plate when it has one, and colours the part of each letter that is its
/// fill; a box takes a colour the letters read against. See
/// `concat_project::word_look`.
pub fn word_effect(
    effect: WordEffect,
    look: &TextStyle,
    text: &str,
    words: &[SaidWord],
    start: f64,
    duration: f64,
) -> Option<AppliedFilter> {
    if effect == WordEffect::None {
        return None;
    }
    let keys = progress_keys(text, words, start, duration);
    if keys.is_empty() {
        return None;
    }
    use concat_project::word_look::{box_knobs, highlight_knobs};
    let (id, mut params): (&str, Vec<(&str, f64)>) = match effect {
        WordEffect::None => return None,
        WordEffect::Highlight => (WORD_HIGHLIGHT, highlight_knobs(look)),
        WordEffect::Karaoke => {
            let mut knobs = highlight_knobs(look);
            knobs.push(("mode", 1.0));
            (WORD_HIGHLIGHT, knobs)
        }
        WordEffect::Box => (WORD_HIGHLIGHT, box_knobs(look)),
        WordEffect::Reveal => (WORD_REVEAL, vec![("fade", 25.0)]),
    };
    params.extend([("word", 1.0), ("pace", 0.0)]);
    Some(AppliedFilter {
        id: id.to_owned(),
        params: params
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
        enabled: true,
        keys: BTreeMap::from([("word".to_owned(), keys)]),
    })
}

/// A caption lane's look: the kept look where there is one (family,
/// weight, colours, stroke, shadow, background) at the sheet's size and
/// place, the bundled face otherwise. `look` is (offset from the middle,
/// size).
pub fn caption_look(look: (f64, f64), base: Option<&TextStyle>) -> CaptionLook {
    let (offset_y, font_size) = look;
    let style = match base {
        Some(base) => TextStyle {
            content: String::new(),
            font_size,
            max_width: 0.0,
            max_height: 0.0,
            // Runs are some words' looks, and these are other words.
            runs: Vec::new(),
            ..base.clone()
        },
        None => TextStyle {
            content: String::new(),
            font_family: "Hanken Grotesk".to_owned(),
            font_size,
            font_weight: 600.0,
            ..TextStyle::default()
        },
    };
    CaptionLook { style, offset_y }
}

/// `cues` laid on a new caption lane in `look` over `base`, as one edit.
/// None when no cue has words.
pub fn place_captions(
    cues: Vec<CaptionCue>,
    look: (f64, f64),
    base: Option<&TextStyle>,
) -> Option<Command> {
    let cues: Vec<CaptionCue> = cues
        .into_iter()
        .filter(|cue| !cue.text.trim().is_empty())
        .collect();
    (!cues.is_empty()).then(|| Command::PlaceCaptions {
        track_id: None,
        look: caption_look(look, base),
        cues,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(start: f64, end: f64, text: &str) -> Heard {
        Heard {
            start,
            end,
            text: text.to_owned(),
        }
    }

    #[test]
    fn a_stretch_lands_where_it_was_said_at_the_clips_speed() {
        let cues = heard_cues(
            &[heard(2.0, 4.0, " hello "), heard(5.0, 5.05, "hi")],
            10.0,
            2.0,
        );
        assert_eq!(
            (cues[0].start, cues[0].duration, cues[0].text.as_str()),
            (11.0, 1.0, "hello")
        );
        assert_eq!(cues[1].start, 12.5);
        assert_eq!(
            cues[1].duration, SHORTEST,
            "a short word stays up long enough to read"
        );
    }

    #[test]
    fn a_stretch_with_no_words_is_left_out() {
        assert!(heard_cues(&[heard(0.0, 1.0, "   ")], 0.0, 1.0).is_empty());
        assert!(place_captions(Vec::new(), (0.0, 0.05), None).is_none());
    }

    /// Placed captions are one edit on one new caption lane, each a title
    /// in the lane's look with its own words; one change to the look
    /// restyles them all and keeps their words.
    #[test]
    fn captions_are_one_lane_one_edit_and_one_look() {
        let mut editor = concat_project::Editor::new();
        let lanes = editor.project().active().tracks.len();
        let cues = heard_cues(
            &[
                heard(0.0, 1.5, "one"),
                heard(1.0, 3.0, "two"),
                heard(4.0, 5.0, "three"),
            ],
            0.0,
            1.0,
        );
        let command = place_captions(cues, (CAPTION_OFFSETS[0], CAPTION_SIZES[1]), None)
            .expect("words to place");
        let lane = editor
            .apply(command)
            .expect("placed")
            .created_id
            .expect("the lane");
        let timeline = editor.project().active();
        assert_eq!(timeline.tracks.len(), lanes + 1, "one new lane");
        let captions: Vec<_> = timeline
            .clips
            .iter()
            .filter(|clip| clip.track_id == lane)
            .collect();
        assert_eq!(captions.len(), 3);
        assert_eq!(
            captions[0].duration, 1.0,
            "the first ends where the second begins"
        );
        assert!(
            captions
                .iter()
                .all(|clip| clip.offset_y == CAPTION_OFFSETS[0])
        );

        let mut look = timeline
            .track(&lane)
            .and_then(|track| track.captions.clone())
            .expect("a caption lane");
        look.style.color = "#ffd60a".to_owned();
        look.offset_y = -0.3;
        editor
            .apply(Command::SetCaptionLook {
                track_id: lane.clone(),
                look: Some(look),
            })
            .expect("restyled");
        let timeline = editor.project().active();
        let words: Vec<(String, String, f64)> = timeline
            .clips
            .iter()
            .filter(|clip| clip.track_id == lane)
            .map(|clip| {
                let text = clip.text.as_ref().expect("a title");
                (text.content.clone(), text.color.clone(), clip.offset_y)
            })
            .collect();
        assert_eq!(
            words,
            vec![
                ("one".to_owned(), "#ffd60a".to_owned(), -0.3),
                ("two".to_owned(), "#ffd60a".to_owned(), -0.3),
                ("three".to_owned(), "#ffd60a".to_owned(), -0.3),
            ]
        );
        assert!(editor.undo(), "one undo step");
        assert!(
            editor
                .project()
                .active()
                .clips
                .iter()
                .filter(|clip| clip.track_id == lane)
                .all(|clip| clip.offset_y == CAPTION_OFFSETS[0])
        );
    }

    fn said(start: f64, text: &str) -> SaidWord {
        SaidWord {
            start,
            text: text.to_owned(),
        }
    }

    fn ats_and_values(keys: &[ParamKey]) -> Vec<(f64, f64)> {
        keys.iter().map(|key| (key.at, key.value)).collect()
    }

    /// A key at each word's start, as a fraction of the caption, carrying
    /// its number, and one past the last at the caption's end; the first
    /// at the caption's start, the keys rising.
    #[test]
    fn a_key_marks_each_word_as_it_is_said_and_one_more_the_end() {
        let words = [
            said(1.2, "Mua"),
            said(1.5, "ngay"),
            said(2.0, "hôm"),
            said(2.6, "nay"),
        ];
        let text = "Mua ngay hôm nay";
        let keys = progress_keys(text, &words, 1.0, 2.0);
        assert_eq!(keys.len(), words.len() + 1);
        assert_eq!(
            ats_and_values(&keys),
            [(0.0, 1.0), (0.25, 2.0), (0.5, 3.0), (0.8, 4.0), (1.0, 5.0)]
        );
        assert!(keys.windows(2).all(|pair| pair[0].at < pair[1].at));
        assert!(keys.iter().all(|key| (0.0..=1.0).contains(&key.at)));
        assert!(progress_keys(text, &words, 1.0, 0.0).is_empty());
        assert!(progress_keys(text, &[], 1.0, 2.0).is_empty());
    }

    /// A word the title breaks in two, at a hyphen, takes two numbers, so
    /// the next word is numbered as the title numbers it.
    #[test]
    fn a_word_the_title_breaks_in_two_takes_two_numbers() {
        let keys = progress_keys(
            "rẻ-quá nhé",
            &[said(0.0, "rẻ-quá"), said(1.0, "nhé")],
            0.0,
            2.0,
        );
        assert_eq!(ats_and_values(&keys), [(0.0, 1.0), (0.5, 3.0), (1.0, 4.0)]);
    }

    /// Punctuation the title keeps with the word before - a "!" after a
    /// space, a word held to the next by a no-break space - takes no number
    /// and no key, so the words after it are lit as they are said.
    #[test]
    fn what_the_title_keeps_with_the_word_before_takes_no_number() {
        let text = "Mua ngay ! Giá chỉ 199k";
        let words: Vec<SaidWord> = text
            .split_whitespace()
            .enumerate()
            .map(|(index, word)| said(index as f64, word))
            .collect();
        let keys = progress_keys(text, &words, 0.0, 6.0);
        assert_eq!(concat_text::word_count(text), 5);
        let values: Vec<f64> = keys.iter().map(|key| key.value).collect();
        assert_eq!(values, [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        // "Giá" is said at 3 s: word 3.
        assert!(
            ats_and_values(&keys).contains(&(0.5, 3.0)),
            "{:?}",
            ats_and_values(&keys)
        );

        // Guillemets held to their word by no-break spaces: one word, then
        // "dit-il", which the title breaks at its hyphen.
        let held = "«\u{a0}Bonjour\u{a0}» dit-il";
        let words: Vec<SaidWord> = held
            .split_whitespace()
            .enumerate()
            .map(|(index, word)| said(index as f64, word))
            .collect();
        assert_eq!(words.len(), 4, "split at the no-break spaces too");
        let keys = progress_keys(held, &words, 0.0, 4.0);
        let values: Vec<f64> = keys.iter().map(|key| key.value).collect();
        assert_eq!(values, [1.0, 2.0, 4.0], "{:?}", ats_and_values(&keys));
    }

    /// Words said at the same moment still take a turn each, in order, and
    /// stay keys the document keeps apart.
    #[test]
    fn words_said_at_once_keep_their_order() {
        let keys = progress_keys(
            "a b c",
            &[said(0.0, "a"), said(0.5, "b"), said(0.5, "c")],
            0.0,
            1.0,
        );
        let values: Vec<f64> = keys.iter().map(|key| key.value).collect();
        assert_eq!(values, [1.0, 2.0, 3.0, 4.0]);
        assert!(
            keys.windows(2)
                .all(|pair| pair[1].at - pair[0].at > concat_project::model::KEY_EPSILON)
        );
    }

    /// A word whose time is unknown still counts, so the words after it
    /// keep their numbers.
    #[test]
    fn a_word_with_no_time_still_counts() {
        let keys = progress_keys(
            "a b c",
            &[said(0.0, "a"), said(f64::NAN, "b"), said(0.5, "c")],
            0.0,
            1.0,
        );
        assert_eq!(ats_and_values(&keys), [(0.0, 1.0), (0.5, 3.0), (1.0, 4.0)]);
    }

    fn look(color: &str, stroke: f64, shadow: bool) -> TextStyle {
        TextStyle {
            color: color.to_owned(),
            stroke_width: stroke,
            stroke_color: "#000000".to_owned(),
            shadow,
            ..TextStyle::default()
        }
    }

    /// The effect takes the knobs its look suits, walks the words by its
    /// keys alone, and is none when there is nothing to key.
    #[test]
    fn a_word_effect_suits_the_captions_look() {
        use concat_project::word_look::{box_knobs, highlight_knobs};
        let words = [said(0.0, "Mua"), said(0.5, "ngay")];
        let text = "Mua ngay";
        let knob = |effect: &AppliedFilter, key: &str| effect.params.get(key).copied();
        let white_look = look("#ffffff", 0.004, true);
        let white = word_effect(WordEffect::Highlight, &white_look, text, &words, 0.0, 1.0)
            .expect("an effect");
        assert_eq!(white.id, WORD_HIGHLIGHT);
        for (key, value) in highlight_knobs(&white_look) {
            assert_eq!(knob(&white, key), Some(value), "{key}");
        }
        assert_eq!(
            knob(&white, "mode"),
            None,
            "the package's own: the word being said"
        );
        assert_eq!(
            knob(&white, "pace"),
            Some(0.0),
            "the keys walk it, not a pace"
        );
        assert_eq!(white.keys.get("word").map(Vec::len), Some(3));

        let karaoke = word_effect(WordEffect::Karaoke, &white_look, text, &words, 0.0, 1.0)
            .expect("an effect");
        assert_eq!(knob(&karaoke, "mode"), Some(1.0), "every word said so far");

        let boxed =
            word_effect(WordEffect::Box, &white_look, text, &words, 0.0, 1.0).expect("an effect");
        for (key, value) in box_knobs(&white_look) {
            assert_eq!(knob(&boxed, key), Some(value), "{key}");
        }

        let revealed = word_effect(WordEffect::Reveal, &white_look, text, &words, 0.0, 1.0)
            .expect("an effect");
        assert_eq!(revealed.id, WORD_REVEAL);

        assert!(word_effect(WordEffect::None, &white_look, text, &words, 0.0, 1.0).is_none());
        assert!(word_effect(WordEffect::Highlight, &white_look, text, &[], 0.0, 1.0).is_none());
        assert_eq!(WordEffect::from_row(4), WordEffect::Reveal);
        assert_eq!(WordEffect::from_row(9), WordEffect::None);
    }

    /// A caption placed with an effect carries it; one cut short where the
    /// next begins keeps each key at the moment it marked.
    #[test]
    fn a_placed_caption_carries_its_effect_and_a_cut_one_keeps_its_moments() {
        let words = [said(0.0, "một"), said(1.0, "hai")];
        let effect = word_effect(
            WordEffect::Highlight,
            &look("#ffffff", 0.004, true),
            "một hai",
            &words,
            0.0,
            2.0,
        )
        .expect("an effect");
        let cues = vec![
            CaptionCue {
                start: 0.0,
                duration: 2.0,
                text: "một hai".to_owned(),
                effects: vec![effect.clone()],
            },
            CaptionCue {
                start: 1.5,
                duration: 1.0,
                text: "ba".to_owned(),
                effects: Vec::new(),
            },
        ];
        let mut editor = concat_project::Editor::new();
        let lane = editor
            .apply(
                place_captions(cues, (CAPTION_OFFSETS[0], CAPTION_SIZES[1]), None).expect("words"),
            )
            .expect("placed")
            .created_id
            .expect("the lane");
        let timeline = editor.project().active();
        let mut placed: Vec<_> = timeline
            .clips
            .iter()
            .filter(|clip| clip.track_id == lane)
            .collect();
        placed.sort_by(|a, b| a.start.total_cmp(&b.start));
        assert_eq!(placed[0].duration, 1.5, "cut short where the next begins");
        assert_eq!(placed[0].video_effects.len(), 1);
        assert_eq!(placed[0].video_effects[0].id, WORD_HIGHLIGHT);
        assert_eq!(placed[0].video_effects[0].params, effect.params);
        let keys = ats_and_values(&placed[0].video_effects[0].keys["word"]);
        // "hai" at 1 s of the 1.5 s caption, and the end at 1.5 s halfway
        // from the second word to the end key.
        assert_eq!(keys.first(), Some(&(0.0, 1.0)));
        assert!(
            keys.iter()
                .any(|&(at, value)| (at - 1.0 / 1.5).abs() < 1e-9 && value == 2.0),
            "{keys:?}"
        );
        assert_eq!(keys.last().map(|&(at, _)| at), Some(1.0));
        assert!(
            (keys.last().map(|&(_, value)| value).unwrap_or(0.0) - 2.5).abs() < 1e-9,
            "{keys:?}"
        );
        assert!(placed[1].video_effects.is_empty());
    }

    /// Restyling a caption lane suits its word highlights to the new look:
    /// white captions lit yellow, restyled to dark letters on a yellow
    /// plate, are lit in a colour that reads on the plate.
    #[test]
    fn restyling_a_lane_suits_its_highlights_to_the_new_look() {
        use concat_project::Command;
        use concat_project::word_look::highlight_knobs;
        let white = look("#ffffff", 0.004, true);
        let words = [said(0.0, "Mua"), said(0.5, "ngay")];
        let effect = word_effect(WordEffect::Highlight, &white, "Mua ngay", &words, 0.0, 1.0)
            .expect("an effect");
        let cue = CaptionCue {
            start: 0.0,
            duration: 1.0,
            text: "Mua ngay".to_owned(),
            effects: vec![effect],
        };
        let mut editor = concat_project::Editor::new();
        let lane = editor
            .apply(Command::PlaceCaptions {
                track_id: None,
                look: CaptionLook {
                    style: white.clone(),
                    offset_y: 0.35,
                },
                cues: vec![cue],
            })
            .expect("placed")
            .created_id
            .expect("the lane");
        let plated = TextStyle {
            color: "#1a1a1a".to_owned(),
            background: "#ffd400".to_owned(),
            stroke_width: 0.0,
            shadow: false,
            ..white.clone()
        };
        editor
            .apply(Command::SetCaptionLook {
                track_id: lane.clone(),
                look: Some(CaptionLook {
                    style: plated.clone(),
                    offset_y: 0.35,
                }),
            })
            .expect("restyled");
        let clip = editor
            .project()
            .active()
            .clips
            .iter()
            .find(|clip| clip.track_id == lane)
            .expect("the caption")
            .clone();
        let suited = highlight_knobs(&plated);
        for (key, value) in suited {
            assert_eq!(clip.video_effects[0].params.get(key), Some(&value), "{key}");
        }
        assert_eq!(clip.video_effects[0].keys["word"].len(), 3, "the keys stay");
    }

    /// The document numbers a title's words as its layout does, so the
    /// keys a corrected caption's words carry move to the right words.
    #[test]
    fn the_document_numbers_words_as_the_layout_does() {
        for content in [
            "Mua ngay hôm nay",
            "Giá chỉ 199k, rẻ-quá!\nĐặt ngay",
            "Mua ngay ! Giá chỉ 199k",
            "«\u{a0}Bonjour\u{a0}» dit-il",
            "ok \u{200d} nhé",
            "  một   hai  ",
            "",
        ] {
            assert_eq!(
                concat_project::word_look::layout_words(content).len(),
                concat_text::word_count(content),
                "{content:?}"
            );
        }
    }
}
