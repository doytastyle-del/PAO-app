// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! The interface's words in other languages.
//!
//! A locale is one JSON file of keys to words - `"export.tenBitColour":
//! "10-Bit-Farbe"` - and a `_` entry naming the language in its own words.
//! A key is dotted lowerCamelCase: the area of the interface the string
//! belongs to (`common` for one used all over), then a name for it. Every
//! string a person reads passes through [`t`] here or `I18n.t` in the
//! `.slint` tree by its key. `en.json` holds the English for every key and
//! sits under whatever language is chosen, so a string with no translation
//! yet reads in English rather than as a key, and adding a language is
//! adding a file.
//!
//! The locales hold the app's own interface and nothing else, so they stay
//! the size of the interface. Effects, filters, transitions and text
//! presets are data, whose words are the English they carry, shipped or
//! not; a package's are put into a language by that language's table in
//! `effect_names`, where it has one, and read as its manifest writes them
//! where it has none.
//!
//! Two places hold locales. The ones the app ships live in `locales/` next
//! to this crate's `src/` and are compiled in. Anyone can add or correct a
//! language without a build by dropping `<code>.json` into the `locales`
//! folder of the app's config directory; a file there with a shipped
//! locale's code lays its entries over the shipped ones, so a correction
//! is a file of the lines that change.
//!
//! Until a language is chosen in Settings, the interface is in the
//! system's: the first of the person's preferred languages that a shipped
//! locale answers to, else English. A choice, English included, is kept
//! and wins from then on.
//!
//! One lookup is a hash-map read behind a read lock, and the active
//! catalogue is swapped whole, so changing language is one write and every
//! string reads it on its next evaluation. A file from before keys, keyed
//! by the English itself, still loads: each English line is read as the
//! key `en.json` gives it.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::{Arc, OnceLock, RwLock};

use concat_host::AppDirs;

/// A language the interface can be in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Language {
    /// The locale's code, and the name of its file: "de", "pt-BR", ...
    pub code: String,
    /// The language's name for itself, as Settings lists it: whoever is
    /// stranded in a language they cannot read must still recognise their
    /// own.
    pub name: String,
}

/// The language of the keys, and the interface's when the system asks
/// for none the app ships.
pub const ENGLISH: &str = "en";

/// The locales the app ships, as `(code, file)`. `en.json` is the
/// inventory - every key, with its English - which is what a translator
/// starts a new file from, and what every language falls back to.
pub(crate) const BUILT_IN: [(&str, &str); 27] = [
    ("en", include_str!("../locales/en.json")),
    ("ar", include_str!("../locales/ar.json")),
    ("az", include_str!("../locales/az.json")),
    ("bn", include_str!("../locales/bn.json")),
    ("de", include_str!("../locales/de.json")),
    ("es", include_str!("../locales/es.json")),
    ("fa", include_str!("../locales/fa.json")),
    ("fr", include_str!("../locales/fr.json")),
    ("he", include_str!("../locales/he.json")),
    ("hi", include_str!("../locales/hi.json")),
    ("hr", include_str!("../locales/hr.json")),
    ("hu", include_str!("../locales/hu.json")),
    ("id", include_str!("../locales/id.json")),
    ("it", include_str!("../locales/it.json")),
    ("ja", include_str!("../locales/ja.json")),
    ("ko", include_str!("../locales/ko.json")),
    ("nl", include_str!("../locales/nl.json")),
    ("pl", include_str!("../locales/pl.json")),
    ("pt-BR", include_str!("../locales/pt-BR.json")),
    ("ru", include_str!("../locales/ru.json")),
    ("th", include_str!("../locales/th.json")),
    ("tr", include_str!("../locales/tr.json")),
    ("uk", include_str!("../locales/uk.json")),
    ("ur", include_str!("../locales/ur.json")),
    ("vi", include_str!("../locales/vi.json")),
    ("zh-Hans", include_str!("../locales/zh-Hans.json")),
    ("zh-TW", include_str!("../locales/zh-TW.json")),
];

