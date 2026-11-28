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
//! The library's search reads a card's words in the interface's language
//! and its manifest's name (see [`found`]). Typed with its marks, a word
//! is looked for as it is written; typed without them, [`folded`], so it
//! is found whichever language it was typed in.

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

/// Whether what was typed into a library's search, `query`, finds a card:
/// in `shown`, its name and description in the interface's language, or
/// in `english`, the name its manifest gives it.
///
/// Typed with marks - a tone, a hat, a horn or a breve on a vowel, or đ -
/// a query says which word it means, and is looked for as it is written,
/// in `shown` alone: "mờ" finds "Làm mờ" and not "một", "đen" finds "Đen
/// trắng" and not a lamp's "đèn". The one difference let through is where
/// a tone sits on an open oa, oe or uy, written either way (see
/// [`tones_placed`]). A tone, hat, horn or breve sent as a character of
/// its own after a Vietnamese vowel, as some keyboards send them, is first
/// put back on the vowel ([`composed`]), and the query is then one typed
/// with marks. Only a query left with no marked letter - typed without
/// marks, or with marks that cannot be placed - is [`folded`] and looked
/// for in `shown` folded the same way, and at the start of a word of
/// `english`: "mo" finds "Làm mờ" and "blur" finds "Gaussian Blur", but
/// "den" does not find "Golden Hour". A
/// Vietnamese window shows no English, and a card found by letters hidden
/// inside a word of it is found for no reason anyone can see; for that
/// the manifest's description is not searched at all.
pub fn found(query: &str, shown: &[&str], english: &str) -> bool {
    // A mark typed as a character of its own after its letter - as some
    // keyboards send "ậ", an a, a dot below and a hat - is put back on it.
    let query = composed(&query.trim().to_lowercase());
    if query.chars().any(|letter| unmarked(letter) != letter) {
        let placed = tones_placed(&query);
        return shown.iter().any(|words| {
            let words = tones_placed(&composed(&words.to_lowercase()));
            words.contains(&query) || words.contains(&placed)
        });
    }
    let query = folded(&query);
    shown.iter().any(|words| folded(words).contains(&query))
        || starts_a_word(&folded(english), &query)
}

/// Whether `query` comes at the start of one of `text`'s words.
fn starts_a_word(text: &str, query: &str) -> bool {
    let mut at_start = true;
    for (at, letter) in text.char_indices() {
        if at_start && text[at..].starts_with(query) {
            return true;
        }
        at_start = !letter.is_alphanumeric();
    }
    false
}

/// Each vowel of an oa, oe or uy: plain, then under each of the five
/// tones - grave, acute, hook, tilde and dot.
const TONED: [[char; 6]; 5] = [
    ['a', 'à', 'á', 'ả', 'ã', 'ạ'],
    ['e', 'è', 'é', 'ẻ', 'ẽ', 'ẹ'],
    ['o', 'ò', 'ó', 'ỏ', 'õ', 'ọ'],
    ['u', 'ù', 'ú', 'ủ', 'ũ', 'ụ'],
    ['y', 'ỳ', 'ý', 'ỷ', 'ỹ', 'ỵ'],
];

/// Every Vietnamese vowel, plain and with each tone in the order the
/// combining marks name them: grave, acute, hook above, tilde, dot below.
const VOWELS: [[char; 6]; 12] = [
    ['a', 'à', 'á', 'ả', 'ã', 'ạ'],
    ['ă', 'ằ', 'ắ', 'ẳ', 'ẵ', 'ặ'],
    ['â', 'ầ', 'ấ', 'ẩ', 'ẫ', 'ậ'],
    ['e', 'è', 'é', 'ẻ', 'ẽ', 'ẹ'],
    ['ê', 'ề', 'ế', 'ể', 'ễ', 'ệ'],
    ['i', 'ì', 'í', 'ỉ', 'ĩ', 'ị'],
    ['o', 'ò', 'ó', 'ỏ', 'õ', 'ọ'],
    ['ô', 'ồ', 'ố', 'ổ', 'ỗ', 'ộ'],
    ['ơ', 'ờ', 'ớ', 'ở', 'ỡ', 'ợ'],
    ['u', 'ù', 'ú', 'ủ', 'ũ', 'ụ'],
    ['ư', 'ừ', 'ứ', 'ử', 'ữ', 'ự'],
    ['y', 'ỳ', 'ý', 'ỷ', 'ỹ', 'ỵ'],
];

