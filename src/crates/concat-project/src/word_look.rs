// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! A word highlight's colours, suited to the title it lights.
//!
//! The word highlight package lights the word being said by repainting the
//! fill of its letters, or by laying a box behind it, in a colour the
//! caption itself is not. Which colour, and which of a letter's paint is
//! its fill, follow from the title's look: the highlight must stand apart
//! from the letters it replaces and, on a plate, read against the plate;
//! the fill is told from the outline or the shadow by how light each is.
//! The knobs are worked out here, once for a caption as it is placed and
//! again when its lane's look changes, so a highlight that suited white
//! letters does not vanish into the yellow plate they are restyled onto.

use crate::model::{AppliedFilter, TextStyle};

/// The package that lights a title's words as they are said.
pub const WORD_HIGHLIGHT: &str = "concat.word-highlight";

/// The package that brings a title's words in as they are said.
pub const WORD_REVEAL: &str = "concat.word-appear";

/// `#ffd60a`, packed as a colour knob holds it: red in the top byte, alpha
/// in the bottom.
const YELLOW: f64 = 4_292_217_599.0;
/// `#39ff6a`.
const GREEN: f64 = 973_040_383.0;
/// `#00e5ff`.
const CYAN: f64 = 15_073_279.0;
/// `#ff2d55`.
const RED: f64 = 4_281_161_215.0;
/// `#2d7bff`.
const BLUE: f64 = 763_101_183.0;
/// `#ffffff`.
const WHITE: f64 = 4_294_967_295.0;
/// `#111111`.
const BLACK: f64 = 286_331_391.0;

/// The colours a highlight may take, in the order they are tried.
const HIGHLIGHTS: [f64; 7] = [YELLOW, GREEN, CYAN, RED, BLUE, WHITE, BLACK];

/// The colours a box behind a word may take, in the order they are tried.
const BOXES: [f64; 5] = [RED, BLUE, YELLOW, BLACK, WHITE];

/// How far apart two colours must be, straight across red, green and blue,
/// for the one to read as a different colour from the other.
const APART: f64 = 0.4;

/// How far apart two colours' lightness must be for the one to read
/// against the other: a word on a plate, letters on a box.
const AGAINST: f64 = 0.3;

/// The split the package's light and dark letters are told apart at, and
/// how soft it is, when nothing better is known: the band from 0.25 to 0.6.
const SPLIT: f64 = 0.425;
const SOFT: f64 = 0.175;

/// A `#rrggbb` or `#rrggbbaa` colour's channels and alpha, 0..1; None for
/// anything else, an empty string among it.
fn rgba(hex: &str) -> Option<[f64; 4]> {
    let hex = hex.trim().strip_prefix('#')?;
    if !(hex.len() == 6 || hex.len() == 8) || !hex.is_ascii() {
        return None;
    }
    let byte = |at: usize| {
        u8::from_str_radix(hex.get(at..at + 2)?, 16)
            .ok()
            .map(|b| f64::from(b) / 255.0)
    };
    let alpha = if hex.len() == 8 { byte(6)? } else { 1.0 };
    Some([byte(0)?, byte(2)?, byte(4)?, alpha])
}

/// A packed colour knob's channels, 0..1.
fn unpacked(packed: f64) -> [f64; 3] {
    let packed = packed as u32;
    let byte = |shift: u32| f64::from((packed >> shift) & 0xff) / 255.0;
    [byte(24), byte(16), byte(8)]
}

/// How light a colour reads, as the package tells light letters from dark:
/// its brightest channel.
fn lightness([r, g, b]: [f64; 3]) -> f64 {
    r.max(g).max(b)
}

/// How bright a colour looks, by Rec. 709's weights: what one colour read
/// against another turns on.
fn luma([r, g, b]: [f64; 3]) -> f64 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// The title's letters and its plate, when it has one that shows.
fn colours(style: &TextStyle) -> ([f64; 3], Option<[f64; 3]>) {
    let fill = rgba(&style.color).map_or([1.0; 3], |[r, g, b, _]| [r, g, b]);
    let plate = rgba(&style.background)
        .filter(|[.., alpha]| *alpha > 0.05)
        .map(|[r, g, b, _]| [r, g, b]);
    (fill, plate)
}

