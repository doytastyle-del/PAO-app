// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! What the effect catalogue's words are called in the interface's
//! language.
//!
//! The packages name and describe themselves, their shelves and their
//! knobs in English, in manifests that are the package format's and the
//! same in every build. A language's words for them live in
//! `locales/effects/<code>.json`, beside the interface's own strings:
//! package names and descriptions by id, and shelf, group, knob, choice
//! and unit labels by the English they translate. Anything a table lacks -
//! someone's own package, a word not yet translated - stays as its
//! manifest says it, so a new package is never nameless.
//!
//! The library's search reads both: what a card shows and what its
//! manifest says, each [`folded`] as what is typed is (see [`found`]), so
//! a word is found whichever language it was typed in and whether or not
//! its marks were.

use std::collections::HashMap;
use std::sync::OnceLock;

/// One language's words for the catalogue.
#[derive(serde::Deserialize)]
struct Table {
    /// Package names by package id.
    #[serde(default)]
    names: HashMap<String, String>,
    /// Package descriptions by package id.
    #[serde(default)]
    descriptions: HashMap<String, String>,
    /// Shelf names by the English category or shelf.
    #[serde(default)]
    shelves: HashMap<String, String>,
    /// The subheads knobs are grouped under, by their English.
    #[serde(default)]
    groups: HashMap<String, String>,
    /// Knob labels by their English.
    #[serde(default)]
    knobs: HashMap<String, String>,
    /// A list knob's choices by their English.
    #[serde(default)]
    choices: HashMap<String, String>,
    /// The units a knob's number is in, by their English: "words/s".
    #[serde(default)]
    units: HashMap<String, String>,
}

/// The tables this build carries, by language code.
const TABLES: &[(&str, &str)] = &[("vi", include_str!("../locales/effects/vi.json"))];

/// `code`'s table, when this build carries one.
fn table(code: &str) -> Option<&'static Table> {
    static PARSED: OnceLock<HashMap<&'static str, Table>> = OnceLock::new();
    PARSED
        .get_or_init(|| {
            TABLES
                .iter()
                .filter_map(|(code, text)| match serde_json::from_str::<Table>(text) {
                    Ok(table) => Some((*code, table)),
                    Err(error) => {
                        log::warn!("effect names: the {code} table does not read: {error}");
                        None
                    }
                })
                .collect()
        })
        .get(code)
}

/// `key` in the interface's language from the table `pick` names, or
/// `english` where it has none.
fn look_up(pick: impl Fn(&Table) -> &HashMap<String, String>, key: &str, english: &str) -> String {
    table(&crate::i18n::current())
        .and_then(|table| pick(table).get(key))
        .cloned()
        .unwrap_or_else(|| english.to_owned())
}

/// The package `id`'s name, `english` as its manifest gives it.
pub fn name(id: &str, english: &str) -> String {
    look_up(|table| &table.names, id, english)
}

/// The package `id`'s description, `english` as its manifest gives it.
pub fn description(id: &str, english: &str) -> String {
    look_up(|table| &table.descriptions, id, english)
}

/// A shelf's name, by its English.
pub fn shelf(english: &str) -> String {
    look_up(|table| &table.shelves, english, english)
}

/// A subhead knobs are grouped under, by its English.
pub fn group(english: &str) -> String {
    look_up(|table| &table.groups, english, english)
}

/// A knob's label, by its English.
pub fn knob(english: &str) -> String {
    look_up(|table| &table.knobs, english, english)
}

/// One of a list knob's choices, by its English.
pub fn choice(english: &str) -> String {
    look_up(|table| &table.choices, english, english)
}

/// The unit a knob's number is in, as the field beside it shows it, by
/// its English. How the number is read out goes by the English still
/// (the inspector's `format_of`).
pub fn unit(english: &str) -> String {
    look_up(|table| &table.units, english, english)
}

/// `text` as a search compares it: in lower case, with the marks
/// Vietnamese puts on its vowels - the five tones, and the hats, horn and
/// breve - taken off, and đ read as d. Typing "mo" finds "Làm mờ", and
/// "duong" finds "Đường cong". A mark sent as a character of its own after
/// its letter, as some Vietnamese keyboards send it, is taken off too.
pub fn folded(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .map(unmarked)
        .collect()
}

/// Whether what was typed into a library's search, `query`, is in any of
/// `words` - a card's name and description as it shows them and as its
/// manifest gives them - once both are [`folded`].
pub fn found(query: &str, words: &[&str]) -> bool {
    let query = folded(query.trim());
    words.iter().any(|word| folded(word).contains(&query))
}