/// One language's strings.
struct Catalog {
    code: String,
    strings: HashMap<String, String>,
}

fn active() -> &'static RwLock<Option<Arc<Catalog>>> {
    static ACTIVE: OnceLock<RwLock<Option<Arc<Catalog>>>> = OnceLock::new();
    ACTIVE.get_or_init(|| RwLock::new(None))
}

/// The English for every key, read once: what a key no locale translates
/// reads as, and - turned round - how a file keyed by the English is read.
struct English {
    by_key: HashMap<String, String>,
    by_text: HashMap<String, String>,
}

fn english() -> &'static English {
    static ENGLISH_STRINGS: OnceLock<English> = OnceLock::new();
    ENGLISH_STRINGS.get_or_init(|| {
        let by_key = parse(BUILT_IN[0].1)
            .map(|(_, strings)| strings)
            .unwrap_or_default();
        let by_text = by_key
            .iter()
            .map(|(key, text)| (text.clone(), key.clone()))
            .collect();
        English { by_key, by_text }
    })
}

/// A locale's lines keyed as the app asks for them: a line keyed by the
/// English itself, as every file was before keys, moved to the key
/// `en.json` gives that English. A key `en.json` does not know is kept, and
/// never asked for.
fn keyed(strings: HashMap<String, String>) -> HashMap<String, String> {
    let english = english();
    strings
        .into_iter()
        .map(|(key, value)| {
            if english.by_key.contains_key(&key) {
                (key, value)
            } else {
                match english.by_text.get(&key) {
                    Some(real) => (real.clone(), value),
                    None => (key, value),
                }
            }
        })
        .collect()
}

/// Where a machine's own locales live.
pub fn user_dir(dirs: &AppDirs) -> std::path::PathBuf {
    dirs.config.join("locales")
}

/// Every language on offer: English, then the shipped locales, then any
/// the machine adds, each once, by code. A machine's file for a shipped
/// code renames it if its `_` entry says so.
pub fn languages(dirs: &AppDirs) -> Vec<Language> {
    let mut out: Vec<Language> = vec![Language {
        code: ENGLISH.to_owned(),
        name: "English".to_owned(),
    }];
    for (code, text) in BUILT_IN {
        if code == ENGLISH {
            continue;
        }
        if let Some((name, _)) = parse(text) {
            out.push(Language {
                code: code.to_owned(),
                name,
            });
        }
    }
    let mut added: Vec<Language> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(user_dir(dirs)) {
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(code) = path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_suffix(".json"))
                .filter(|code| !code.is_empty())
            else {
                continue;
            };
            let Some((name, _)) = std::fs::read_to_string(&path)
                .ok()
                .and_then(|text| parse(&text))
            else {
                continue;
            };
            match out.iter_mut().find(|held| held.code == code) {
                Some(held) => {
                    if !name.is_empty() {
                        held.name = name;
                    }
                }
                None => added.push(Language {
                    code: code.to_owned(),
                    name: if name.is_empty() {
                        code.to_owned()
                    } else {
                        name
                    },
                }),
            }
        }
    }
    added.sort_by(|a, b| a.code.cmp(&b.code));
    out.extend(added);
    out
}

/// The shipped locale the system asks for: the first of the person's
/// preferred languages, in the system's order, that one answers to, and
/// English when none does. What the interface is in until a language is
/// chosen.
pub fn system() -> &'static str {
    sys_locale::get_locales()
        .find_map(|tag| shipped_for(&tag))
        .unwrap_or(ENGLISH)
}