/// Every colour the title's letters are drawn in: its own and each of
/// its words styled apart in a colour of their own.
fn letter_colours(style: &TextStyle, fill: [f64; 3]) -> Vec<[f64; 3]> {
    std::iter::once(fill)
        .chain(style.runs.iter().filter_map(|run| {
            let [r, g, b, _] = rgba(run.style.color.as_deref()?)?;
            Some([r, g, b])
        }))
        .collect()
}

/// The first of `candidates` that `fits`, by how well it fits: the first
/// that fits fully, else the one that comes closest.
fn first_fitting(candidates: &[f64], fits: impl Fn([f64; 3]) -> f64) -> f64 {
    let mut best = (f64::MIN, candidates[0]);
    for &candidate in candidates {
        let score = fits(unpacked(candidate));
        if score >= 0.0 {
            return candidate;
        }
        if score > best.0 {
            best = (score, candidate);
        }
    }
    best.1
}

/// Which of a letter's paint is its fill, as the package's knobs say it:
/// `ink` 0 the light fill inside a darker outline or over the shadow, 1 the
/// dark fill inside a lighter outline, 2 the whole word; `measure` 0 by
/// the brightest channel, 1 by luminance, whichever sets the fill and the
/// outline further apart (a blue fill and a black outline, a red fill and
/// a white one); `split` and `soft` where between the two the package
/// draws the line, halfway between the fill's and the outline's.
fn ink(style: &TextStyle, fill: [f64; 3]) -> [f64; 4] {
    let edge = if style.stroke_width > 0.0 {
        Some(rgba(&style.stroke_color).map_or([0.0; 3], |[r, g, b, _]| [r, g, b]))
    } else if style.shadow {
        // The shadow is black.
        Some([0.0; 3])
    } else {
        None
    };
    let Some(edge) = edge else {
        return [2.0, 0.0, SPLIT, SOFT];
    };
    let by_channel = (lightness(fill), lightness(edge));
    let by_luma = (luma(fill), luma(edge));
    let ((fill, edge), measure) =
        if (by_luma.0 - by_luma.1).abs() > (by_channel.0 - by_channel.1).abs() {
            (by_luma, 1.0)
        } else {
            (by_channel, 0.0)
        };
    if (fill - edge).abs() < 0.08 {
        return [2.0, 0.0, SPLIT, SOFT];
    }
    [
        if fill > edge { 0.0 } else { 1.0 },
        measure,
        (fill + edge) / 2.0,
        ((fill - edge).abs() / 4.0).max(0.02),
    ]
}

/// The knobs a highlight that repaints the lit word's letters takes on
/// `style`: a colour apart from the letters' own and, on a plate, one
/// that reads against the plate; and which paint of a letter is its fill.
pub fn highlight_knobs(style: &TextStyle) -> Vec<(&'static str, f64)> {
    let (fill, plate) = colours(style);
    let letters = letter_colours(style, fill);
    let color = first_fitting(&HIGHLIGHTS, |candidate| {
        let apart = letters
            .iter()
            .map(|letter| distance(candidate, *letter) - APART)
            .fold(f64::MAX, f64::min);
        let against = plate.map_or(0.0, |plate| (luma(candidate) - luma(plate)).abs() - AGAINST);
        apart.min(against)
    });
    let [ink, measure, split, soft] = ink(style, fill);
    vec![
        ("color", color),
        ("backing", 0.0),
        ("ink", ink),
        ("measure", measure),
        ("split", split),
        ("soft", soft),
    ]
}

/// The knobs a highlight that lays a box behind the lit word takes on
/// `style`: a box the letters read against, apart from the plate's colour
/// where there is a plate, and the letters left their own colour.
pub fn box_knobs(style: &TextStyle) -> Vec<(&'static str, f64)> {
    let (fill, plate) = colours(style);
    let backing = first_fitting(&BOXES, |candidate| {
        let against = (luma(candidate) - luma(fill)).abs() - AGAINST;
        let apart = plate.map_or(0.0, |plate| distance(candidate, plate) - APART);
        against.min(apart)
    });
    let [ink, measure, split, soft] = ink(style, fill);
    vec![
        ("color", 0.0),
        ("backing", backing),
        ("ink", ink),
        ("measure", measure),
        ("split", split),
        ("soft", soft),
    ]
}

