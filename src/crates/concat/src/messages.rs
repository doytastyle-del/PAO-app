// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! The engine's messages in the interface's language.
//!
//! The crates under the window - the host, speech, export, media and the
//! rest - say in English what went wrong and what they did: the log, their
//! tests and the API's callers read them so, and they stay as upstream
//! writes them. A language's words for them live in
//! `locales/messages/<code>.json`, beside the interface's own strings: each
//! message as its crate formats it, with `{0}`, `{1}`, ... where the crate
//! puts its arguments in order, keyed to the same message in that language,
//! its arguments wherever the language wants them.
//!
//! [`localize`] reads a message the window is about to show through the
//! table of the interface's language: whole first, then against each
//! template, word for word around its arguments. Each argument is read
//! through the table in turn, since what one crate wraps is often another
//! crate's message: "could not listen to {0}: {1}" carries "{0} has no
//! audio stream". The locale's own lines with arguments are templates too,
//! each standing for itself, so a message the window has already put in its
//! own words - "Không thể gộp clip: {0}" - keeps them, and only the engine's
//! words it carries are translated; so is a file's path followed by why,
//! as `{}: {error}` writes them. Templates that open with words are tried
//! before those that open with an argument, which would swallow the words
//! of the window around it, and the longer before the shorter. What such
//! an argument swallows of a prefix - the path in "{path}: {path} has no
//! audio stream" - stays in front where the language writes the argument
//! first. A template that writes it elsewhere takes no argument holding
//! ": ", which would put the prefix inside its words: a path and its
//! reason are then read apart, and words before the colon that are no path
//! leave the message as it came. Whatever matches nothing - a library's
//! words, a message added upstream since - is shown as it came.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::OnceLock;

/// The tables this build carries, by language code.
const TABLES: &[(&str, &str)] = &[("vi", include_str!("../locales/messages/vi.json"))];

/// `message`, from a crate under the window, in the interface's language:
/// translated where that language's table knows it or a message it
/// carries, and as it came where nothing in it is known or the language has
/// no table. One the table words opens with a capital, as a sentence of its
/// own, though its crate wrote it to follow a colon in another.
pub fn localize(message: &str) -> String {
    if message.is_empty() {
        return String::new();
    }
    match table(&crate::i18n::current()).and_then(|table| table.translate(message)) {
        Some((said, true)) => sentence(said),
        Some((said, false)) => said,
        None => message.to_owned(),
    }
}

/// `code`'s table, with the lines of `code`'s shipped locale, when this
/// build carries one.
fn table(code: &str) -> Option<&'static Table> {
    static BUILT: OnceLock<HashMap<&'static str, Table>> = OnceLock::new();
    BUILT
        .get_or_init(|| {
            TABLES
                .iter()
                .filter_map(|(code, text)| {
                    let own = crate::i18n::BUILT_IN
                        .iter()
                        .find(|(held, _)| held == code)
                        .map_or("{}", |(_, own)| own);
                    match Table::build(text, own) {
                        Ok(table) => Some((*code, table)),
                        Err(error) => {
                            log::warn!("messages: the {code} table does not read: {error}");
                            None
                        }
                    }
                })
                .collect()
        })
        .get(code)
}

/// `text` opening with a capital letter.
fn sentence(text: String) -> String {
    let mut letters = text.chars();
    match letters.next() {
        Some(first) if first.is_lowercase() => first.to_uppercase().chain(letters).collect(),
        _ => text,
    }
}

/// A message with holes where its arguments go: the words around them, and
/// which argument each hole takes.
struct Template {
    /// The words before the first hole, between each two and after the
    /// last: one more than there are holes. Only the first and the last
    /// may be empty.
    words: Vec<String>,
    /// The number of the argument each hole takes, in the order the holes
    /// come.
    holes: Vec<usize>,
}

