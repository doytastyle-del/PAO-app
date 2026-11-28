// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! A word highlight's colours, suited to the title it lights, and the look
//! of the words a caption picks out.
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
//!
//! The words a caption picks out - a seller's "giảm giá", a price - take a
//! colour by the same rule, kept apart as well from the one a highlight
//! lights a word in, and are suited again with it when the look changes.
//! The colour goes on their letters, or on their outline where a highlight
//! lights only the dark fill inside one.

use crate::model::{AppliedFilter, ParamKey, TextStyle};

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

/// The weight from which a title's letters are heavy already: bold.
const HEAVY: f64 = 700.0;

/// The weight a picked-out word takes on lighter letters: past bold, so it
/// stands out from semi-bold letters as it does from regular ones, and
/// bold in a face that goes no heavier.
const PICKED_WEIGHT: f64 = 800.0;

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

/// A packed colour knob as a run writes a colour: `#rrggbb`.
fn hex(packed: f64) -> String {
    format!("#{:06x}", packed as u32 >> 8)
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

/// What a word picked out of a title in `style` wears - a caption's sales
/// words and prices: a colour of its own, apart from the letters' and, on
/// a plate, one that reads against the plate, as a highlight's is; and a
/// heavier weight where the letters are not bold already. With a word
/// highlight among the title's `effects`, the colour is apart from the one
/// it lights a word in too, so a picked-out word is told from a lit one,
/// and reads against the box it lays behind a word.
///
/// A highlight on letters dark inside a lighter outline repaints their
/// dark paint alone, and every colour but black is light: letters in it
/// would never light as their word is said. There the word keeps the
/// letters' fill, for the highlight to light, and its outline wears the
/// colour - apart from the outline's own and from the lit colour inside
/// it, and light enough that the highlight leaves it be.
pub fn accent(style: &TextStyle, effects: &[AppliedFilter]) -> crate::model::RunStyle {
    let (fill, plate) = colours(style);
    // A colour knob of the highlight, none where it is not set.
    let knob = |key: &str| {
        effects
            .iter()
            .filter(|link| link.id == WORD_HIGHLIGHT)
            .find_map(|link| link.params.get(key).copied())
            .filter(|packed| *packed != 0.0)
            .map(unpacked)
    };
    let (lit, backing) = (knob("color"), knob("backing"));
    let [ink, measure, split, soft] = ink(style, fill);
    // Light as the highlight measures it: by luminance or by the brightest
    // channel, whichever told the letters from their outline.
    let measured = |colour: [f64; 3]| {
        if measure == 1.0 {
            luma(colour)
        } else {
            lightness(colour)
        }
    };
    // The outline that wears the colour, where the letters cannot.
    let outline = rgba(&style.stroke_color)
        .filter(|_| lit.is_some() && ink == 1.0)
        .map(|[r, g, b, _]| [r, g, b]);
    let color = first_fitting(&HIGHLIGHTS, |candidate| {
        let apart = distance(candidate, outline.unwrap_or(fill)) - APART;
        let against = plate.map_or(0.0, |plate| (luma(candidate) - luma(plate)).abs() - AGAINST);
        let unlit = lit.map_or(0.0, |lit| distance(candidate, lit) - APART);
        let on_box = backing.map_or(0.0, |backing| {
            (luma(candidate) - luma(backing)).abs() - AGAINST
        });
        let left_be = outline.map_or(0.0, |_| measured(candidate) - (split + soft));
        apart.min(against).min(unlit).min(on_box).min(left_be)
    });
    let font_weight = (style.font_weight < HEAVY).then_some(PICKED_WEIGHT);
    match outline {
        Some(_) => crate::model::RunStyle {
            stroke_color: Some(hex(color)),
            font_weight,
            ..Default::default()
        },
        None => crate::model::RunStyle {
            color: Some(hex(color)),
            font_weight,
            ..Default::default()
        },
    }
}

/// The picked-out words among `runs` suited again to a title restyled
/// from `was`, carrying `was_effects`, to `now`, carrying `now_effects`:
/// a run still in the [`accent`] `was` gave it takes the one `now` gives;
/// one styled by hand keeps its look. True when any changed.
pub fn resuit_runs(
    runs: &mut [crate::model::TextRun],
    was: &TextStyle,
    was_effects: &[AppliedFilter],
    now: &TextStyle,
    now_effects: &[AppliedFilter],
) -> bool {
    let (before, after) = (accent(was, was_effects), accent(now, now_effects));
    if before == after {
        return false;
    }
    let mut changed = false;
    for run in runs.iter_mut().filter(|run| run.style == before) {
        run.style = after.clone();
        changed = true;
    }
    changed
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

/// Line separators other than the newline: a title breaks its lines at
/// these too (concat-text's `MANDATORY`).
const MANDATORY: &[char] = &['\u{b}', '\u{c}', '\r', '\u{85}', '\u{2028}', '\u{2029}'];

/// A character that belongs with the one before it and has no glyph of its
/// own after a space: a combining mark, a joiner, a variation selector, an
/// emoji's skin tone or tag - concat-text's `joins`, by Unicode blocks.
fn joins(ch: char) -> bool {
    matches!(ch as u32,
        0x0300..=0x036F
            | 0x0483..=0x0489
            | 0x064B..=0x065F
            | 0x0670
            | 0x1AB0..=0x1AFF
            | 0x1DC0..=0x1DFF
            | 0x200C..=0x200D
            | 0x20D0..=0x20FF
            | 0xFE00..=0xFE0F
            | 0xFE20..=0xFE2F
            | 0x1F3FB..=0x1F3FF
            | 0xE0020..=0xE007F
            | 0xE0100..=0xE01EF)
}

/// A title's words in the order its layout numbers them for a word effect:
/// the stretches between the places a line may break, less their spaces,
/// line by line - concat-text's numbering, which a test in concat-host
/// holds this to.
pub fn layout_words(content: &str) -> Vec<&str> {
    let mut words = Vec::new();
    for line in content.split(|c: char| c == '\n' || MANDATORY.contains(&c)) {
        let mut start = 0;
        for (at, _) in unicode_linebreak::linebreaks(line) {
            let word = line[start..at].trim();
            if !word.is_empty() && !word.chars().all(joins) {
                words.push(word);
            }
            start = at;
        }
    }
    words
}

/// Which of `old`'s words each became in `new`, by index: the longest run
/// of words the two share in order, case and the punctuation around a word
/// aside, and, between two shared words, words that stand one for one - a
/// word corrected in place - paired off in order. A word with no partner
/// was taken out.
fn align(old: &[&str], new: &[&str]) -> Vec<Option<usize>> {
    let plain = |word: &str| {
        word.trim_matches(|c: char| !c.is_alphanumeric())
            .to_lowercase()
    };
    let a: Vec<String> = old.iter().map(|word| plain(word)).collect();
    let b: Vec<String> = new.iter().map(|word| plain(word)).collect();
    let (n, m) = (a.len(), b.len());
    let mut common = vec![vec![0_u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            common[i][j] = if a[i] == b[j] {
                common[i + 1][j + 1] + 1
            } else {
                common[i + 1][j].max(common[i][j + 1])
            };
        }
    }
    let mut pairs = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if a[i] == b[j] {
            pairs.push((i, j));
            i += 1;
            j += 1;
        } else if common[i + 1][j] >= common[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    let mut mapping = vec![None; n];
    let (mut from_old, mut from_new) = (0, 0);
    for &(i, j) in pairs.iter().chain(std::iter::once(&(n, m))) {
        // The words between two shared ones: corrected one for one when
        // as many stand on each side.
        if i - from_old == j - from_new {
            for (offset, slot) in mapping[from_old..i].iter_mut().enumerate() {
                *slot = Some(from_new + offset);
            }
        }
        if i < n {
            mapping[i] = Some(j);
        }
        (from_old, from_new) = (i + 1, j + 1);
    }
    mapping
}

/// The reading `value` - a word's number, a fraction of the way to the
/// next, or one past the last word - moved to where the words went: None
/// for a word taken out, whose turn goes to the word before it.
fn moved(value: f64, mapping: &[Option<usize>], words_before: f64, words_now: f64) -> Option<f64> {
    if value >= words_before + 1.0 - 1e-9 {
        return Some(value - words_before + words_now);
    }
    if value < 1.0 {
        return Some(value);
    }
    let word = value.floor();
    let number = |word: f64| -> Option<f64> {
        if word >= words_before + 1.0 {
            Some(words_now + 1.0)
        } else {
            mapping
                .get(word as usize - 1)
                .copied()
                .flatten()
                .map(|index| index as f64 + 1.0)
        }
    };
    let here = number(word)?;
    let part = value - word;
    if part < 1e-9 {
        return Some(here);
    }
    let next = number(word + 1.0).unwrap_or(here + 1.0);
    Some(here + part * (next - here))
}

/// The word effects among `effects` keyed word by word, renumbered for a
/// title whose words went from `was` to `now`: each key moves to the word
/// it marked, so a corrected caption is still lit as it is said. A word put
/// in between takes a share of its neighbours' time; a word taken out loses
/// its key and its turn goes to the word before it. True when any changed.
pub fn renumber_words(effects: &mut [AppliedFilter], was: &str, now: &str) -> bool {
    let (old, new) = (layout_words(was), layout_words(now));
    if old == new {
        return false;
    }
    let mapping = align(&old, &new);
    let (before, after) = (old.len() as f64, new.len() as f64);
    let mut changed = false;
    for link in effects
        .iter_mut()
        .filter(|link| link.id == WORD_HIGHLIGHT || link.id == WORD_REVEAL)
    {
        let Some(run) = link.keys.get("word") else {
            continue;
        };
        let renumbered: Vec<ParamKey> = run
            .iter()
            .filter_map(|key| {
                Some(ParamKey {
                    value: moved(key.value, &mapping, before, after)?,
                    ..*key
                })
            })
            .collect();
        if renumbered != *run {
            changed = true;
            if renumbered.is_empty() {
                link.keys.remove("word");
            } else {
                link.keys.insert("word".to_owned(), renumbered);
            }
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

    /// The colour a picked-out word wears, as channels.
    fn picked(style: &TextStyle, effects: &[AppliedFilter]) -> [f64; 3] {
        let color = accent(style, effects).color.expect("a colour");
        let [r, g, b, _] = rgba(&color).expect("#rrggbb");
        [r, g, b]
    }

    /// White letters pick their sales words out in yellow, heavier than
    /// semi-bold; letters bold already keep their weight.
    #[test]
    fn white_letters_pick_words_out_in_yellow_and_heavier() {
        let semi_bold = TextStyle {
            font_weight: 600.0,
            ..look("#ffffff", 0.004, "#000000", true, "")
        };
        let accented = accent(&semi_bold, &[]);
        assert_eq!(accented.color.as_deref(), Some("#ffd60a"));
        assert_eq!(accented.font_weight, Some(PICKED_WEIGHT));
        let bold = TextStyle {
            font_weight: 700.0,
            ..semi_bold
        };
        assert_eq!(accent(&bold, &[]).font_weight, None, "bold already");
    }

    /// Dark letters on a yellow plate pick words out in a colour that reads
    /// on the plate, never the plate's own yellow.
    #[test]
    fn dark_letters_on_a_yellow_plate_pick_words_out_in_a_colour_that_reads_on_it() {
        let plated = look("#1a1a1a", 0.0, "#000000", false, "#ffd400");
        let colour = picked(&plated, &[]);
        assert!(
            (luma(colour) - luma([1.0, 0.831, 0.0])).abs() >= AGAINST,
            "{colour:?}"
        );
        assert!(distance(colour, [0.102, 0.102, 0.102]) >= APART);
    }

    /// On a title whose words are lit as they are said, a picked-out word
    /// takes a colour apart from the one a lit word takes, and one that
    /// reads on the box laid behind a word; words brought in one by one
    /// change nothing.
    #[test]
    fn a_picked_out_word_stands_apart_from_what_lights_it() {
        let white = look("#ffffff", 0.004, "#000000", true, "");
        let lit = highlight_knobs(&white);
        let colour = picked(&white, &[applied(lit.clone())]);
        assert!(
            distance(colour, unpacked(knob(&lit, "color"))) >= APART,
            "{colour:?}"
        );
        assert!(
            distance(colour, [1.0; 3]) >= APART,
            "apart from the letters"
        );

        let boxed = box_knobs(&white);
        let colour = picked(&white, &[applied(boxed.clone())]);
        assert!(
            (luma(colour) - luma(unpacked(knob(&boxed, "backing")))).abs() >= AGAINST,
            "{colour:?}"
        );

        let revealed = AppliedFilter {
            id: WORD_REVEAL.to_owned(),
            params: [("fade".to_owned(), 25.0)].into(),
            enabled: true,
            keys: Default::default(),
        };
        assert_eq!(accent(&white, &[revealed]), accent(&white, &[]));
    }

    /// Dark letters in a white outline, lit by a highlight that repaints
    /// their dark fill: a picked-out word keeps that fill, which the
    /// highlight lights, and wears its colour on the outline, which the
    /// highlight leaves be - apart from the outline's own white and from
    /// the lit colour. With nothing lighting them, the letters wear it. A
    /// word picked out in a white look's letters moves to the outline when
    /// the title is restyled onto such letters.
    #[test]
    fn a_highlight_on_dark_letters_in_a_light_outline_puts_the_colour_on_the_outline() {
        use crate::model::TextRun;
        let outlined = look("#1a1a1a", 0.006, "#ffffff", false, "");
        let lit = highlight_knobs(&outlined);
        assert_eq!(knob(&lit, "ink"), 1.0, "the dark fill is what lights");
        let accented = accent(&outlined, &[applied(lit.clone())]);
        assert_eq!(accented.color, None, "the letters keep their fill");
        let [r, g, b, _] = accented
            .stroke_color
            .as_deref()
            .and_then(rgba)
            .expect("an outline");
        let edge = [r, g, b];
        assert!(distance(edge, [1.0; 3]) >= APART, "{edge:?}");
        assert!(distance(edge, unpacked(knob(&lit, "color"))) >= APART);
        // How much of a paint the package repaints as it lights the word,
        // on dark letters: what lies under its split, softly.
        let repainted = |paint: [f64; 3]| {
            let (split, soft) = (knob(&lit, "split"), knob(&lit, "soft"));
            let t = ((lightness(paint) - (split - soft)) / (2.0 * soft)).clamp(0.0, 1.0);
            1.0 - t * t * (3.0 - 2.0 * t)
        };
        assert_eq!(repainted(edge), 0.0, "the outline is left be");
        assert_eq!(repainted([26.0 / 255.0; 3]), 1.0, "the fill is lit");

        let unlit = accent(&outlined, &[]);
        assert!(unlit.color.is_some() && unlit.stroke_color.is_none());

        let white = look("#ffffff", 0.006, "#000000", false, "");
        let was_effects = vec![applied(highlight_knobs(&white))];
        let mut now_effects = was_effects.clone();
        assert!(resuit(&mut now_effects, &white, &outlined));
        let mut runs = vec![TextRun {
            start: 0,
            end: 4,
            style: accent(&white, &was_effects),
        }];
        assert!(runs[0].style.color.is_some());
        assert!(resuit_runs(
            &mut runs,
            &white,
            &was_effects,
            &outlined,
            &now_effects
        ));
        assert_eq!(runs[0].style, accent(&outlined, &now_effects));
        assert_eq!(runs[0].style.color, None);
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

    fn keyed(values: &[f64]) -> AppliedFilter {
        let run: Vec<ParamKey> = values
            .iter()
            .enumerate()
            .map(|(index, &value)| ParamKey {
                at: index as f64 / values.len() as f64,
                value,
                ease: Default::default(),
            })
            .collect();
        AppliedFilter {
            id: WORD_HIGHLIGHT.to_owned(),
            params: Default::default(),
            enabled: true,
            keys: std::collections::BTreeMap::from([("word".to_owned(), run)]),
        }
    }

    fn values(link: &AppliedFilter) -> Vec<f64> {
        link.keys["word"].iter().map(|key| key.value).collect()
    }

    /// A word corrected in place keeps every key where it was.
    #[test]
    fn a_word_corrected_in_place_keeps_the_keys() {
        let mut effects = vec![keyed(&[1.0, 2.0, 3.0, 4.0])];
        assert!(!renumber_words(
            &mut effects,
            "Mua ngai hôm",
            "Mua ngay hôm"
        ));
        assert_eq!(values(&effects[0]), [1.0, 2.0, 3.0, 4.0]);
    }

    /// A word put in moves the words after it on by one and takes a share
    /// of its neighbours' time; a word taken out loses its key.
    #[test]
    fn words_put_in_or_taken_out_move_the_keys_after_them() {
        let mut put_in = vec![keyed(&[1.0, 2.0, 3.0, 4.0])];
        assert!(renumber_words(
            &mut put_in,
            "Mua ngay hôm",
            "Mua ngay ngay hôm"
        ));
        assert_eq!(values(&put_in[0]), [1.0, 2.0, 4.0, 5.0]);

        let mut taken_out = vec![keyed(&[1.0, 2.0, 3.0, 4.0])];
        assert!(renumber_words(&mut taken_out, "Mua à ngay", "Mua ngay"));
        assert_eq!(values(&taken_out[0]), [1.0, 2.0, 3.0]);
        assert_eq!(
            taken_out[0].keys["word"].len(),
            3,
            "the taken-out word's key is gone"
        );
    }

    /// A reading between two words stays between where they went; effects
    /// that are not word effects, or have no word keys, are left alone.
    #[test]
    fn a_reading_between_words_follows_them_and_other_effects_are_left() {
        let mut effects = vec![keyed(&[1.5])];
        renumber_words(&mut effects, "a b", "x a b");
        assert_eq!(values(&effects[0]), [2.5]);

        let mut warm = keyed(&[1.0, 2.0]);
        warm.id = "concat.warm".to_owned();
        let mut others = vec![
            warm.clone(),
            applied(highlight_knobs(&TextStyle::default())),
        ];
        assert!(!renumber_words(&mut others, "a b", "a c d"));
        assert_eq!(others[0], warm);
    }

    /// Words are numbered as a title lays them out: a hyphen breaks one,
    /// "!" after a space stays with the word before.
    #[test]
    fn words_are_numbered_as_the_layout_numbers_them() {
        assert_eq!(layout_words("rẻ-quá nhé"), ["rẻ-", "quá", "nhé"]);
        assert_eq!(layout_words("Mua ngay ! Giá"), ["Mua", "ngay !", "Giá"]);
        assert_eq!(layout_words("một\nhai  ba"), ["một", "hai", "ba"]);
    }

    /// A caption corrected through the document's own edit keeps its word
    /// keys on the words they marked; an edit that sets the effects itself
    /// is taken as it says.
    #[test]
    fn a_caption_corrected_by_an_edit_keeps_its_keys_on_its_words() {
        use crate::Command;
        use crate::commands::ClipPatch;
        let mut editor = crate::Editor::new();
        let style = |words: &str| TextStyle {
            content: words.to_owned(),
            ..TextStyle::default()
        };
        let clip = editor
            .apply(Command::AddTextClip {
                track_id: None,
                above: true,
                start: 0.0,
                style: Some(style("Mua ngay hôm")),
                duration: Some(3.0),
                offset_y: None,
            })
            .expect("a title")
            .created_id
            .expect("its id");
        let patch = |text: Option<&str>, effects: Option<Vec<AppliedFilter>>| Command::UpdateClip {
            clip_id: clip.clone(),
            patch: ClipPatch {
                text: text.map(|words| Some(style(words))),
                video_effects: effects,
                ..ClipPatch::default()
            },
        };
        editor
            .apply(patch(None, Some(vec![keyed(&[1.0, 2.0, 3.0, 4.0])])))
            .expect("keyed");
        editor
            .apply(patch(Some("Mua ngay ngay hôm"), None))
            .expect("corrected");
        let keys = |editor: &crate::Editor| {
            values(
                &editor
                    .project()
                    .active()
                    .clip(&clip)
                    .expect("the clip")
                    .video_effects[0],
            )
        };
        assert_eq!(keys(&editor), [1.0, 2.0, 4.0, 5.0]);

        editor
            .apply(patch(Some("Mua"), Some(vec![keyed(&[1.0, 2.0])])))
            .expect("set outright");
        assert_eq!(keys(&editor), [1.0, 2.0], "the edit's own effects, as sent");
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

    /// Words picked out in the accent a look gave them take the new look's
    /// when the title is restyled, apart from the highlight suited to it
    /// too; a word styled by hand keeps its look.
    #[test]
    fn a_restyled_title_suits_its_picked_out_words_unless_styled_by_hand() {
        use crate::model::{RunStyle, TextRun};
        let white = look("#ffffff", 0.004, "#000000", true, "");
        let plated = look("#1a1a1a", 0.0, "#000000", false, "#ffd400");
        let was_effects = vec![applied(highlight_knobs(&white))];
        let mut now_effects = was_effects.clone();
        assert!(resuit(&mut now_effects, &white, &plated));
        let by_hand = RunStyle {
            color: Some("#ff0000".to_owned()),
            ..RunStyle::default()
        };
        let run = |start: usize, style: RunStyle| TextRun {
            start,
            end: start + 4,
            style,
        };
        let mut runs = vec![
            run(0, accent(&white, &was_effects)),
            run(10, by_hand.clone()),
        ];
        assert!(resuit_runs(
            &mut runs,
            &white,
            &was_effects,
            &plated,
            &now_effects
        ));
        assert_eq!(runs[0].style, accent(&plated, &now_effects));
        assert_ne!(runs[0].style, accent(&white, &was_effects));
        assert_eq!(runs[1].style, by_hand, "styled by hand");
        assert!(
            !resuit_runs(&mut runs, &plated, &now_effects, &plated, &now_effects),
            "the same look: nothing to suit"
        );
    }
}