/// Whether `link` is a box behind the word rather than letters repainted:
/// no colour for the letters, and a box.
fn is_box(link: &AppliedFilter) -> bool {
    let knob = |key: &str| link.params.get(key).copied().unwrap_or(0.0);
    knob("color") == 0.0 && knob("backing") != 0.0
}

/// The word highlights among `effects` suited again to a title restyled
/// from `was` to `now`: one whose knobs are still the ones `was` gave it
/// takes the ones `now` gives; one whose colours were set by hand keeps
/// them. True when any changed.
pub fn resuit(effects: &mut [AppliedFilter], was: &TextStyle, now: &TextStyle) -> bool {
    let mut changed = false;
    for link in effects.iter_mut().filter(|link| link.id == WORD_HIGHLIGHT) {
        let knobs = |style: &TextStyle| {
            if is_box(link) {
                box_knobs(style)
            } else {
                highlight_knobs(style)
            }
        };
        let (before, after) = (knobs(was), knobs(now));
        let untouched = before.iter().all(|(key, value)| {
            link.params
                .get(*key)
                .is_some_and(|held| (held - value).abs() < 1e-9)
        });
        if untouched && before != after {
            for (key, value) in after {
                link.params.insert(key.to_owned(), value);
            }
            changed = true;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(color: &str, stroke: f64, stroke_color: &str, shadow: bool, plate: &str) -> TextStyle {
        TextStyle {
            color: color.to_owned(),
            stroke_width: stroke,
            stroke_color: stroke_color.to_owned(),
            shadow,
            background: plate.to_owned(),
            ..TextStyle::default()
        }
    }

    fn knob(knobs: &[(&'static str, f64)], key: &str) -> f64 {
        knobs
            .iter()
            .find(|(held, _)| *held == key)
            .map_or(f64::NAN, |(_, value)| *value)
    }

    /// White letters outlined in black light up yellow, their fill alone:
    /// the line between fill and outline falls halfway between them.
    #[test]
    fn white_letters_in_a_black_outline_light_up_yellow_in_their_fill() {
        let knobs = highlight_knobs(&look("#ffffff", 0.004, "#000000", true, ""));
        assert_eq!(knob(&knobs, "color"), YELLOW);
        assert_eq!(knob(&knobs, "ink"), 0.0);
        assert!((knob(&knobs, "split") - 0.5).abs() < 1e-9);
        assert!(knob(&knobs, "soft") > 0.0);
    }

    /// Yellow letters do not light up yellow.
    #[test]
    fn yellow_letters_light_up_another_colour() {
        let knobs = highlight_knobs(&look("#ffe23a", 0.004, "#000000", true, ""));
        assert_ne!(knob(&knobs, "color"), YELLOW);
        assert!(distance(unpacked(knob(&knobs, "color")), [1.0, 0.886, 0.227]) >= APART);
    }

    /// Dark letters on a yellow plate light up in a colour that reads on
    /// the plate, never the plate's own yellow.
    #[test]
    fn dark_letters_on_a_yellow_plate_light_up_in_a_colour_that_reads_on_it() {
        let knobs = highlight_knobs(&look("#1a1a1a", 0.0, "#000000", false, "#ffd400"));
        let lit = unpacked(knob(&knobs, "color"));
        assert!(
            (luma(lit) - luma([1.0, 0.831, 0.0])).abs() >= AGAINST,
            "{lit:?}"
        );
        assert!(distance(lit, [0.102, 0.102, 0.102]) >= APART);
        assert_eq!(
            knob(&knobs, "ink"),
            2.0,
            "no outline or shadow: the whole word"
        );
    }

    /// A box behind white words on a red plate is not red.
    #[test]
    fn a_box_on_a_red_plate_is_not_red() {
        let knobs = box_knobs(&look("#ffffff", 0.0, "#000000", true, "#e11d48"));
        let backing = unpacked(knob(&knobs, "backing"));
        assert!(
            distance(backing, [0.882, 0.114, 0.282]) >= APART,
            "{backing:?}"
        );
        assert!((luma(backing) - 1.0).abs() >= AGAINST);
        assert_eq!(knob(&knobs, "color"), 0.0, "the letters keep their colour");
    }

    /// White letters outlined in red are told from the outline: the split
    /// sits between the two as the chosen measure reads them, not at a
    /// fixed band; a fill and an outline as light as each other are one.
    #[test]
    fn letters_outlined_in_a_colour_close_to_theirs_are_still_told_apart() {
        let knobs = highlight_knobs(&look("#ffffff", 0.004, "#c8102e", false, ""));
        let split = knob(&knobs, "split");
        let outline = [200.0 / 255.0, 16.0 / 255.0, 46.0 / 255.0];
        let (low, high) = if knob(&knobs, "measure") == 1.0 {
            (luma(outline), 1.0)
        } else {
            (lightness(outline), 1.0)
        };
        assert_eq!(knob(&knobs, "ink"), 0.0, "the lighter fill");
        assert!(split > low && split < high, "{split} not in {low}..{high}");
        let same = highlight_knobs(&look("#ffffff", 0.004, "#fafafa", false, ""));
        assert_eq!(knob(&same, "ink"), 2.0);
    }

    /// A red fill in a white outline reads the same by its brightest
    /// channel, so luminance tells them apart; a blue fill in a black
    /// outline is told apart by the brightest channel.
    #[test]
    fn the_measure_that_parts_fill_and_outline_furthest_is_chosen() {
        let red = highlight_knobs(&look("#e53935", 0.004, "#ffffff", false, ""));
        assert_eq!(knob(&red, "measure"), 1.0, "luminance");
        assert_eq!(knob(&red, "ink"), 1.0, "the darker fill, by luminance");
        let blue = highlight_knobs(&look("#1e3cff", 0.004, "#000000", false, ""));
        assert_eq!(knob(&blue, "measure"), 0.0, "the brightest channel");
        assert_eq!(knob(&blue, "ink"), 0.0);
    }

    /// A word styled apart in yellow keeps the highlight off yellow.
    #[test]
    fn a_word_styled_apart_keeps_the_highlight_off_its_colour() {
        let mut styled = look("#ffffff", 0.004, "#000000", true, "");
        styled.runs.push(crate::model::TextRun {
            start: 0,
            end: 3,
            style: crate::model::RunStyle {
                color: Some("#ffd60a".to_owned()),
                ..Default::default()
            },
        });
        let knobs = highlight_knobs(&styled);
        assert_ne!(knob(&knobs, "color"), YELLOW);
    }

    fn applied(knobs: Vec<(&'static str, f64)>) -> AppliedFilter {
        AppliedFilter {
            id: WORD_HIGHLIGHT.to_owned(),
            params: knobs
                .into_iter()
                .map(|(key, value)| (key.to_owned(), value))
                .chain([("word".to_owned(), 1.0), ("pace".to_owned(), 0.0)])
                .collect(),
            enabled: true,
            keys: Default::default(),
        }
    }

    /// A highlight still in the colours its look gave it is suited to the
    /// new look; one whose colour was set by hand keeps it; anything else
    /// on the clip is left alone.
    #[test]
    fn a_restyled_title_suits_its_highlight_unless_it_was_set_by_hand() {
        let white = look("#ffffff", 0.0, "#000000", true, "");
        let plated = look("#1a1a1a", 0.0, "#000000", false, "#ffd400");
        let mut effects = vec![applied(highlight_knobs(&white))];
        assert!(resuit(&mut effects, &white, &plated));
        assert_eq!(
            effects[0].params["color"],
            knob(&highlight_knobs(&plated), "color")
        );
        assert_eq!(effects[0].params["word"], 1.0, "the reading is kept");

        let mut chosen = applied(highlight_knobs(&white));
        chosen.params.insert("color".to_owned(), GREEN);
        let mut effects = vec![chosen.clone()];
        assert!(!resuit(&mut effects, &white, &plated));
        assert_eq!(effects[0], chosen);

        let mut boxed = vec![applied(box_knobs(&white))];
        assert!(resuit(
            &mut boxed,
            &white,
            &look("#ffffff", 0.0, "#000000", true, "#ff2d55")
        ));
        assert_ne!(boxed[0].params["backing"], RED, "not the plate's own red");
    }
}