impl Template {
    /// `text` cut at its `{0}`, `{1}`, ...; any other brace is a word's.
    /// `None` for a text with no words at all, or with two holes side by
    /// side, since nothing would tell where one argument ends and the next
    /// begins.
    fn parse(text: &str) -> Option<Template> {
        let mut words = vec![String::new()];
        let mut holes = Vec::new();
        let mut rest = text;
        while let Some(open) = rest.find('{') {
            let (before, from) = rest.split_at(open);
            let digits = from[1..].bytes().take_while(u8::is_ascii_digit).count();
            let hole = if digits > 0 && from[1 + digits..].starts_with('}') {
                from[1..1 + digits].parse::<usize>().ok()
            } else {
                None
            };
            let word = words.last_mut().expect("there is always a word");
            word.push_str(before);
            match hole {
                Some(number) => {
                    holes.push(number);
                    words.push(String::new());
                    rest = &from[digits + 2..];
                }
                None => {
                    word.push('{');
                    rest = &from[1..];
                }
            }
        }
        words
            .last_mut()
            .expect("there is always a word")
            .push_str(rest);
        let side_by_side = words
            .iter()
            .skip(1)
            .take(holes.len().saturating_sub(1))
            .any(String::is_empty);
        let wordless = words.iter().all(String::is_empty);
        (!side_by_side && !wordless).then_some(Template { words, holes })
    }

    /// How many arguments it takes: one more than its highest hole.
    fn arity(&self) -> usize {
        self.holes.iter().max().map_or(0, |highest| highest + 1)
    }

    /// The arguments in `message`, by number, when `message` is this
    /// template filled in. An argument runs to the first place the words
    /// after its hole come; the last one to the words the template ends on.
    fn read<'a>(&self, message: &'a str) -> Option<Vec<&'a str>> {
        let last = self.holes.len();
        let mut rest = message
            .strip_prefix(self.words[0].as_str())?
            .strip_suffix(self.words[last].as_str())?;
        let mut arguments = vec![""; self.arity()];
        for (index, &hole) in self.holes.iter().enumerate() {
            arguments[hole] = if index + 1 == last {
                std::mem::take(&mut rest)
            } else {
                let next = self.words[index + 1].as_str();
                let (argument, after) = rest.split_at(rest.find(next)?);
                rest = &after[next.len()..];
                argument
            };
        }
        Some(arguments)
    }

    /// This template with `arguments` in its holes, by number.
    fn fill(&self, arguments: &[String]) -> String {
        let mut out = self.words[0].clone();
        for (index, &hole) in self.holes.iter().enumerate() {
            out.push_str(arguments.get(hole).map_or("", String::as_str));
            out.push_str(&self.words[index + 1]);
        }
        out
    }

    /// How long its words are: the longer, the less a message it reads
    /// could be another's.
    fn weight(&self) -> usize {
        self.words.iter().map(|word| word.chars().count()).sum()
    }

    /// Whether it opens with words rather than an argument.
    fn opens_with_words(&self) -> bool {
        !self.words[0].is_empty()
    }
}

/// A template a message is read against, and what it is written back as.
struct Entry {
    /// The template a message is read against.
    read: Template,
    /// The language's template for an engine's message; `None` for one of
    /// the locale's own lines, which stays as it is but for its arguments.
    write: Option<Template>,
}

impl Entry {
    /// The arguments in `message`, when it is this entry's template filled
    /// in. A prefix the message came with - a file's path, words, then
    /// ": " - reads as part of the argument the template opens with; where
    /// the language writes that argument anywhere but first, the prefix
    /// would land inside its words, so there an argument holding ": " is
    /// not taken.
    fn arguments<'a>(&self, message: &'a str) -> Option<Vec<&'a str>> {
        let arguments = self.read.read(message)?;
        let prefixed = self
            .moved()
            .is_some_and(|hole| arguments[hole].contains(": "));
        (!prefixed).then_some(arguments)
    }

    /// The argument the English opens with, when the language's template
    /// writes it anywhere but first.
    fn moved(&self) -> Option<usize> {
        let write = self.write.as_ref()?;
        if self.read.opens_with_words() {
            return None;
        }
        let first = *self.read.holes.first()?;
        let kept = !write.opens_with_words() && write.holes.first() == Some(&first);
        (!kept).then_some(first)
    }
}

/// One language's table, ready to read messages with.
struct Table {
    /// The messages that take no argument, by their English.
    whole: HashMap<String, String>,
    /// Every template, in the order they are tried: those that open with
    /// words before those that open with an argument, and of each the one
    /// with more words first.
    templates: Vec<Entry>,
}