/// `text`, already in lower case, with each combining mark that follows a
/// Vietnamese vowel put on it: a tone (grave, acute, hook above, tilde,
/// dot below) or a hat, horn or breve, in whichever order they come - the
/// decomposed form puts a dot below before a hat. What it cannot place is
/// left as it was.
fn composed(text: &str) -> String {
    let split = |letter: char| {
        VOWELS.iter().find_map(|row| {
            let tone = row.iter().position(|held| *held == letter)?;
            Some((row[0], tone))
        })
    };
    let toned = |plain: char, tone: usize| {
        VOWELS
            .iter()
            .find(|row| row[0] == plain)
            .map_or(plain, |row| row[tone])
    };
    let tone_of = |mark: char| match mark {
        '\u{300}' => Some(1),
        '\u{301}' => Some(2),
        '\u{309}' => Some(3),
        '\u{303}' => Some(4),
        '\u{323}' => Some(5),
        _ => None,
    };
    let hatted = |plain: char, mark: char| match (plain, mark) {
        ('a', '\u{306}') => Some('ă'),
        ('a', '\u{302}') => Some('â'),
        ('e', '\u{302}') => Some('ê'),
        ('o', '\u{302}') => Some('ô'),
        ('o', '\u{31b}') => Some('ơ'),
        ('u', '\u{31b}') => Some('ư'),
        _ => None,
    };
    let mut out: Vec<char> = Vec::with_capacity(text.len());
    for letter in text.chars() {
        if let Some(last) = out.last_mut()
            && let Some((plain, tone)) = split(*last)
        {
            if let Some(mark) = tone_of(letter)
                && tone == 0
            {
                *last = toned(plain, mark);
                continue;
            }
            if let Some(hat) = hatted(plain, letter) {
                *last = toned(hat, tone);
                continue;
            }
        }
        out.push(letter);
    }
    out.into_iter().collect()
}