/// The shipped locale a system's language tag reads in: "vi-VN" is `vi`,
/// "pt-BR" is `pt-BR`, "en-US" is English. Chinese goes by its script -
/// Traditional is `zh-TW`, Simplified `zh-Hans` - or, with none named, by
/// its region, as Windows names it ("zh-HK", "zh-CN"). A language shipped
/// once is that locale whatever the region: "pt-PT" reads Brazilian
/// Portuguese sooner than English. POSIX's "C" is English: a Linux
/// session with `LC_MESSAGES=C` or `LC_ALL=C` over a `LANG` in another
/// language asks for its messages in English, and sys-locale lists the
/// "C" first. `None` for a language nothing ships.
fn shipped_for(tag: &str) -> Option<&'static str> {
    // sys-locale gives BCP 47 on every platform, Linux's environment
    // included; a POSIX name is read too, for safety, losing its encoding
    // and modifier: "vi_VN.UTF-8" is "vi-VN".
    let tag: String = tag
        .chars()
        .take_while(|c| *c != '.' && *c != '@')
        .map(|c| if c == '_' { '-' } else { c })
        .collect();
    if tag.eq_ignore_ascii_case("C") || tag.eq_ignore_ascii_case("POSIX") {
        return Some(ENGLISH);
    }
    let shipped = || BUILT_IN.iter().map(|(code, _)| *code);
    if let Some(code) = shipped().find(|code| code.eq_ignore_ascii_case(&tag)) {
        return Some(code);
    }
    let mut subtags = tag.split('-').filter(|subtag| !subtag.is_empty());
    let language = subtags.next()?;
    if language.eq_ignore_ascii_case("zh") {
        let rest: Vec<&str> = subtags.collect();
        let named = |name: &str| rest.iter().any(|subtag| subtag.eq_ignore_ascii_case(name));
        let traditional =
            named("Hant") || (!named("Hans") && (named("TW") || named("HK") || named("MO")));
        return Some(if traditional { "zh-TW" } else { "zh-Hans" });
    }
    shipped().find(|code| {
        code.split('-')
            .next()
            .is_some_and(|held| held.eq_ignore_ascii_case(language))
    })
}

/// Makes `code` the interface's language: the shipped locale of that code,
/// with the machine's own file of the same code laid over it. English, or
/// a code nothing answers to, is `en.json`.
pub fn select(code: &str, dirs: &AppDirs) {
    let mut strings: HashMap<String, String> = HashMap::new();
    if code != ENGLISH
        && let Some((_, built_in)) = BUILT_IN
            .iter()
            .find(|(held, _)| *held == code)
            .and_then(|(_, text)| parse(text))
    {
        strings = built_in;
    }
    if let Some((_, own)) = std::fs::read_to_string(user_dir(dirs).join(format!("{code}.json")))
        .ok()
        .and_then(|text| parse(&text))
    {
        strings.extend(keyed(own));
    }
    let catalog = (!strings.is_empty() || code != ENGLISH).then(|| {
        Arc::new(Catalog {
            code: code.to_owned(),
            strings,
        })
    });
    if let Ok(mut slot) = active().write() {
        *slot = catalog;
    }
}

/// The code of the language the interface is in.
pub fn current() -> String {
    active()
        .read()
        .ok()
        .and_then(|slot| slot.as_ref().map(|catalog| catalog.code.clone()))
        .unwrap_or_else(|| ENGLISH.to_owned())
}

/// `key` in the interface's language: its translation, else its English,
/// else - a key nothing lists - the key itself.
pub fn t(key: &str) -> String {
    translated(key)
        .or_else(|| english().by_key.get(key).cloned())
        .unwrap_or_else(|| key.to_owned())
}

/// The active language's line for `key`, if it has one.
fn translated(key: &str) -> Option<String> {
    active()
        .read()
        .ok()
        .and_then(|slot| slot.as_ref()?.strings.get(key).cloned())
}

/// [`t`], with `{0}`, `{1}`, ... replaced by `args` in order.
pub fn tf(key: &str, args: &[&dyn Display]) -> String {
    fill(&t(key), args)
}

/// `{0}`, `{1}`, ... in `text` replaced by `args`.
fn fill(text: &str, args: &[&dyn Display]) -> String {
    let mut out = text.to_owned();
    for (index, arg) in args.iter().enumerate() {
        out = out.replace(&format!("{{{index}}}"), &arg.to_string());
    }
    out
}