impl Table {
    /// The table `text` holds, with the lines of the locale `own` that take
    /// arguments. An entry whose template does not parse is left out.
    fn build(text: &str, own: &str) -> Result<Table, serde_json::Error> {
        let messages: HashMap<String, String> = serde_json::from_str(text)?;
        let lines: HashMap<String, serde_json::Value> = serde_json::from_str(own)?;
        let mut whole = HashMap::new();
        let mut templates = Vec::new();
        for (english, said) in messages {
            match (Template::parse(&english), Template::parse(&said)) {
                (Some(read), _) if read.holes.is_empty() => {
                    whole.insert(english, said);
                }
                (Some(read), Some(write)) => templates.push(Entry {
                    read,
                    write: Some(write),
                }),
                _ => log::warn!("messages: {english:?} is not a template that reads"),
            }
        }
        templates.extend(
            lines
                .values()
                .filter_map(serde_json::Value::as_str)
                .filter_map(Template::parse)
                // Words of its own, not a unit or a separator between
                // arguments: what a window line around a message has.
                .filter(|line| {
                    !line.holes.is_empty()
                        && line
                            .words
                            .iter()
                            .any(|word| word.chars().any(char::is_alphabetic))
                })
                .map(|read| Entry { read, write: None }),
        );
        templates.sort_by_cached_key(|entry| {
            (
                !entry.read.opens_with_words(),
                Reverse(entry.read.weight()),
                entry.read.words.concat(),
            )
        });
        Ok(Table { whole, templates })
    }

