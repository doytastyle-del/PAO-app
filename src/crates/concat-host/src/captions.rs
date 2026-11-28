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
//!
//! What was heard is cut into captions as the sheet's Length asks - whole
//! lines, short runs, one word - and each caption can carry a word effect
//! keyed to when each of its words is said.

use std::collections::BTreeMap;

use concat_project::Command;
use concat_project::model::{AppliedFilter, CaptionCue, CaptionLook, KeyEase, ParamKey, TextStyle};
use serde::{Deserialize, Serialize};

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
    /// Its words and when each was said, in seconds of the clip's sound
    /// like the stretch's: what short captions and a word effect are cut
    /// from. Taken while they are the text's words in number and lie in
    /// order inside the stretch; otherwise, and when there are none, its
    /// span is shared among the text's words by their length.
    pub words: Vec<Word>,
}

/// One word said, and when, in seconds of the clip's sound like the
/// stretch it was said in.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Word {
    /// When the word starts.
    pub start: f64,
    /// When it ends.
    pub end: f64,
    /// The word, with any punctuation that follows it.
    pub text: String,
}

/// How much each caption holds, by the Captions sheet's Length row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Length {
    /// A whole stretch, as it was said.
    Line,
    /// Runs of at most four words and some twenty letters, ending at a
    /// sentence's end, as short videos caption speech: what the sheet
    /// opens on the first time.
    #[default]
    Short,
    /// One word each.
    Word,
}

impl Length {
    /// Every length, in the order the sheet lists them.
    pub const ALL: [Length; 3] = [Length::Line, Length::Short, Length::Word];

    /// The length at row `row` of the sheet's list; one word past its end.
    pub fn from_row(row: usize) -> Length {
        Length::ALL.get(row).copied().unwrap_or(Length::Word)
    }
}

/// The cues for what was heard in a clip that starts at `clip_start` on
/// the timeline and plays at `speed`: each stretch cut into captions as
/// `length` asks, each where it was said and never shorter than a word can
/// be read, carrying `effect` keyed to when each of its words is said, in
/// `look` - the caption lane's style, which a highlight's colour is suited
/// to - and, while `keywords` is on, its sales words and prices picked out
/// (see [`sales_words_across`]): found in the whole stretch, so a phrase
/// Length cuts in two is picked out in both captions. Stretches with no
/// words are left out.
pub fn heard_cues(
    heard: &[Heard],
    clip_start: f64,
    speed: f64,
    length: Length,
    effect: WordEffect,
    look: &TextStyle,
    keywords: bool,
) -> Vec<CaptionCue> {
    let speed = if speed > 0.0 { speed } else { 1.0 };
    let on_timeline = |seconds: f64| clip_start + seconds / speed;
    heard
        .iter()
        .filter(|stretch| !stretch.text.trim().is_empty())
        .flat_map(|stretch| {
            let runs = caption_runs(stretch, length);
            let found = if keywords {
                let texts: Vec<&str> = runs.iter().map(|run| run.text.as_str()).collect();
                sales_words_across(&texts)
            } else {
                vec![Vec::new(); runs.len()]
            };
            runs.into_iter()
                .zip(caption_groups(stretch, length))
                .zip(found)
        })
        .map(|((run, words), found)| {
            let start = on_timeline(run.start);
            let duration = ((run.end - run.start) / speed).max(SHORTEST);
            let said: Vec<SaidWord> = words
                .into_iter()
                .map(|word| SaidWord {
                    start: on_timeline(word.start),
                    text: word.text,
                })
                .collect();
            let effects: Vec<AppliedFilter> =
                word_effect(effect, look, &run.text, &said, start, duration)
                    .into_iter()
                    .collect();
            CaptionCue {
                start,
                duration,
                runs: sales_word_runs(look, &effects, &found),
                effects,
                text: run.text,
            }
        })
        .collect()
}

/// The captions one stretch becomes, as `length` asks, in seconds of the
/// clip's sound: the whole stretch for [`Length::Line`]; for
/// [`Length::Short`] runs of at most four words and some twenty letters,
/// as short videos caption speech; for [`Length::Word`] one word each.
/// Each run ends where the next begins at the latest, so a short word
/// padded to a readable length does not stand over the next.
pub fn caption_runs(heard: &Heard, length: Length) -> Vec<Word> {
    if length == Length::Line {
        return vec![Word {
            start: heard.start,
            end: heard.end,
            text: heard.text.trim().to_owned(),
        }];
    }
    let mut runs: Vec<Word> = caption_groups(heard, length)
        .iter()
        .filter_map(|group| join(group))
        .collect();
    for index in 1..runs.len() {
        let next = runs[index].start;
        if runs[index - 1].end > next {
            runs[index - 1].end = next;
        }
    }
    runs
}

/// The words of each caption [`caption_runs`] makes of one stretch, in the
/// same order, each with its own time: what a caption lit word by word as
/// it is said is keyed to.
pub fn caption_groups(heard: &Heard, length: Length) -> Vec<Vec<Word>> {
    let words = timed_words(heard);
    match length {
        Length::Line => vec![words],
        Length::Short => chunk_groups(&words, 4, 22),
        Length::Word => chunk_groups(&words, 1, usize::MAX),
    }
}

/// A stretch's words, each with its time: its own while they are its
/// text's words in number and lie in order inside it - spelled as the text
/// spells them, so a word corrected there keeps the moment it was said -
/// and its span shared among the text's words by their length otherwise.
fn timed_words(heard: &Heard) -> Vec<Word> {
    let texts: Vec<String> = heard.text.split_whitespace().map(str::to_owned).collect();
    let inside =
        |word: &Word| heard.start <= word.start && word.start <= word.end && word.end <= heard.end;
    let own = heard.words.len() == texts.len()
        && heard.words.iter().all(inside)
        && heard
            .words
            .windows(2)
            .all(|pair| pair[0].end <= pair[1].start);
    if !own {
        return share_by_length(&texts, heard.start, heard.end);
    }
    heard
        .words
        .iter()
        .zip(texts)
        .map(|(word, text)| Word {
            start: word.start,
            end: word.end,
            text,
        })
        .collect()
}