/// A lower-case Vietnamese letter without its marks; anything else as it
/// is.
fn unmarked(letter: char) -> char {
    match letter {
        'à' | 'á' | 'ả' | 'ã' | 'ạ' | 'ă' | 'ằ' | 'ắ' | 'ẳ' | 'ẵ' | 'ặ' | 'â' | 'ầ' | 'ấ' | 'ẩ'
        | 'ẫ' | 'ậ' => 'a',
        'è' | 'é' | 'ẻ' | 'ẽ' | 'ẹ' | 'ê' | 'ề' | 'ế' | 'ể' | 'ễ' | 'ệ' => 'e',
        'ì' | 'í' | 'ỉ' | 'ĩ' | 'ị' => 'i',
        'ò' | 'ó' | 'ỏ' | 'õ' | 'ọ' | 'ô' | 'ồ' | 'ố' | 'ổ' | 'ỗ' | 'ộ' | 'ơ' | 'ờ' | 'ớ' | 'ở'
        | 'ỡ' | 'ợ' => 'o',
        'ù' | 'ú' | 'ủ' | 'ũ' | 'ụ' | 'ư' | 'ừ' | 'ứ' | 'ử' | 'ữ' | 'ự' => 'u',
        'ỳ' | 'ý' | 'ỷ' | 'ỹ' | 'ỵ' => 'y',
        'đ' => 'd',
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every table reads, names and describes every built-in package,
    /// translates every shelf, subhead, knob and choice the catalogue
    /// shows and every unit with a letter in it, and holds nothing that is
    /// not there: a package added or renamed, or a knob relabelled,
    /// upstream shows here, not as English in a Vietnamese window. The
    /// library's combined shelves are shelves too: the phone's pill bar
    /// offers them (media-pane.slint's `CategoryPillBar`) and
    /// `Package::matches_category` gathers them. A unit that reads the
    /// same in the language - K, dB, px - is listed as itself, so that a
    /// new one upstream is not let through unread; one of signs alone, %
    /// or °, needs no line.
    #[test]
    fn every_table_reads_and_names_the_catalogue_as_it_is() {
        let catalogue = concat_effects::Catalogue::builtin();
        let mut shelves: std::collections::HashSet<String> = [
            "Other",
            "Featured",
            "Retro & Film",
            "Optical & Lens",
            "Distortion & Glitch",
            "Shake & Motion",
            "Party & Club",
            "Light & Shadow",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        let mut groups = std::collections::HashSet::new();
        let mut knobs = std::collections::HashSet::new();
        let mut choices = std::collections::HashSet::new();
        let mut units = std::collections::HashSet::new();
        for package in catalogue.packages() {
            let meta = &package.manifest.effect;
            shelves.insert(meta.category.clone());
            shelves.extend(meta.shelves.iter().cloned());
            for param in &package.manifest.params {
                knobs.insert(param.label.clone());
                if !param.group.is_empty() {
                    groups.insert(param.group.clone());
                }
                choices.extend(param.labels.iter().cloned());
                if param.unit.chars().any(char::is_alphabetic) {
                    units.insert(param.unit.clone());
                }
            }
        }
        for (code, text) in TABLES {
            let table: Table = serde_json::from_str(text).expect("the table reads");
            for package in catalogue.packages() {
                let id = package.id();
                assert!(table.names.contains_key(id), "{code}: no name for {id}");
                if !package.manifest.effect.description.is_empty() {
                    assert!(
                        table.descriptions.contains_key(id),
                        "{code}: no description for {id}"
                    );
                }
            }
            // By the id a package goes by: one of its aliases is never
            // asked for.
            for id in table.names.keys() {
                assert!(
                    catalogue.get(id).is_some_and(|package| package.id() == id),
                    "{code}: {id} is not a package"
                );
            }
            for id in table.descriptions.keys() {
                assert!(
                    catalogue.get(id).is_some_and(|package| package.id() == id
                        && !package.manifest.effect.description.is_empty()),
                    "{code}: {id} is not a package with a description"
                );
            }
            let in_use = [
                ("shelf", &table.shelves, &shelves),
                ("group", &table.groups, &groups),
                ("knob", &table.knobs, &knobs),
                ("choice", &table.choices, &choices),
                ("unit", &table.units, &units),
            ];
            for (what, words, used) in in_use {
                for english in used.iter().filter(|word| !word.is_empty()) {
                    assert!(words.contains_key(english), "{code}: no {what} {english:?}");
                }
                for english in words.keys() {
                    assert!(
                        used.contains(english),
                        "{code}: {what} {english:?} is not used"
                    );
                }
            }
        }
    }

    /// A word the table lacks stays in its manifest's English.
    #[test]
    fn a_word_the_table_lacks_stays_english() {
        assert_eq!(name("someone.own", "Own"), "Own");
        assert_eq!(description("someone.own", "Their own."), "Their own.");
        assert_eq!(knob("No Such Knob"), "No Such Knob");
        assert_eq!(unit("%"), "%");
    }

    /// In a Vietnamese window the catalogue reads in Vietnamese - a package
    /// by its id, a shelf, subhead, knob, choice or unit by its English -
    /// and in an English one as its manifests write it.
    #[test]
    fn the_catalogue_reads_in_the_interface_s_language() {
        let _language = crate::i18n::language_lock();
        let root = std::env::temp_dir().join(format!("concat-effect-names-{}", std::process::id()));
        let dirs = concat_host::AppDirs::under(&root);
        let words = || {
            [
                name("concat.gaussian-blur", "Gaussian Blur"),
                description("concat.gaussian-blur", "A soft, even blur."),
                shelf("Blur"),
                group("Lightness"),
                knob("Radius"),
                choice("Heart"),
                knob("Pace"),
                unit("words/s"),
                unit("st"),
            ]
        };
        crate::i18n::select("vi", &dirs);
        let vietnamese = words();
        crate::i18n::select(crate::i18n::ENGLISH, &dirs);
        assert_eq!(
            vietnamese,
            [
                "Làm mờ Gauss",
                "Làm mờ mềm và đều.",
                "Làm mờ",
                "Ánh sáng",
                "Bán kính",
                "Trái tim",
                "Nhịp đọc",
                "chữ/s",
                "½ cung"
            ]
        );
        assert_eq!(
            words(),
            [
                "Gaussian Blur",
                "A soft, even blur.",
                "Blur",
                "Lightness",
                "Radius",
                "Heart",
                "Pace",
                "words/s",
                "st"
            ]
        );
    }

    /// A search reads past case, the marks on Vietnamese vowels and the
    /// bar on đ, whether a mark comes on its letter or after it, and
    /// leaves every other character as it is.
    #[test]
    fn a_search_folds_case_marks_and_the_barred_d() {
        assert_eq!(folded("Làm mờ Gauss"), "lam mo gauss");
        assert_eq!(folded("ĐƯỜNG CONG"), "duong cong");
        assert_eq!(folded("Hòa tan, Tỏa sáng"), "hoa tan, toa sang");
        // "mờ" as some keyboards send it: o, then its horn, then its tone.
        assert_eq!(folded("mo\u{31b}\u{300}"), "mo");
        assert_eq!(folded("Teal & Orange, 70s VHS"), "teal & orange, 70s vhs");
        // Every marked letter Vietnamese writes, in either case.
        let marked = "àáảãạăằắẳẵặâầấẩẫậèéẻẽẹêềếểễệìíỉĩịòóỏõọôồốổỗộơờớởỡợùúủũụưừứửữựỳýỷỹỵđ";
        assert_eq!(
            folded(marked),
            "aaaaaaaaaaaaaaaaaeeeeeeeeeeeiiiiiooooooooooooooooouuuuuuuuuuuyyyyyd"
        );
        assert_eq!(folded(&marked.to_uppercase()), folded(marked));
        assert!(folded("Làm mờ").contains(&folded("mo")));
        assert!(folded("Làm mờ").contains(&folded("MỜ")));
    }

    /// A search finds a card by what it shows or by what its manifest
    /// says, typed with its marks or without, in either case, and with
    /// the spaces around it that a search box keeps.
    #[test]
    fn a_search_finds_a_card_by_its_words_in_either_language() {
        let words = [
            "Làm mờ Gauss",
            "Làm mờ mềm và đều.",
            "Gaussian Blur",
            "A soft, even blur.",
        ];
        for typed in [
            "mo",
            "MỜ",
            "lam mo",
            "Làm mờ",
            " gauss ",
            "blur",
            "deu",
            "soft, even",
        ] {
            assert!(found(typed, &words), "{typed:?} finds it");
        }
        for typed in ["echo", "mờ gausss", "đều đều"] {
            assert!(!found(typed, &words), "{typed:?} does not");
        }
        assert!(found("duong", &["Đường cong", "Curves"]));
    }
}