    /// `message` in the table's language, and whether it opens with the
    /// table's own words; `None` when nothing in it is the table's.
    fn translate(&self, message: &str) -> Option<(String, bool)> {
        if let Some(said) = self.whole.get(message) {
            return Some((said.clone(), true));
        }
        if let Some((entry, arguments)) = self
            .templates
            .iter()
            .find_map(|entry| Some((entry, entry.arguments(message)?)))
        {
            let arguments: Vec<String> = arguments
                .into_iter()
                .map(|argument| {
                    self.translate(argument)
                        .map_or_else(|| argument.to_owned(), |(said, _)| said)
                })
                .collect();
            let (said, worded) = match &entry.write {
                Some(write) => (write.fill(&arguments), write.opens_with_words()),
                None => (entry.read.fill(&arguments), false),
            };
            return (said != message).then_some((said, worded));
        }
        // A file's path, then why, as `{}: {error}` writes them.
        let (path, why) = message.split_once(": ")?;
        if !path.contains(['/', '\\']) {
            return None;
        }
        let (said, _) = self.translate(why)?;
        Some((format!("{path}: {said}"), false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A table of a few messages, with a locale of a few lines.
    fn sample() -> Table {
        Table::build(
            r#"{
                "the request failed": "yêu cầu thất bại",
                "could not read {0}: {1}": "không thể đọc {0}: {1}",
                "{0} has no audio stream": "{0} không có âm thanh",
                "could not listen to {0}: {1}": "không nghe được giọng trong {0}: {1}",
                "{0} took longer than {1}s": "{0} chạy quá {1} giây",
                "{0} rows for a table {1} a side, which wants {2}":
                    "bảng {1} điểm mỗi cạnh cần {2} hàng, nhưng chỉ có {0}"
            }"#,
            r#"{
                "_": { "name": "Tiếng Việt" },
                "studio.mergeFailed": "Không thể gộp clip: {0}",
                "studio.couldNotImport": "Không thể nhập {0}: {1}",
                "controls.hertz": "{0} Hz",
                "common.saved": "Đã lưu"
            }"#,
        )
        .expect("the table reads")
    }

    fn said(message: &str) -> Option<String> {
        sample().translate(message).map(|(said, _)| said)
    }

    #[test]
    fn a_template_reads_its_arguments_and_fills_in_another() {
        let english =
            Template::parse("{0} rows for a table {1} a side, which wants {2}").expect("parses");
        assert_eq!(english.holes, [0, 1, 2]);
        assert_eq!(
            english.read("12 rows for a table 33 a side, which wants 35937"),
            Some(vec!["12", "33", "35937"])
        );
        assert_eq!(english.read("12 rows for a table"), None);
        let vietnamese = Template::parse("bảng {1} điểm mỗi cạnh cần {2} hàng, nhưng chỉ có {0}")
            .expect("parses");
        let filled = ["12", "33", "35937"].map(str::to_owned);
        assert_eq!(
            vietnamese.fill(&filled),
            "bảng 33 điểm mỗi cạnh cần 35937 hàng, nhưng chỉ có 12"
        );
    }

    /// A brace that is no hole is a word's; holes side by side, or a
    /// template that is nothing but holes, cannot be read.
    #[test]
    fn only_numbered_braces_are_holes_and_holes_need_words_between() {
        let braces = Template::parse("{name} and {} then {0}").expect("parses");
        assert_eq!(braces.words, ["{name} and {} then ", ""]);
        assert_eq!(braces.holes, [0]);
        assert!(Template::parse("could not download {0} from {1}{2}: {3}").is_none());
        assert!(Template::parse("{0}").is_none());
        assert!(Template::parse("").is_none());
    }

    #[test]
    fn a_whole_message_is_found_as_it_is() {
        assert_eq!(
            said("the request failed").as_deref(),
            Some("yêu cầu thất bại")
        );
    }

    /// An argument runs to the first place the words after its hole come,
    /// so a path keeps its own words and the reason after it is the rest.
    #[test]
    fn a_message_with_arguments_is_written_in_the_language_s_template() {
        assert_eq!(
            said("could not read /Users/an/Movies/a.mp4: the request failed: again").as_deref(),
            Some("không thể đọc /Users/an/Movies/a.mp4: the request failed: again")
        );
        assert_eq!(
            said("claude auth status took longer than 20s").as_deref(),
            Some("claude auth status chạy quá 20 giây")
        );
    }

    /// The message a crate wraps is read in turn, however deep.
    #[test]
    fn a_message_inside_another_is_translated_too() {
        assert_eq!(
            said("could not listen to /a/b.mp4: /a/b.mp4 has no audio stream").as_deref(),
            Some("không nghe được giọng trong /a/b.mp4: /a/b.mp4 không có âm thanh")
        );
        assert_eq!(
            said("could not read /a/c.cube: could not read /a/c.cube: the request failed")
                .as_deref(),
            Some("không thể đọc /a/c.cube: không thể đọc /a/c.cube: yêu cầu thất bại")
        );
    }

    /// The window's own words around an engine's message stay, and only
    /// the engine's are translated; a template opening with an argument
    /// does not swallow them first.
    #[test]
    fn the_window_s_words_keep_and_the_engine_s_inside_them_are_translated() {
        assert_eq!(
            said("Không thể gộp clip: the request failed").as_deref(),
            Some("Không thể gộp clip: yêu cầu thất bại")
        );
        assert_eq!(
            said("Không thể nhập /a/look.cube: 12 rows for a table 33 a side, which wants 35937")
                .as_deref(),
            Some(
                "Không thể nhập /a/look.cube: bảng 33 điểm mỗi cạnh cần 35937 hàng, nhưng chỉ có 12"
            )
        );
    }

    /// A message already in the language, the window's own or any other,
    /// comes back as it is, units and all.
    #[test]
    fn a_message_already_in_the_language_is_left_alone() {
        assert_eq!(said("Không thể gộp clip: /a/b.mp4"), None);
        assert_eq!(said("Đã lưu"), None);
        assert_eq!(said("440 Hz"), None);
    }

    #[test]
    fn a_message_the_table_does_not_know_is_left_alone() {
        assert_eq!(said("something nobody wrote down"), None);
        assert_eq!(said("could not read"), None);
        assert_eq!(said("Could not import: the request failed"), None);
    }

    /// A file's path then why, as `{}: {error}` writes them, has the why
    /// read; words before a colon that are no path are not taken for one.
    #[test]
    fn the_reason_after_a_path_is_translated() {
        assert_eq!(
            said("/Users/an/Movies/a.mp4: the request failed").as_deref(),
            Some("/Users/an/Movies/a.mp4: yêu cầu thất bại")
        );
        assert_eq!(said("the import: the request failed"), None);
    }

    /// A prefix a message came with reads as part of the argument a
    /// template opens with. Where the language writes that argument first
    /// the prefix stays in front; where it moves it, the template does not
    /// take the prefix in: a path and its reason are read apart, and words
    /// before the colon that are no path leave the message as it came.
    #[test]
    fn a_prefix_stays_in_front_of_the_message_it_came_with() {
        assert_eq!(
            said("/a/b.mp4: /a/b.mp4 has no audio stream").as_deref(),
            Some("/a/b.mp4: /a/b.mp4 không có âm thanh")
        );
        assert_eq!(
            said("/a/look.cube: 12 rows for a table 33 a side, which wants 35937").as_deref(),
            Some("/a/look.cube: bảng 33 điểm mỗi cạnh cần 35937 hàng, nhưng chỉ có 12")
        );
        assert_eq!(
            said("look.cube: 12 rows for a table 33 a side, which wants 35937"),
            None
        );
    }

    /// A message the table words reads as a sentence; one that opens with
    /// an argument, a file's name, keeps its first letter as it is.
    #[test]
    fn a_translated_message_opens_with_a_capital_unless_it_opens_with_an_argument() {
        let table = sample();
        assert_eq!(
            table.translate("could not read /a: b"),
            Some(("không thể đọc /a: b".to_owned(), true))
        );
        assert_eq!(
            table.translate("clip.mp4 has no audio stream"),
            Some(("clip.mp4 không có âm thanh".to_owned(), false))
        );
        assert_eq!(
            sentence("không thể đọc /a: b".to_owned()),
            "Không thể đọc /a: b"
        );
        assert_eq!(sentence("đã có mẫu".to_owned()), "Đã có mẫu");
        assert_eq!(sentence("/a/b: x".to_owned()), "/a/b: x");
    }

    /// Every template in every table reads: the English has its arguments'
    /// holes in the order the code formats them, and the translation the
    /// same holes, each as often, in whatever order the language wants.
    #[test]
    fn every_template_has_the_same_holes_in_both_languages() {
        for (code, text) in TABLES {
            let messages: HashMap<String, String> =
                serde_json::from_str(text).expect("the table reads");
            assert!(messages.len() > 200, "{code}: the table is missing");
            for (english, said) in &messages {
                let read = Template::parse(english)
                    .unwrap_or_else(|| panic!("{code}: {english:?} does not parse"));
                let written = Template::parse(said)
                    .unwrap_or_else(|| panic!("{code}: {said:?} does not parse"));
                let in_order: Vec<usize> = (0..read.holes.len()).collect();
                assert_eq!(
                    read.holes, in_order,
                    "{code}: {english:?} numbers its holes"
                );
                let mut holes = written.holes.clone();
                holes.sort_unstable();
                assert_eq!(holes, in_order, "{code}: {said:?} has {english:?}'s holes");
                assert_ne!(english, said, "{code}: {english:?} is not translated");
            }
        }
    }

    /// Every template, filled in, is read back by itself and no other: one
    /// that opens with an argument, or has fewer words, never takes a
    /// message meant for another; nor, after a file's path as `{}: {error}`
    /// writes them, does any take the path into its words.
    #[test]
    fn every_template_reads_back_as_its_own_translation() {
        let path = "/Users/an/Movies/Shop/clip 1.mp4";
        for (code, text) in TABLES {
            let own = crate::i18n::BUILT_IN
                .iter()
                .find(|(held, _)| held == code)
                .map_or("{}", |(_, own)| own);
            let table = Table::build(text, own).expect("the table reads");
            let messages: HashMap<String, String> =
                serde_json::from_str(text).expect("the table reads");
            for (english, said) in &messages {
                let read = Template::parse(english).expect("parses");
                let arguments: Vec<String> = (0..read.arity()).map(|n| format!("«{n}»")).collect();
                let message = read.fill(&arguments);
                let expected = Template::parse(said).expect("parses").fill(&arguments);
                assert_eq!(
                    table.translate(&message).map(|(said, _)| said),
                    Some(expected.clone()),
                    "{code}: {message:?}"
                );
                assert_eq!(
                    table
                        .translate(&format!("{path}: {message}"))
                        .map(|(said, _)| said),
                    Some(format!("{path}: {expected}")),
                    "{code}: {message:?} after a path"
                );
            }
        }
    }

    /// What concat-effects says of a picture package written for `format`
    /// that it will not load: the package's id, then why.
    fn refusal(format: u32) -> String {
        let manifest = format!(
            "format = {format}\n[effect]\nid = \"someone.glow\"\nname = \"Glow\"\n\
             kind = \"effect\"\n[wgsl]\nentry = \"effect.wgsl\"\n"
        );
        let shader = "fn effect(uv: vec2<f32>) -> vec4<f32> { return sample(uv); }";
        match concat_effects::Package::from_sources(&manifest, None, Some(shader)) {
            Ok(_) => panic!("a package for format {format} loaded"),
            Err(error) => error.to_string(),
        }
    }

    /// In a Vietnamese window, messages the crates under it word come out
    /// in Vietnamese, inside the window's own words, after a file's path
    /// or a package's id and as a sentence of their own, and one behind
    /// words the table does not know as it came; in an English one, as the
    /// crates wrote them.
    #[test]
    fn the_engine_s_messages_read_in_the_interface_s_language() {
        let _language = crate::i18n::language_lock();
        let root = std::env::temp_dir().join(format!("concat-messages-{}", std::process::id()));
        let dirs = concat_host::AppDirs::under(&root);
        let format = concat_effects::FORMAT;
        let mut messages: Vec<String> = [
            "could not listen to /Users/an/Movies/clip.mp4: /Users/an/Movies/clip.mp4 has no audio stream",
            "Không thể gộp clip: The selected clips changed while merging. Please try again.",
            "a template named \"Shop template\" already exists",
            "Select two or more distinct video clips to merge.",
            "open failed for /Users/an/Movies/clip.mov: Invalid data found when processing input",
            "Không thể nhập /Users/an/look.cube: line 3: a 1D table; only 3D tables are read",
            "could not write /Volumes/USB/Shop/concat.json: No space left on device (os error 28)",
            "a export is already running - wait for it or cancel it first",
            "Tiny (English)",
            "Xem trước thất bại: no layer decoded for the paused preview: /Users/an/Movies/clip.mov: decode failed for /Users/an/Movies/clip.mov: End of file",
            "Chống rung: /Users/an/Movies/clip.mov: open failed for /Users/an/Movies/clip.mov: No such file or directory",
            "Xuất thất bại: filter failed for /Users/an/Movies/out.mp4: Invalid argument",
            "Could not import: open failed for /Users/an/Movies/clip.mov: Invalid data found when processing input",
        ]
        .map(str::to_owned)
        .into();
        // The toasts for custom packages that did not load, one and several.
        messages.extend([
            format!("Không tải được gói tùy chỉnh: {}", refusal(format + 1)),
            format!(
                "Không tải được 2 gói tùy chỉnh; gói đầu tiên: {}",
                refusal(1)
            ),
        ]);
        crate::i18n::select("vi", &dirs);
        let vietnamese: Vec<String> = messages.iter().map(|message| localize(message)).collect();
        crate::i18n::select(crate::i18n::ENGLISH, &dirs);
        let english: Vec<String> = messages.iter().map(|message| localize(message)).collect();
        let mut expected: Vec<String> = [
            "Không nghe được giọng trong /Users/an/Movies/clip.mp4: /Users/an/Movies/clip.mp4 không có âm thanh",
            "Không thể gộp clip: Các clip đã chọn đã thay đổi trong lúc gộp. Hãy thử lại.",
            "Đã có mẫu tên “Shop template”",
            "Chọn từ hai clip video khác nhau trở lên để gộp.",
            "Không mở được /Users/an/Movies/clip.mov: dữ liệu không hợp lệ: tệp có thể bị hỏng hoặc có định dạng PAO không đọc được",
            "Không thể nhập /Users/an/look.cube: dòng 3: đây là bảng 1D; PAO chỉ đọc bảng 3D",
            "Không thể ghi /Volumes/USB/Shop/concat.json: ổ đĩa đã hết chỗ trống (lỗi hệ thống 28)",
            "Đang có một lượt xuất hoặc gộp clip khác chạy: hãy đợi xong hoặc hủy nó trước",
            "Tiny (tiếng Anh)",
            "Xem trước thất bại: không giải mã được lớp nào cho khung hình xem trước: /Users/an/Movies/clip.mov: không giải mã được /Users/an/Movies/clip.mov: đã đến cuối tệp",
            "Chống rung: /Users/an/Movies/clip.mov: không mở được /Users/an/Movies/clip.mov: không có tệp hoặc thư mục đó",
            "Xuất thất bại: bộ lọc không xử lý được /Users/an/Movies/out.mp4: tham số không hợp lệ",
            "Could not import: open failed for /Users/an/Movies/clip.mov: Invalid data found when processing input",
        ]
        .map(str::to_owned)
        .into();
        expected.extend([
            format!(
                "Không tải được gói tùy chỉnh: someone.glow: gói viết theo định dạng gói {}, còn bản PAO này chỉ đọc được đến định dạng {format}: cần một phiên bản mới hơn",
                format + 1
            ),
            "Không tải được 2 gói tùy chỉnh; gói đầu tiên: someone.glow: gói hình ảnh này viết theo định dạng 1, bản PAO này không còn vẽ được nữa: gói cần `format = 2` và một shader (xem hướng dẫn viết gói)".to_owned(),
        ]);
        assert_eq!(vietnamese, expected);
        assert_eq!(english, messages);
    }
}