/// `texts` laid end to end over `[start, end]`, each as long as its share
/// of the letters: what a line with no word times becomes.
pub fn share_by_length(texts: &[String], start: f64, end: f64) -> Vec<Word> {
    let weight = |text: &String| text.chars().count().max(1) as f64;
    let total: f64 = texts.iter().map(weight).sum();
    let span = (end - start).max(0.0);
    let mut at = start;
    let count = texts.len();
    texts
        .iter()
        .enumerate()
        .map(|(index, text)| {
            let to = if index + 1 == count {
                end
            } else {
                at + span * weight(text) / total
            };
            let word = Word {
                start: at,
                end: to,
                text: text.clone(),
            };
            at = to;
            word
        })
        .collect()
}

/// `words` cut into short captions, in order: each holds at most
/// `max_words` words and, where it can, at most `max_chars` letters with
/// the spaces between, starting where its first word starts and ending
/// where its last ends. A word longer than `max_chars` is a caption of its
/// own. A sentence's end ends a caption too.
pub fn chunk_words(words: &[Word], max_words: usize, max_chars: usize) -> Vec<Word> {
    chunk_groups(words, max_words, max_chars)
        .iter()
        .filter_map(|group| join(group))
        .collect()
}

/// The words of each short caption [`chunk_words`] makes, in order: what a
/// caption keyed word by word needs, each word with its own time.
pub fn chunk_groups(words: &[Word], max_words: usize, max_chars: usize) -> Vec<Vec<Word>> {
    let max_words = max_words.max(1);
    let mut groups: Vec<Vec<Word>> = Vec::new();
    let mut current: Vec<Word> = Vec::new();
    let length = |run: &[Word]| -> usize {
        run.iter()
            .map(|word| word.text.chars().count())
            .sum::<usize>()
            + run.len().saturating_sub(1)
    };
    let close = |run: &mut Vec<Word>, groups: &mut Vec<Vec<Word>>| {
        if !run.is_empty() {
            groups.push(std::mem::take(run));
        }
    };
    for word in words {
        let mut tried = current.clone();
        tried.push(word.clone());
        if !current.is_empty() && (tried.len() > max_words || length(&tried) > max_chars) {
            close(&mut current, &mut groups);
        }
        current.push(word.clone());
        if word.text.ends_with(['.', '!', '?', '…']) {
            close(&mut current, &mut groups);
        }
    }
    close(&mut current, &mut groups);
    groups
}