/// A timeline's stored name as the window shows it. Names of the shape a
/// timeline is given unasked - "Timeline", "Timeline 2" - read in the
/// interface's language; any other name reads as it was typed. The
/// document keeps the English, so the next timeline's number, and a window
/// in another language, read it as before. [`stored_timeline_name`] is the
/// way back.
pub fn timeline_name(name: &str) -> String {
    if name == "Timeline" {
        return t("studio.timelineUnnumbered");
    }
    match name.strip_prefix("Timeline ") {
        Some(number) if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) => {
            tf("studio.timelineNumber", &[&number])
        }
        _ => name.to_owned(),
    }
}

/// What a timeline name typed in the window is stored as: the window's
/// own words for a name given unasked - "Dòng thời gian 2" in a Vietnamese
/// window - go back to the English the document keeps, "Timeline 2", so
/// the next timeline is numbered after it as one named in English is; any
/// other name is stored as typed. The way back from [`timeline_name`].
pub fn stored_timeline_name(typed: &str) -> String {
    if typed == t("studio.timelineUnnumbered") {
        return "Timeline".to_owned();
    }
    let numbered = t("studio.timelineNumber");
    if let Some((prefix, suffix)) = numbered.split_once("{0}")
        && let Some(number) = typed
            .strip_prefix(prefix)
            .and_then(|rest| rest.strip_suffix(suffix))
        && !number.is_empty()
        && number.bytes().all(|b| b.is_ascii_digit())
    {
        return format!("Timeline {number}");
    }
    typed.to_owned()
}

/// A locale file's name for its language and its strings. `None` for a
/// file that is not a JSON object.
fn parse(text: &str) -> Option<(String, HashMap<String, String>)> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let object = value.as_object()?;
    let name = object
        .get("_")
        .and_then(|meta| meta.get("name"))
        .and_then(|name| name.as_str())
        .unwrap_or_default()
        .to_owned();
    let strings = object
        .iter()
        .filter(|(key, _)| key.as_str() != "_")
        .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
        .collect();
    Some((name, strings))
}