/// `text`, already in lower case, with the tone of an open oa, oe or uy
/// on its first vowel: "hoà" as "hòa", "khoẻ" as "khỏe", "thuỷ" as
/// "thủy". Both ways of writing them are taught and typed - the newer puts
/// the tone on the second vowel - while the tables write the older. A
/// syllable that goes on after them has it on the second either way
/// ("hoàng"), and so does the y after a qu ("quý").
fn tones_placed(text: &str) -> String {
    let toned = |letter: char| {
        TONED.iter().find_map(|vowel| {
            let tone = vowel[1..].iter().position(|held| *held == letter)?;
            Some((vowel[0], tone + 1))
        })
    };
    let under = |plain: char, tone: usize| {
        TONED
            .iter()
            .find(|vowel| vowel[0] == plain)
            .map_or(plain, |vowel| vowel[tone])
    };
    let mut letters: Vec<char> = text.chars().collect();
    for at in 1..letters.len() {
        let Some((second, tone)) = toned(letters[at]) else {
            continue;
        };
        let first = letters[at - 1];
        let open = letters.get(at + 1).is_none_or(|next| !next.is_alphabetic());
        let pair = (first == 'o' && matches!(second, 'a' | 'e'))
            || (first == 'u' && second == 'y' && (at < 2 || letters[at - 2] != 'q'));
        if open && pair {
            letters[at - 1] = under(first, tone);
            letters[at] = second;
        }
    }
    letters.into_iter().collect()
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

    /// Marks typed as characters of their own are put on their letters,
    /// whichever order they come in.
    #[test]
    fn marks_typed_apart_are_put_on_their_letters() {
        assert_eq!(composed("nha\u{323}\u{302}t"), "nhật");
        assert_eq!(composed("nha\u{302}\u{323}t"), "nhật");
        assert_eq!(composed("vie\u{302}\u{323}t"), "việt");
        assert_eq!(composed("tie\u{302}\u{301}ng"), "tiếng");
        assert_eq!(composed("đo\u{31b}\u{300}i"), "đời");
        assert_eq!(composed("cafe\u{301}"), "café");
        assert_eq!(composed("ok"), "ok");
    }

    /// Every table reads, names and describes every built-in package,
    /// names every retired one a package's `[[replaces]]` stands in for,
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
        let mut retired = std::collections::HashSet::new();
        for package in catalogue.packages() {
            let meta = &package.manifest.effect;
            shelves.insert(meta.category.clone());
            shelves.extend(meta.shelves.iter().cloned());
            retired.extend(
                package
                    .manifest
                    .replaces
                    .iter()
                    .map(|replaced| replaced.id.as_str())
                    .filter(|id| *id != package.id()),
            );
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
            // A retired package another stands in for is named too: the
            // window says what an older project's link to it became.
            for id in &retired {
                assert!(
                    table.names.contains_key(*id),
                    "{code}: no name for {id}, which a package replaces"
                );
            }
            // By the id a package goes by: one of its aliases is never
            // asked for.
            for id in table.names.keys() {
                assert!(
                    catalogue.get(id).is_some_and(|package| package.id() == id)
                        || retired.contains(id.as_str()),
                    "{code}: {id} is not a package, nor one a package replaces"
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

    /// A search finds a card by its words in the interface's language,
    /// typed with their marks or without - the marks on their letters or
    /// after them - in either case and with the spaces around it that a
    /// search box keeps, and by its manifest's name from the start of a
    /// word of it.
    #[test]
    fn a_search_finds_a_card_by_its_words_in_either_language() {
        let shown = ["Làm mờ Gauss", "Làm mờ mềm và đều."];
        let english = "Gaussian Blur";
        for typed in [
            "mo",
            "MỜ",
            "mo\u{31b}\u{300}",
            "lam mo",
            "Làm mờ",
            " gauss ",
            "blur",
            "deu",
            "gaussian bl",
        ] {
            assert!(found(typed, &shown, english), "{typed:?} finds it");
        }
        for typed in ["echo", "mờ gausss", "đều đều", "ussian", "lur"] {
            assert!(!found(typed, &shown, english), "{typed:?} does not");
        }
        assert!(found("duong", &["Đường cong"], "Curves"));
    }

    /// A query typed with its marks finds the words that carry them, and
    /// not those that only share its letters once the marks are off, nor
    /// an English name that holds them: black is not a lamp, blurred is not
    /// one, old is not cool. Typed without marks the same letters are
    /// anyone's, but still not from inside an English word.
    #[test]
    fn a_search_typed_with_marks_finds_only_the_words_that_carry_them() {
        let mono = ["Đen trắng gắt", "Trắng đen, tương phản gắt."];
        let neon = ["Cyberpunk", "Rực như đèn neon."];
        let golden = ["Giờ vàng", "Nắng chiều muộn."];
        let gaussian = ["Làm mờ Gauss", "Làm mờ mềm và đều."];
        let mirror = ["Gương", "Một nửa hình phản chiếu sang nửa kia."];
        let vintage = ["Cổ điển", "Ảnh in thập niên 70."];
        let cool = ["Lạnh", "Đưa hình về tông lạnh."];
        let keyer = ["Bỏ nền đen", "Xóa nền đen."];
        assert!(found("đen", &mono, "High Contrast Mono"));
        assert!(found("ĐEN", &mono, "High Contrast Mono"));
        assert!(!found("đen", &neon, "Cyberpunk"), "đèn is a lamp");
        assert!(!found("đen", &golden, "Golden Hour"));
        assert!(found("mờ", &gaussian, "Gaussian Blur"));
        assert!(!found("mờ", &mirror, "Mirror"), "một is one");
        assert!(!found("mờ", &keyer, "Remove Black"));
        assert!(found("cổ", &vintage, "Vintage"));
        assert!(!found("cổ", &cool, "Cool"));
        assert!(found("den", &neon, "Cyberpunk"));
        assert!(found("mo", &mirror, "Mirror"));
        assert!(found("co", &cool, "Cool"));
        assert!(!found("den", &golden, "Golden Hour"));
        assert!(!found("mo", &keyer, "Remove Black"));
    }

    /// Where the tone of an open oa, oe or uy sits is the one difference a
    /// query with marks is let have, since both ways are written: "hoà"
    /// finds "Hòa tan", and "hòa" a table written the newer way. A tone
    /// that differs is a different word.
    #[test]
    fn a_tone_on_either_vowel_of_an_open_oa_oe_or_uy_is_one_word() {
        assert_eq!(
            tones_placed("hoà tan, khoẻ, thuỷ, quý, hoàng, khoét, uỷ"),
            "hòa tan, khỏe, thủy, quý, hoàng, khoét, ủy"
        );
        assert_eq!(tones_placed("hòa tan, oa"), "hòa tan, oa");
        let dissolve = ["Hòa tan", "Cảnh này tan dần đều vào cảnh sau."];
        assert!(found("hoà tan", &dissolve, "Dissolve"));
        assert!(found("Khoá phông", &["Khóa phông xanh"], "Chroma Key"));
        assert!(found("hòa", &["Hoà tan"], "Dissolve"));
        // On the way to "hoàng", "hoà" is in it as typed.
        assert!(found("hoà", &["Hoàng hôn"], "Sunset"));
        assert!(!found("hoá", &dissolve, "Dissolve"));
    }
}