/// `group` as one caption: from its first word's start to its last's end,
/// the words with a space between. None for no words.
pub fn join(group: &[Word]) -> Option<Word> {
    let (first, last) = (group.first()?, group.last()?);
    Some(Word {
        start: first.start,
        end: last.end,
        text: group
            .iter()
            .map(|word| word.text.as_str())
            .collect::<Vec<_>>()
            .join(" "),
    })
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

/// The effects `effect` gives a caption in `look` from `start` lasting
/// `duration` saying `text`, with no times for its words - a script typed
/// in, a subtitle file - as its cue carries them: its span shared among
/// its words by their length, as speech with no word times is. None for no
/// effect.
pub fn effects_shared_by_length(
    effect: WordEffect,
    look: &TextStyle,
    text: &str,
    start: f64,
    duration: f64,
) -> Vec<AppliedFilter> {
    if effect == WordEffect::None {
        return Vec::new();
    }
    let texts: Vec<String> = text.split_whitespace().map(str::to_owned).collect();
    let said: Vec<SaidWord> = share_by_length(&texts, start, start + duration)
        .into_iter()
        .map(|word| SaidWord {
            start: word.start,
            text: word.text,
        })
        .collect();
    word_effect(effect, look, text, &said, start, duration)
        .into_iter()
        .collect()
}

/// Captions written out whole - a subtitle file's, an agent's - each a
/// line of its own, `(start, duration, text)` in seconds on the timeline:
/// carrying `effect` with its span shared among its words by their length
/// (see [`effects_shared_by_length`]) and, while `keywords` is on, its
/// sales words and prices picked out (see [`sales_words`]), in `look`, the
/// caption lane's style. Captions with no words are left out; the others
/// keep their words trimmed.
pub fn written_cues(
    lines: impl IntoIterator<Item = (f64, f64, String)>,
    effect: WordEffect,
    look: &TextStyle,
    keywords: bool,
) -> Vec<CaptionCue> {
    lines
        .into_iter()
        .filter(|(_, _, text)| !text.trim().is_empty())
        .map(|(start, duration, text)| {
            let text = text.trim().to_owned();
            let effects = effects_shared_by_length(effect, look, &text, start, duration);
            let found = if keywords {
                sales_words(&text)
            } else {
                Vec::new()
            };
            CaptionCue {
                start,
                duration,
                runs: sales_word_runs(look, &effects, &found),
                effects,
                text,
            }
        })
        .collect()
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

/// What a seller has stand out in a caption, written as [`sales_words`]
/// reads a caption: in lower case, each letter and its marks one
/// character, one space between words. Matched whole and in any case.
const SALES_WORDS: &[&str] = &[
    // A price cut.
    "giảm giá",
    "giá sốc",
    "giá rẻ",
    "giá tốt",
    "đồng giá",
    "xả kho",
    "sale",
    "flash sale",
    "khuyến mãi",
    "khuyến mại",
    "ưu đãi",
    "voucher",
    "combo",
    // Something for nothing.
    "miễn phí",
    "freeship",
    "free ship",
    "quà tặng",
    "tặng kèm",
    "hoàn tiền",
    // A hurry.
    "chỉ hôm nay",
    "hôm nay",
    "duy nhất",
    // The call.
    "mua ngay",
    "đặt hàng",
    "đặt ngay",
    // Trust.
    "chính hãng",
    "bảo hành",
    "giao nhanh",
    "độc quyền",
];

/// Thousands and millions after an amount, written as [`SALES_WORDS`] are:
/// "199k", "1,5tr", "2 triệu", "150 nghìn".
const SCALES: [&str; 5] = ["k", "tr", "triệu", "nghìn", "ngàn"];

/// Currency marks after an amount: "1.290.000đ", "99.000 VNĐ".
const CURRENCIES: [&str; 4] = ["đ", "₫", "vnđ", "vnd"];

/// The currency written out, which counts only after an amount that is
/// plainly money - grouped in thousands, four digits or more, or after one
/// of [`SCALES`] - since "2 đồng hồ" is two clocks.
const DONG: &str = "đồng";

/// Per cent written out: "50 phần trăm".
const PER_CENT: &str = "phần trăm";

/// The stretches of a caption's `text` a seller has stand out, in order and
/// apart, as the characters they run over - characters, as a title's runs
/// count them, not bytes: the sales words ("giảm giá", "freeship", "mua
/// ngay"), and prices, percentages and multiples ("199k", "1.290.000đ",
/// "1,5tr", "50%", "-30%", "x2").
///
/// A word is found whole, never inside another - "sale" is not found in
/// "wholesale" - in any case, and however its letters were typed: "GIẢM
/// GIÁ", and "giảm giá" with each mark typed after its letter, are the
/// words "giảm giá". A word's marks are part of it, so "giam gia" is not
/// "giảm giá". A number with nothing after it to say what it counts is
/// left alone.
pub fn sales_words(text: &str) -> Vec<std::ops::Range<usize>> {
    let letters = letters(text);
    let count = text.chars().count();
    let char_at = |index: usize| letters.get(index).map_or(count, |letter| letter.at);
    let mut found: Vec<std::ops::Range<usize>> = Vec::new();
    for at in 0..letters.len() {
        if at > 0 && letters[at - 1].in_word() {
            continue;
        }
        let longest = SALES_WORDS
            .iter()
            .filter_map(|phrase| phrase_at(&letters, at, phrase))
            .chain(figure_at(&letters, at))
            .max();
        let Some(end) = longest else {
            continue;
        };
        let (start, end) = (char_at(at), char_at(end));
        match found.last_mut() {
            // "giảm giá sốc": two that overlap are one stretch.
            Some(last) if start < last.end => last.end = last.end.max(end),
            _ => found.push(start..end),
        }
    }
    found
}

/// [`sales_words`] for captions cut in order from one line, each holding
/// the next of its words, a space apart in the line - a voice's line as
/// Length shares it out, a script's sentence as it wraps - found in the
/// whole line, so a phrase cut between two captions is picked out in both:
/// "Giảm" | "giá" as much as "Giảm giá". For each caption, the stretches it
/// holds, or the parts of them, counted in its own characters.
pub fn sales_words_across(captions: &[&str]) -> Vec<Vec<std::ops::Range<usize>>> {
    let found = sales_words(&captions.join(" "));
    let mut start = 0;
    captions
        .iter()
        .map(|caption| {
            let end = start + caption.chars().count();
            let held = found
                .iter()
                .map(|stretch| stretch.start.max(start)..stretch.end.min(end))
                .filter(|held| !held.is_empty())
                .map(|held| held.start - start..held.end - start)
                .collect();
            start = end + 1;
            held
        })
        .collect()
}

/// The runs that pick out `found`, stretches of a caption's text (see
/// [`sales_words`] and [`sales_words_across`]), on a caption in `look`
/// carrying `effects` (see [`word_effect`]): each in the accent
/// `concat_project::word_look::accent` gives - a colour apart from the
/// caption's own and from what lights its words as they are said, on its
/// letters or, where a highlight lights only the dark fill inside an
/// outline, on the outline - and heavier where the look is not bold
/// already. None when nothing was found.
pub fn sales_word_runs(
    look: &TextStyle,
    effects: &[AppliedFilter],
    found: &[std::ops::Range<usize>],
) -> Vec<concat_project::model::TextRun> {
    if found.is_empty() {
        return Vec::new();
    }
    let style = concat_project::word_look::accent(look, effects);
    found
        .iter()
        .map(|range| concat_project::model::TextRun {
            start: range.start,
            end: range.end,
            style: style.clone(),
        })
        .collect()
}

/// One letter of a caption as [`sales_words`] reads it: a character and
/// the marks typed after it, in lower case and composed - "Ả", "ả", and an
/// "a" with a hook above typed after it are one letter - and the character
/// of the text it starts at.
struct Letter {
    folded: String,
    at: usize,
}

impl Letter {
    /// Whether the letter is `ch` and nothing more.
    fn is(&self, ch: char) -> bool {
        let mut chars = self.folded.chars();
        chars.next() == Some(ch) && chars.next().is_none()
    }

    /// Whether the letter belongs to a word: a letter of any alphabet, or
    /// a digit.
    fn in_word(&self) -> bool {
        self.folded
            .chars()
            .next()
            .is_some_and(char::is_alphanumeric)
    }

    /// Whether the letter is a space of any kind, a line break among them.
    fn is_space(&self) -> bool {
        self.folded.chars().next().is_some_and(char::is_whitespace)
    }

    /// Whether the letter is a digit, 0 to 9.
    fn is_digit(&self) -> bool {
        self.folded.len() == 1 && self.folded.as_bytes()[0].is_ascii_digit()
    }
}

/// Whether `ch` is a mark typed after the letter it sits on: the tones,
/// hats, breves and horns of Vietnamese written apart from their letters,
/// as some keyboards and subtitle files write them.
fn is_mark(ch: char) -> bool {
    matches!(
        ch,
        '\u{300}'..='\u{36f}'
            | '\u{1ab0}'..='\u{1aff}'
            | '\u{1dc0}'..='\u{1dff}'
            | '\u{20d0}'..='\u{20ff}'
            | '\u{fe20}'..='\u{fe2f}'
    )
}

/// `text` as [`Letter`]s.
fn letters(text: &str) -> Vec<Letter> {
    let nfc = icu_normalizer::ComposingNormalizerBorrowed::new_nfc();
    let fold = |typed: &str| nfc.normalize(&typed.to_lowercase()).into_owned();
    let mut letters = Vec::new();
    let mut typed = String::new();
    let mut at = 0;
    for (index, ch) in text.chars().enumerate() {
        if !is_mark(ch) && !typed.is_empty() {
            letters.push(Letter {
                folded: fold(&typed),
                at,
            });
            typed.clear();
        }
        if typed.is_empty() {
            at = index;
        }
        typed.push(ch);
    }
    if !typed.is_empty() {
        letters.push(Letter {
            folded: fold(&typed),
            at,
        });
    }
    letters
}

/// Where `word` ends if its letters are read at `at`, one for one.
fn read(letters: &[Letter], at: usize, word: &str) -> Option<usize> {
    let mut end = at;
    for ch in word.chars() {
        if !letters.get(end)?.is(ch) {
            return None;
        }
        end += 1;
    }
    Some(end)
}

/// `end`, when a word read up to it ends there whole: no letter or digit
/// straight after.
fn whole(letters: &[Letter], end: usize) -> Option<usize> {
    (!letters.get(end).is_some_and(Letter::in_word)).then_some(end)
}

/// Where `phrase` ends if it is read whole at `at`: its words letter for
/// letter, with spaces or a hyphen between them - "free ship",
/// "flash-sale".
fn phrase_at(letters: &[Letter], at: usize, phrase: &str) -> Option<usize> {
    let mut end = at;
    for (index, word) in phrase.split(' ').enumerate() {
        if index > 0 {
            end = gap(letters, end)?;
        }
        end = read(letters, end, word)?;
    }
    whole(letters, end)
}

/// Past what parts two words of a phrase at `at`: spaces, or a hyphen.
fn gap(letters: &[Letter], at: usize) -> Option<usize> {
    if letters.get(at)?.is('-') {
        return Some(at + 1);
    }
    let spaces = letters[at..]
        .iter()
        .take_while(|letter| letter.is_space())
        .count();
    (spaces > 0).then_some(at + spaces)
}

/// How many digits are read from `at` on.
fn digits(letters: &[Letter], at: usize) -> usize {
    letters.get(at..).map_or(0, |rest| {
        rest.iter().take_while(|letter| letter.is_digit()).count()
    })
}

/// `at`, or one past it when a space is there: what may part an amount
/// from the word that says what it counts.
fn past_a_space(letters: &[Letter], at: usize) -> usize {
    at + usize::from(letters.get(at).is_some_and(Letter::is_space))
}

/// Where a price, a percentage or a multiple read at `at` ends: "199k",
/// "1.290.000đ", "1,5tr", "2 triệu đồng", "50%", "-30%", "10-50%", "x2".
fn figure_at(letters: &[Letter], at: usize) -> Option<usize> {
    let first = letters.get(at)?;
    if first.is('x') || first.is('×') {
        let count = digits(letters, at + 1);
        return whole(letters, at + 1 + count).filter(|_| count > 0);
    }
    let signed = first.is('-') || first.is('−') || first.is('+');
    let (mut end, money) = amount(letters, at + usize::from(signed))?;
    // A span between two: "10-50%".
    if letters
        .get(end)
        .is_some_and(|letter| letter.is('-') || letter.is('–'))
        && let Some((past, _)) = amount(letters, end + 1)
    {
        end = past;
    }
    unit(letters, end, money)
}

/// The number read at `at` - digits, and more after each "." or "," among
/// them: "1.290.000", "1,5" - where it ends, and whether it is plainly
/// money: grouped in thousands, or four digits or more.
fn amount(letters: &[Letter], at: usize) -> Option<(usize, bool)> {
    let lead = digits(letters, at);
    if lead == 0 {
        return None;
    }
    let mut end = at + lead;
    let mut money = lead >= 4;
    while letters
        .get(end)
        .is_some_and(|letter| letter.is('.') || letter.is(','))
    {
        let group = digits(letters, end + 1);
        if group == 0 {
            break;
        }
        money |= group == 3;
        end += 1 + group;
    }
    Some((end, money))
}

/// Where what an amount counts ends, read at `at` straight after the
/// amount or a space on: "%" or "phần trăm"; a currency; or thousands or
/// millions, the rest of the amount after them ("1tr5") and the currency
/// after that ("2 triệu đồng"). None when nothing there says what it
/// counts.
fn unit(letters: &[Letter], at: usize, money: bool) -> Option<usize> {
    let start = past_a_space(letters, at);
    if letters.get(start)?.is('%') {
        return Some(start + 1);
    }
    if let Some(end) =
        phrase_at(letters, start, PER_CENT).or_else(|| currency(letters, start, money))
    {
        return Some(end);
    }
    let end = SCALES.iter().find_map(|scale| {
        let end = read(letters, start, scale)?;
        whole(letters, end + digits(letters, end))
    })?;
    Some(currency(letters, past_a_space(letters, end), true).unwrap_or(end))
}

/// Where a currency read whole at `at` ends: one of [`CURRENCIES`], or
/// [`DONG`] after an amount that is plainly `money`.
fn currency(letters: &[Letter], at: usize, money: bool) -> Option<usize> {
    CURRENCIES
        .iter()
        .chain(money.then_some(&DONG))
        .find_map(|mark| phrase_at(letters, at, mark))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(start: f64, end: f64, text: &str) -> Heard {
        Heard {
            start,
            end,
            text: text.to_owned(),
            words: Vec::new(),
        }
    }

    /// Each stretch a caption, as it was said, with no effect.
    fn whole_lines(heard: &[Heard], clip_start: f64, speed: f64) -> Vec<CaptionCue> {
        heard_cues(
            heard,
            clip_start,
            speed,
            Length::Line,
            WordEffect::None,
            &TextStyle::default(),
            false,
        )
    }

    #[test]
    fn a_stretch_lands_where_it_was_said_at_the_clips_speed() {
        let cues = whole_lines(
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
        assert!(whole_lines(&[heard(0.0, 1.0, "   ")], 0.0, 1.0).is_empty());
        assert!(place_captions(Vec::new(), (0.0, 0.05), None).is_none());
    }

    /// A line becomes itself, runs of at most four words, or one word a
    /// caption, in order, each ending where the next begins at the latest.
    #[test]
    fn a_line_is_cut_into_short_runs_or_words_as_length_asks() {
        let line = heard(1.0, 5.0, "Hôm nay mình giới thiệu sản phẩm mới");
        let whole = caption_runs(&line, Length::Line);
        assert_eq!(whole.len(), 1);
        assert_eq!((whole[0].start, whole[0].end), (1.0, 5.0));
        let short = caption_runs(&line, Length::Short);
        assert!(short.len() >= 2);
        assert!(short.iter().all(|run| run.text.split(' ').count() <= 4));
        let joined: Vec<&str> = short.iter().flat_map(|run| run.text.split(' ')).collect();
        assert_eq!(joined, line.text.split(' ').collect::<Vec<_>>());
        let words = caption_runs(&line, Length::Word);
        assert_eq!(words.len(), 8);
        assert!(
            words
                .windows(2)
                .all(|pair| pair[0].end <= pair[1].start + 1e-12)
        );
        assert_eq!(words.first().map(|w| w.start), Some(1.0));
        assert_eq!(words.last().map(|w| w.end), Some(5.0));
        assert_eq!(Length::from_row(1), Length::Short);
        assert_eq!(Length::from_row(9), Length::Word);
    }

    /// Each caption's words come in the same order as the captions, the
    /// words of each the ones its text is made of, so a caption lit word
    /// by word is keyed to its own words.
    #[test]
    fn each_captions_words_are_its_own() {
        let line = heard(1.0, 5.0, "Hôm nay mình giới thiệu sản phẩm mới");
        for length in Length::ALL {
            let runs = caption_runs(&line, length);
            let groups = caption_groups(&line, length);
            assert_eq!(runs.len(), groups.len(), "{length:?}");
            for (run, group) in runs.iter().zip(&groups) {
                let words: Vec<&str> = group.iter().map(|word| word.text.as_str()).collect();
                assert_eq!(run.text, words.join(" "), "{length:?}");
                assert_eq!(group.first().map(|word| word.start), Some(run.start));
            }
        }
    }

    fn word(start: f64, end: f64, text: &str) -> Word {
        Word {
            start,
            end,
            text: text.to_owned(),
        }
    }

    /// A stretch's words keep the times they were said at, and a word
    /// corrected in its text keeps its own; words that are not the text's
    /// in number, or that stray outside the stretch, give way to its span
    /// shared by length.
    #[test]
    fn heard_words_keep_their_times_and_a_corrected_one_keeps_its_own() {
        let mut said = heard(2.0, 4.0, "Bấm giỏ hàng");
        said.words = vec![
            word(2.0, 2.4, "Bấm"),
            word(2.5, 3.1, "giò"),
            word(3.2, 4.0, "hàng"),
        ];
        let groups = caption_groups(&said, Length::Word);
        let kept: Vec<(f64, &str)> = groups
            .iter()
            .flatten()
            .map(|word| (word.start, word.text.as_str()))
            .collect();
        assert_eq!(kept, [(2.0, "Bấm"), (2.5, "giỏ"), (3.2, "hàng")]);

        let shared = |said: &Heard| -> Vec<(f64, f64)> {
            caption_groups(said, Length::Word)
                .iter()
                .flatten()
                .map(|word| (word.start, word.end))
                .collect()
        };
        let by_length: Vec<(f64, f64)> = share_by_length(
            &["Bấm".to_owned(), "giỏ".to_owned(), "hàng".to_owned()],
            2.0,
            4.0,
        )
        .iter()
        .map(|word| (word.start, word.end))
        .collect();
        let mut fewer = said.clone();
        fewer.words.pop();
        assert_eq!(shared(&fewer), by_length, "two words for three");
        let mut strayed = said.clone();
        strayed.words[2] = word(3.2, 9.0, "hàng");
        assert_eq!(shared(&strayed), by_length, "past the stretch's end");
        let mut crossed = said.clone();
        crossed.words.swap(0, 1);
        assert_eq!(shared(&crossed), by_length, "out of order");
    }

    /// Heard words become captions where they were said, as long as asked,
    /// each lit by its own words' moments on the timeline.
    #[test]
    fn heard_cues_are_cut_as_asked_and_keyed_to_each_words_moment() {
        let mut said = heard(0.0, 2.0, "Mua ngay");
        said.words = vec![word(0.0, 0.5, "Mua"), word(0.5, 2.0, "ngay")];
        let look = TextStyle::default();
        let cues = heard_cues(
            std::slice::from_ref(&said),
            10.0,
            1.0,
            Length::Short,
            WordEffect::Karaoke,
            &look,
            false,
        );
        assert_eq!(cues.len(), 1);
        assert_eq!(
            (cues[0].start, cues[0].duration, cues[0].text.as_str()),
            (10.0, 2.0, "Mua ngay")
        );
        assert_eq!(cues[0].effects.len(), 1);
        assert_eq!(cues[0].effects[0].params.get("mode"), Some(&1.0));
        assert_eq!(
            ats_and_values(&cues[0].effects[0].keys["word"]),
            [(0.0, 1.0), (0.25, 2.0), (1.0, 3.0)]
        );

        let words = heard_cues(
            &[said],
            10.0,
            2.0,
            Length::Word,
            WordEffect::None,
            &look,
            false,
        );
        let texts: Vec<(f64, &str)> = words
            .iter()
            .map(|cue| (cue.start, cue.text.as_str()))
            .collect();
        assert_eq!(
            texts,
            [(10.0, "Mua"), (10.25, "ngay")],
            "at twice the speed"
        );
        assert!(words.iter().all(|cue| cue.effects.is_empty()));
    }

    /// A caption with no word times - a script, a subtitle - shares its
    /// span among its words for the effect, and takes none without one.
    #[test]
    fn a_caption_with_no_word_times_shares_its_span_for_the_effect() {
        let look = TextStyle::default();
        let lit =
            effects_shared_by_length(WordEffect::Highlight, &look, "Mua ngay hôm nay", 2.0, 2.0);
        assert_eq!(lit.len(), 1);
        assert_eq!(lit[0].id, WORD_HIGHLIGHT);
        assert_eq!(lit[0].keys["word"].len(), 5, "four words and the end");
        assert!(effects_shared_by_length(WordEffect::None, &look, "Mua", 0.0, 1.0).is_empty());
    }

    /// Written captions keep their own times and words, trimmed, leave
    /// out the empty ones, share their span for the effect, and pick out
    /// their sales words only while the switch is on.
    #[test]
    fn written_captions_keep_their_times_and_pick_out_sales_words_when_asked() {
        let look = TextStyle::default();
        let lines = || {
            vec![
                (1.0, 2.0, "  Giảm giá 50% hôm nay ".to_owned()),
                (3.0, 1.0, "   ".to_owned()),
                (4.0, 1.5, "Cảm ơn".to_owned()),
            ]
        };
        let cues = written_cues(lines(), WordEffect::Highlight, &look, true);
        assert_eq!(cues.len(), 2, "the empty one is left out");
        assert_eq!(cues[0].text, "Giảm giá 50% hôm nay");
        assert_eq!((cues[0].start, cues[0].duration), (1.0, 2.0));
        assert_eq!((cues[1].start, cues[1].duration), (4.0, 1.5));
        assert_eq!(cues[0].effects.len(), 1, "lit by length");
        let picked: Vec<(usize, usize)> = cues[0]
            .runs
            .iter()
            .map(|run| (run.start, run.end))
            .collect();
        assert_eq!(
            picked,
            [(0, 8), (9, 12), (13, 20)],
            "\"giảm giá\", \"50%\" and \"hôm nay\""
        );
        assert!(cues[1].runs.is_empty(), "nothing to pick out");

        let plain = written_cues(lines(), WordEffect::None, &look, false);
        assert_eq!(plain.len(), 2);
        assert!(
            plain
                .iter()
                .all(|cue| cue.effects.is_empty() && cue.runs.is_empty())
        );
    }

    #[test]
    fn short_captions_keep_to_their_limits_and_cover_every_word_in_order() {
        let said = "Hôm nay mình giới thiệu sản phẩm mới. Bấm vào giỏ hàng để mua ngay nhé";
        let texts_said: Vec<String> = said.split(' ').map(str::to_owned).collect();
        let words = share_by_length(&texts_said, 0.0, 10.0);
        let chunks = chunk_words(&words, 4, 22);
        assert!(
            chunks
                .iter()
                .all(|chunk| chunk.text.split(' ').count() <= 4)
        );
        assert!(
            chunks
                .iter()
                .all(|chunk| chunk.text.chars().count() <= 22 || !chunk.text.contains(' '))
        );
        let joined: Vec<&str> = chunks
            .iter()
            .flat_map(|chunk| chunk.text.split(' '))
            .collect();
        assert_eq!(joined, said.split(' ').collect::<Vec<_>>());
        assert!(
            chunks
                .windows(2)
                .all(|pair| pair[0].end <= pair[1].start + 1e-12)
        );
        assert_eq!(chunks.first().map(|c| c.start), Some(0.0));
        assert_eq!(chunks.last().map(|c| c.end), Some(10.0));
        // A sentence's end ends a caption.
        assert!(chunks.iter().any(|chunk| chunk.text.ends_with("mới.")));
    }

    /// Each short caption's words are the ones it was joined from, each
    /// with its own time.
    #[test]
    fn each_short_captions_words_are_kept_with_their_times() {
        let said: Vec<String> = "Mua ngay hôm nay nhé các bạn"
            .split(' ')
            .map(str::to_owned)
            .collect();
        let words = share_by_length(&said, 0.0, 7.0);
        let groups = chunk_groups(&words, 4, 22);
        let chunks = chunk_words(&words, 4, 22);
        assert_eq!(groups.len(), chunks.len());
        for (group, chunk) in groups.iter().zip(&chunks) {
            assert_eq!(join(group).as_ref(), Some(chunk));
        }
        let flat: Vec<&Word> = groups.iter().flatten().collect();
        assert_eq!(flat.len(), words.len());
        assert!(flat.iter().zip(&words).all(|(kept, word)| *kept == word));
    }

    #[test]
    fn a_word_longer_than_the_limit_is_a_caption_of_its_own() {
        let words = share_by_length(
            &[
                "ok".to_owned(),
                "siêuuuuuuuuuudàiiiiiii".to_owned(),
                "nhé".to_owned(),
            ],
            0.0,
            3.0,
        );
        let chunks = chunk_words(&words, 4, 10);
        let texts: Vec<&str> = chunks.iter().map(|chunk| chunk.text.as_str()).collect();
        assert_eq!(texts, ["ok", "siêuuuuuuuuuudàiiiiiii", "nhé"]);
    }

    /// Placed captions are one edit on one new caption lane, each a title
    /// in the lane's look with its own words; one change to the look
    /// restyles them all and keeps their words.
    #[test]
    fn captions_are_one_lane_one_edit_and_one_look() {
        let mut editor = concat_project::Editor::new();
        let lanes = editor.project().active().tracks.len();
        let cues = whole_lines(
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
                runs: Vec::new(),
            },
            CaptionCue {
                start: 1.5,
                duration: 1.0,
                text: "ba".to_owned(),
                effects: Vec::new(),
                runs: Vec::new(),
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

    /// What `sales_words` finds in `text`, as the text it runs over.
    fn found(text: &str) -> Vec<String> {
        sales_words(text)
            .into_iter()
            .map(|range| text.chars().skip(range.start).take(range.len()).collect())
            .collect()
    }

    /// Sales words are found whole and in any case, never inside another
    /// word; two that overlap are found as one stretch.
    #[test]
    fn sales_words_are_found_whole_in_any_case() {
        assert_eq!(found("Giảm Giá sốc hôm nay"), ["Giảm Giá sốc", "hôm nay"]);
        assert_eq!(found("GIẢM GIÁ 50%"), ["GIẢM GIÁ", "50%"]);
        assert_eq!(found("Mua ngay, freeship!"), ["Mua ngay", "freeship"]);
        assert_eq!(found("Chỉ hôm nay"), ["Chỉ hôm nay"]);
        assert_eq!(
            found("Flash-sale và Free ship"),
            ["Flash-sale", "Free ship"]
        );
        assert_eq!(found("KHUYẾN MẠI combo"), ["KHUYẾN MẠI", "combo"]);
        assert!(found("wholesale salesman combos").is_empty());
        assert!(found("Hàng mới về").is_empty());
    }

    /// A word's marks are part of it, typed with the letter or after it:
    /// "giảm giá" written as base letters and marks is found, its
    /// stretch running over every character typed, and "giam gia" is not
    /// "giảm giá".
    #[test]
    fn a_words_marks_count_however_they_were_typed() {
        let typed_apart = "Gia\u{309}m gia\u{301} ngay";
        assert_eq!(found(typed_apart), ["Gia\u{309}m gia\u{301}"]);
        let marks_before = "a\u{323}\u{302}";
        let marks_after = "a\u{302}\u{323}";
        assert_eq!(
            letters(marks_before)[0].folded,
            letters(marks_after)[0].folded,
            "ậ however its marks were ordered"
        );
        assert!(found("giam gia hom nay").is_empty());
    }

    /// Every word read letter for letter is written as a caption is read -
    /// lower case, its letters composed, one space between words - or it
    /// could never be found.
    #[test]
    fn every_word_looked_for_is_written_as_it_is_read() {
        let words = SALES_WORDS
            .iter()
            .chain(&SCALES)
            .chain(&CURRENCIES)
            .chain([&DONG, &PER_CENT]);
        for word in words {
            let read: String = letters(word)
                .iter()
                .map(|letter| letter.folded.as_str())
                .collect();
            assert_eq!(read.as_str(), *word);
            assert!(word.trim() == *word && !word.contains("  "), "{word:?}");
        }
    }

    /// Prices, percentages and multiples are found by their shape, the
    /// sign and the currency with them; a number that says nothing of
    /// what it counts is not.
    #[test]
    fn prices_percentages_and_multiples_are_found_by_their_shape() {
        assert_eq!(found("Chỉ 199k, còn 199K"), ["199k", "199K"]);
        assert_eq!(found("Giá 1.290.000đ"), ["1.290.000đ"]);
        assert_eq!(found("1,5tr thôi"), ["1,5tr"]);
        assert_eq!(found("1tr5 hay 2 triệu đồng"), ["1tr5", "2 triệu đồng"]);
        assert_eq!(found("99.000 VNĐ"), ["99.000 VNĐ"]);
        assert_eq!(found("199.000 đồng"), ["199.000 đồng"]);
        assert_eq!(found("Giảm 50% hoặc -30%"), ["50%", "-30%"]);
        assert_eq!(found("giảm 10-50%"), ["10-50%"]);
        assert_eq!(found("50 phần trăm"), ["50 phần trăm"]);
        assert_eq!(found("Combo x2"), ["Combo", "x2"]);
        for none in [
            "iPhone 15 Pro",
            "2 đồng hồ",
            "Năm 2026",
            "Túi 5kg",
            "x2y",
            "Gọi 0912.345.678",
            "Size 38",
        ] {
            assert!(found(none).is_empty(), "{none}");
        }
    }

    /// Stretches count characters, as a title's runs do, not bytes.
    #[test]
    fn stretches_count_characters_not_bytes() {
        let text = "Giá 1.290.000đ";
        let spans: Vec<(usize, usize)> = sales_words(text)
            .iter()
            .map(|stretch| (stretch.start, stretch.end))
            .collect();
        assert_eq!(spans, [(4, 14)]);
        assert_eq!(text.chars().count(), 14);
        assert_ne!(text.len(), 14);
    }

    /// Captions cut from one line, as Length cuts a voice's line into words
    /// or short runs, are read as the line: a phrase or a price cut between
    /// two is picked out in both, each its own part of it, counted in its
    /// own characters.
    #[test]
    fn a_phrase_cut_between_captions_is_picked_out_in_both() {
        let parts = |captions: &[&str]| -> Vec<Vec<String>> {
            sales_words_across(captions)
                .iter()
                .zip(captions)
                .map(|(held, caption)| {
                    held.iter()
                        .map(|part| caption.chars().skip(part.start).take(part.len()).collect())
                        .collect()
                })
                .collect()
        };
        assert_eq!(
            parts(&["Giảm", "giá", "50%,", "mua", "ngay"]),
            [["Giảm"], ["giá"], ["50%"], ["mua"], ["ngay"]]
        );
        assert_eq!(
            parts(&["Hôm nay shop giảm", "giá cực sốc"]),
            [vec!["Hôm nay", "giảm"], vec!["giá"]]
        );
        assert_eq!(
            parts(&["chỉ 2 triệu", "đồng thôi"]),
            [["2 triệu"], ["đồng"]]
        );
        assert!(parts(&["Hàng", "mới", "về"]).iter().all(Vec::is_empty));
        assert_eq!(
            sales_words_across(&["Giảm giá 50%"]),
            [sales_words("Giảm giá 50%")]
        );
    }

    /// The runs wear the accent the caption's look gives a picked-out word,
    /// kept apart from the colour its word effect lights a word in; with no
    /// sales word, none.
    #[test]
    fn sales_word_runs_wear_the_looks_accent() {
        use concat_project::word_look::accent;
        let semi_bold = TextStyle {
            font_weight: 600.0,
            ..look("#ffffff", 0.004, true)
        };
        let text = "Giảm giá chỉ 199k";
        let runs = sales_word_runs(&semi_bold, &[], &sales_words(text));
        let spans: Vec<(usize, usize)> = runs.iter().map(|run| (run.start, run.end)).collect();
        assert_eq!(spans, [(0, 8), (13, 17)]);
        assert!(runs.iter().all(|run| run.style == accent(&semi_bold, &[])));
        assert!(runs[0].style.font_weight > Some(semi_bold.font_weight));

        let words = [
            said(0.0, "Giảm"),
            said(0.4, "giá"),
            said(0.8, "chỉ"),
            said(1.2, "199k"),
        ];
        let karaoke: Vec<AppliedFilter> =
            word_effect(WordEffect::Karaoke, &semi_bold, text, &words, 0.0, 2.0)
                .into_iter()
                .collect();
        let lit = sales_word_runs(&semi_bold, &karaoke, &sales_words(text));
        assert_eq!(lit[0].style, accent(&semi_bold, &karaoke));
        assert_ne!(lit[0].style.color, runs[0].style.color);
        assert!(sales_word_runs(&semi_bold, &[], &sales_words("Xin chào")).is_empty());
    }

    /// A caption placed with runs wears them over the lane's look, moved
    /// onto its words as they are trimmed. Restyling the lane keeps them on
    /// the same words, in a colour suited to the new look: off a yellow
    /// plate's yellow. A run whose weight is not a number is refused.
    #[test]
    fn a_placed_caption_wears_its_runs_and_a_restyle_keeps_and_suits_them() {
        use concat_project::Command;
        use concat_project::model::TextRun;
        use concat_project::word_look::accent;
        let white = look("#ffffff", 0.004, true);
        let text = " Giảm giá chỉ 199k";
        let runs = sales_word_runs(&white, &[], &sales_words(text));
        let cue = |runs: Vec<TextRun>| CaptionCue {
            start: 0.0,
            duration: 2.0,
            text: text.to_owned(),
            effects: Vec::new(),
            runs,
        };
        let mut editor = concat_project::Editor::new();
        let lane = editor
            .apply(
                place_captions(
                    vec![cue(runs.clone())],
                    (CAPTION_OFFSETS[0], CAPTION_SIZES[1]),
                    Some(&white),
                )
                .expect("words"),
            )
            .expect("placed")
            .created_id
            .expect("the lane");
        let title = |editor: &concat_project::Editor| {
            editor
                .project()
                .active()
                .clips
                .iter()
                .find(|clip| clip.track_id == lane)
                .and_then(|clip| clip.text.clone())
                .expect("the caption")
        };
        let placed = title(&editor);
        assert_eq!(placed.content, "Giảm giá chỉ 199k");
        let worn: Vec<String> = placed
            .runs
            .iter()
            .map(|run| {
                placed
                    .content
                    .chars()
                    .skip(run.start)
                    .take(run.end - run.start)
                    .collect()
            })
            .collect();
        assert_eq!(worn, ["Giảm giá", "199k"]);
        assert!(placed.runs.iter().all(|run| run.style == runs[0].style));

        let mut look = caption_look((CAPTION_OFFSETS[0], CAPTION_SIZES[1]), Some(&white));
        look.style.font_size = CAPTION_SIZES[2];
        look.offset_y = CAPTION_OFFSETS[2];
        editor
            .apply(Command::SetCaptionLook {
                track_id: lane.clone(),
                look: Some(look.clone()),
            })
            .expect("restyled");
        let restyled = title(&editor);
        assert_eq!(restyled.font_size, CAPTION_SIZES[2]);
        assert_eq!(restyled.runs, placed.runs, "each caption keeps its runs");

        look.style.color = "#1a1a1a".to_owned();
        look.style.background = "#ffd400".to_owned();
        editor
            .apply(Command::SetCaptionLook {
                track_id: lane.clone(),
                look: Some(look.clone()),
            })
            .expect("restyled");
        let plated = title(&editor);
        let places = |text: &TextStyle| -> Vec<(usize, usize)> {
            text.runs.iter().map(|run| (run.start, run.end)).collect()
        };
        assert_eq!(places(&plated), places(&placed), "on the same words");
        assert!(
            plated
                .runs
                .iter()
                .all(|run| run.style == accent(&look.style, &[]))
        );
        assert_ne!(plated.runs[0].style.color, placed.runs[0].style.color);

        let mut heavy = runs[0].clone();
        heavy.style.font_weight = Some(f64::NAN);
        let refused = place_captions(
            vec![cue(vec![heavy])],
            (CAPTION_OFFSETS[0], CAPTION_SIZES[1]),
            None,
        )
        .expect("words");
        assert_eq!(
            editor.apply(refused).expect_err("refused"),
            concat_project::CommandError::NotANumber
        );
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
            runs: Vec::new(),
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