/// One test at a time may choose the language, since it is the process's;
/// and a test that reads English must hold this too, or it reads whatever
/// another thread chose (audit 2026-09-28, the two locale-flaky tests).
#[cfg(test)]
pub(crate) fn language_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn language() -> std::sync::MutexGuard<'static, ()> {
        language_lock()
    }

    /// The inventory: every key the app can ask for, as `en.json` lists
    /// them with their English. `scripts/locales.py` keeps it in step with
    /// the source.
    fn inventory() -> HashMap<String, String> {
        parse(BUILT_IN[0].1).expect("en.json parses").1
    }

    /// The names a timeline is given unasked read in the window's
    /// language; one somebody typed, or one only shaped like them, reads
    /// as it was typed.
    #[test]
    fn a_timeline_named_unasked_reads_in_the_window_s_language() {
        let _language = language();
        let root =
            std::env::temp_dir().join(format!("concat-timeline-names-{}", std::process::id()));
        let dirs = concat_host::AppDirs::under(&root);
        select("vi", &dirs);
        let named: Vec<String> = [
            "Timeline 1",
            "Timeline 12",
            "Timeline",
            "Timeline 2 v10",
            "Timeline x",
            "Bản dựng TikTok",
        ]
        .into_iter()
        .map(timeline_name)
        .collect();
        select(ENGLISH, &dirs);
        assert_eq!(
            named,
            [
                "Dòng thời gian 1",
                "Dòng thời gian 12",
                "Dòng thời gian",
                "Timeline 2 v10",
                "Timeline x",
                "Bản dựng TikTok"
            ]
        );
        assert_eq!(timeline_name("Timeline 3"), "Timeline 3");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A name typed in the window's own words for one given unasked is
    /// stored in the English the document keeps, so the next timeline is
    /// numbered after it; in English, and for any other name, as typed.
    #[test]
    fn a_timeline_name_typed_in_the_window_s_words_is_stored_in_english() {
        let _language = language();
        let root =
            std::env::temp_dir().join(format!("concat-timeline-stored-{}", std::process::id()));
        let dirs = concat_host::AppDirs::under(&root);
        select("vi", &dirs);
        let stored: Vec<String> = [
            "Dòng thời gian 3",
            "Dòng thời gian",
            "Dòng thời gian x",
            "Bản dựng TikTok",
            "Timeline 4",
        ]
        .into_iter()
        .map(stored_timeline_name)
        .collect();
        select(ENGLISH, &dirs);
        assert_eq!(
            stored,
            [
                "Timeline 3",
                "Timeline",
                "Dòng thời gian x",
                "Bản dựng TikTok",
                "Timeline 4"
            ]
        );
        for typed in ["Timeline 5", "Timeline", "Cut A"] {
            assert_eq!(stored_timeline_name(typed), typed);
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn every_shipped_locale_parses_names_itself_and_keys_off_the_inventory() {
        let inventory = inventory();
        assert!(inventory.len() > 100, "the inventory is missing");
        for (code, text) in BUILT_IN {
            let (name, strings) = parse(text).unwrap_or_else(|| panic!("{code}.json parses"));
            assert!(!name.is_empty(), "{code}.json names its language");
            for key in strings.keys() {
                assert!(
                    inventory.contains_key(key),
                    "{code}.json translates {key:?}, which nothing asks for"
                );
            }
            if code != ENGLISH {
                // A shipped translation covers the inventory: a missing
                // line would read in English in the middle of a page.
                let missing: Vec<&String> = inventory
                    .keys()
                    .filter(|key| !strings.contains_key(*key))
                    .collect();
                assert!(missing.is_empty(), "{code}.json lacks {missing:?}");
            }
        }
    }

    /// Every file in `locales/` is compiled in, and nothing else is: a
    /// language dropped into the folder and never listed here would be
    /// one the README promises and Settings does not offer. English
    /// first, as the inventory, then the rest by code.
    #[test]
    fn every_locale_file_ships_and_each_once() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("locales");
        let mut files: Vec<String> = std::fs::read_dir(&folder)
            .expect("the locales folder")
            .flatten()
            .filter_map(|entry| {
                entry
                    .file_name()
                    .to_str()?
                    .strip_suffix(".json")
                    .map(str::to_owned)
            })
            .collect();
        files.sort();
        let mut shipped: Vec<String> = BUILT_IN.iter().map(|(code, _)| code.to_string()).collect();
        assert_eq!(shipped[0], ENGLISH);
        let rest = shipped[1..].to_vec();
        let mut sorted = rest.clone();
        sorted.sort();
        assert_eq!(
            rest, sorted,
            "BUILT_IN lists the locales by code after English"
        );
        shipped.sort();
        assert_eq!(shipped, files);
    }

    #[test]
    fn both_chinese_standards_ship_under_their_own_names() {
        let names: HashMap<&str, String> = BUILT_IN
            .iter()
            .map(|(code, text)| (*code, parse(text).expect("parses").0))
            .collect();
        assert_eq!(names["zh-Hans"], "简体中文");
        assert_eq!(names["zh-TW"], "繁體中文");
        // The two files are different translations, not one in two scripts
        // with a handful of lines swapped: the Taiwan file speaks of
        // 檔案 and 影片, the mainland file of 文件 and 视频.
        let hans = parse(BUILT_IN.iter().find(|(c, _)| *c == "zh-Hans").unwrap().1)
            .unwrap()
            .1;
        let tw = parse(BUILT_IN.iter().find(|(c, _)| *c == "zh-TW").unwrap().1)
            .unwrap()
            .1;
        assert_eq!(hans["common.export"], "导出");
        assert_eq!(tw["common.export"], "匯出");
        assert_eq!(hans["common.settings"], "设置");
        assert_eq!(tw["common.settings"], "設定");
    }

    /// Every key is dotted lowerCamelCase: an area, then a name for the
    /// string in it.
    #[test]
    fn every_key_is_dotted_lower_camel_case() {
        for key in inventory().keys() {
            let segments: Vec<&str> = key.split('.').collect();
            let fine = segments.len() >= 2
                && segments.iter().all(|segment| {
                    segment.starts_with(|c: char| c.is_ascii_lowercase())
                        && segment.chars().all(|c| c.is_ascii_alphanumeric())
                });
            assert!(fine, "{key:?} is not an area and a name in lowerCamelCase");
        }
    }

    /// A machine's own file from before keys, keyed by the English, still
    /// lays its lines over the shipped ones.
    #[test]
    fn a_file_keyed_by_the_english_still_reads() {
        let _language = language();
        let root = std::env::temp_dir().join(format!("concat-i18n-l-{}", std::process::id()));
        let dirs = AppDirs::under(&root);
        std::fs::create_dir_all(user_dir(&dirs)).expect("a locales folder");
        std::fs::write(
            user_dir(&dirs).join("de.json"),
            r#"{ "_": { "name": "Deutsch" }, "Settings": "Optionen", "common.export": "Ausgabe" }"#,
        )
        .expect("writes");
        select("de", &dirs);
        assert_eq!(t("common.settings"), "Optionen");
        assert_eq!(t("common.export"), "Ausgabe");
        select(ENGLISH, &dirs);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A system's language tag, in BCP 47 as sys-locale gives it on every
    /// platform (and a POSIX name, read for safety), reads in the shipped
    /// locale of its language; POSIX's "C" in English; a language nothing
    /// ships in none.
    #[test]
    fn a_system_language_reads_in_its_shipped_locale() {
        for (tag, code) in [
            ("vi", Some("vi")),
            ("vi-VN", Some("vi")),
            ("vi_VN.UTF-8", Some("vi")),
            ("de_DE.UTF-8@euro", Some("de")),
            ("en-US", Some(ENGLISH)),
            ("en_GB", Some(ENGLISH)),
            ("pt-BR", Some("pt-BR")),
            ("pt_BR.UTF-8", Some("pt-BR")),
            ("pt-PT", Some("pt-BR")),
            ("zh-Hant-TW", Some("zh-TW")),
            ("zh-Hant", Some("zh-TW")),
            ("zh-TW", Some("zh-TW")),
            ("zh-HK", Some("zh-TW")),
            ("zh-Hans-CN", Some("zh-Hans")),
            ("zh-Hans-HK", Some("zh-Hans")),
            ("zh-CN", Some("zh-Hans")),
            ("zh_CN.UTF-8", Some("zh-Hans")),
            ("zh", Some("zh-Hans")),
            ("az-Latn-AZ", Some("az")),
            ("FR-ca", Some("fr")),
            ("C", Some(ENGLISH)),
            ("C.UTF-8", Some(ENGLISH)),
            ("POSIX", Some(ENGLISH)),
            ("sv-SE", None),
            ("tlh", None),
            ("", None),
        ] {
            let read = shipped_for(tag);
            assert_eq!(read, code, "{tag:?}");
            // Every answer is a locale the app ships, the Chinese ones
            // named by hand included.
            if let Some(read) = read {
                assert!(
                    BUILT_IN.iter().any(|(held, _)| *held == read),
                    "{tag:?} reads as {read:?}, which is not shipped"
                );
            }
        }
        // Whatever the system says, the answer is a locale the app ships.
        assert!(BUILT_IN.iter().any(|(held, _)| *held == system()));
    }

    #[test]
    fn placeholders_fill_in_order() {
        assert_eq!(fill("{1} of {0}", &[&3, &"a"]), "a of 3");
        assert_eq!(fill("plain", &[&1]), "plain");
    }

    /// A key no locale translates reads in English; one nothing lists at
    /// all reads as itself.
    #[test]
    fn a_missing_translation_reads_as_the_key() {
        let _language = language();
        let root = std::env::temp_dir().join(format!("concat-i18n-{}", std::process::id()));
        let dirs = AppDirs::under(&root);
        select("de", &dirs);
        assert_eq!(current(), "de");
        assert_eq!(t("a key nobody translated"), "a key nobody translated");
        assert_ne!(t("common.settings"), "Settings");
        select(ENGLISH, &dirs);
        assert_eq!(t("common.settings"), "Settings");
    }
}
