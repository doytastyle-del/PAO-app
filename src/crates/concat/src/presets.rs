// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! Text presets: a title's look, named, that the library's Text page
//! offers as a card. Presets are data, never code: the built-in ones are
//! folders under concat's text-presets/, embedded in the binary in the
//! same form a user's take, and their names are their authors' own and
//! are not translated. A folder of TOML files beside the app's settings
//! adds more, and a preset shared between people travels as a folder with
//! its font inside.
//!
//! A preset file, `text-presets/<anything>.toml` or
//! `text-presets/<anything>/preset.toml` under the config directory:
//!
//! ```toml
//! id = "studio.big-red"        # unique for ever: project files store it
//! name = "Big Red"
//! font = "BigRed.ttf"          # optional: a file beside this one
//! offsetY = 0.3                # optional: a frame-height fraction from centre
//! language = "Latin"           # optional: the writing it is for; Latin when absent
//! order = 10                   # optional: where it sorts; absent sorts last, by name
//! sample = "Aa"                # optional: what its card draws; see TextPreset::sample
//! vietnamese = false           # optional: its face lacks Vietnamese letters
//! salesLabel = true            # optional: on the Sales labels shelf
//!
//! [style]                      # any of a title's fields; the rest default
//! fontFamily = "Big Red"
//! fontSize = 0.1
//! fontWeight = 700
//! color = "#ff0000"
//! strokeColor = "#000000"
//! strokeWidth = 0.01
//! align = "center"
//!
//! [[style.runs]]               # optional: some words in a look of their own,
//! start = 0                    # counted in characters of `content`
//! end = 3
//! color = "#ffd400"            # and any of fontWeight, italic, underline,
//!                              # strikethrough, fontScale, strokeColor
//! ```
//!
//! The font is installed when the preset is first used, not when it is
//! read: copied once into the app's own `fonts/` folder if it is not there
//! already, and registered on the project so the title painter finds it.
//! A preset used on two machines therefore renders the same on both, and
//! a project carries the font's path the way it carries any font added by
//! hand.

use std::path::{Path, PathBuf};

use concat_host::AppDirs;
use concat_project::model::{TextAlign, TextStyle};
use serde::Deserialize;

use crate::effect_names;
use crate::i18n::t;

/// One look a title can be given.
#[derive(Clone)]
pub struct TextPreset {
    /// Stable for ever; "default" is the plain title.
    pub id: String,
    pub name: String,
    /// The look, with `content` as the words the card places; the plain
    /// title's are put in the interface's language as it is placed (see
    /// [`placed_style`]).
    pub style: TextStyle,
    /// Where the title sits, as a frame-height fraction from the centre,
    /// when the preset has an opinion - a lower third does.
    pub offset_y: Option<f64>,
    /// A font file the preset brings with it, resolved to a path.
    pub font: Option<PathBuf>,
    /// The writing its face is made for, as the font libraries name it:
    /// "Latin", "Japanese", "Hebrew". What the library filters and sorts
    /// presets by; a preset file that says nothing is Latin.
    pub language: String,
    /// What its card draws in the look: the file's `sample`, else "Aa" for
    /// Latin and the first two characters of its words for any other
    /// writing, so a Japanese card shows Japanese.
    pub sample: String,
    /// Whether its face has every Vietnamese letter
    /// (`concat_text::VIETNAMESE_LETTERS`). A file says `vietnamese =
    /// false` when it has not: a Vietnamese word typed into it is set in
    /// another face, so in a Vietnamese window its card says so. Absent is
    /// true; only a Latin preset is held to it.
    pub vietnamese: bool,
    /// Whether it is a sales label - SALE, FREESHIP, a price - words a
    /// seller drops on a video, which the Text page keeps on a shelf of
    /// their own whatever their writing. A file says `salesLabel = true`;
    /// absent is false.
    pub sales_label: bool,
}

/// The desktop Text page's shelves, a preset's card on exactly one of
/// them. The phone's one shelf has every card.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shelf {
    /// The Latin looks.
    Styles,
    /// The looks for every other writing.
    Languages,
    /// The Vietnamese looks, which have a shelf of their own.
    Vietnamese,
    /// The sales labels, whatever writing they are in.
    SalesLabels,
}

impl TextPreset {
    /// The shelf its card is on: a sales label's, else its writing's.
    pub fn shelf(&self) -> Shelf {
        if self.sales_label {
            Shelf::SalesLabels
        } else if self.language.eq_ignore_ascii_case("latin") {
            Shelf::Styles
        } else if self.language.eq_ignore_ascii_case("vietnamese") {
            Shelf::Vietnamese
        } else {
            Shelf::Languages
        }
    }

    /// The writing it is made for, as the interface's language names it:
    /// each one the shipped presets are made for by its name there, and
    /// any other - a person's own preset's - as its file gives it.
    pub fn writing(&self) -> String {
        match self.language.to_ascii_lowercase().as_str() {
            "arabic" => t("mediaPane.arabic"),
            "bengali" => t("mediaPane.bengali"),
            "chinese" => t("mediaPane.chinese"),
            "cyrillic" => t("mediaPane.cyrillic"),
            "greek" => t("mediaPane.greek"),
            "hebrew" => t("mediaPane.hebrew"),
            "hindi" => t("mediaPane.hindi"),
            "japanese" => t("mediaPane.japanese"),
            "korean" => t("mediaPane.korean"),
            "persian" => t("mediaPane.persian"),
            "thai" => t("mediaPane.thai"),
            "urdu" => t("mediaPane.urdu"),
            "vietnamese" => t("mediaPane.vietnamese"),
            _ => self.language.clone(),
        }
    }

    /// Whether what was typed into a search of the presets, `query`, finds
    /// it: by its name, or by the writing it is made for as the interface
    /// names it ([`TextPreset::writing`]) or as its file does, read the way
    /// the library's searches read, past case and the marks on Vietnamese
    /// letters (see [`effect_names::found`]). Nothing typed finds every
    /// preset.
    pub fn matches_search(&self, query: &str) -> bool {
        // The name is shown as its author wrote it, and the writing as the
        // interface names it; the file's own English name for the writing
        // counts from the start of a word, as a package's does.
        effect_names::found(
            query,
            &[self.name.as_str(), self.writing().as_str()],
            self.language.as_str(),
        )
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PresetFile {
    id: String,
    name: String,
    #[serde(default)]
    font: Option<String>,
    #[serde(default)]
    offset_y: Option<f64>,
    #[serde(default)]
    language: Option<String>,
    /// Where it sorts among its neighbours; absent sorts last, by name.
    #[serde(default)]
    order: Option<i64>,
    /// What the card draws; see [`TextPreset::sample`].
    #[serde(default)]
    sample: Option<String>,
    /// See [`TextPreset::vietnamese`].
    #[serde(default)]
    vietnamese: Option<bool>,
    /// See [`TextPreset::sales_label`].
    #[serde(default)]
    sales_label: bool,
    #[serde(default)]
    style: PresetStyle,
}

/// A title's fields, every one optional, laid over the default style.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct PresetStyle {
    content: Option<String>,
    font_family: Option<String>,
    font_size: Option<f64>,
    font_weight: Option<f64>,
    italic: Option<bool>,
    text_case: Option<concat_project::model::TextCase>,
    underline: Option<bool>,
    strikethrough: Option<bool>,
    color: Option<String>,
    align: Option<String>,
    opacity: Option<f64>,
    stroke_width: Option<f64>,
    stroke_color: Option<String>,
    shadow: Option<bool>,
    background: Option<String>,
    background_radius: Option<f64>,
    background_padding_x: Option<f64>,
    background_padding_y: Option<f64>,
    line_height: Option<f64>,
    tracking: Option<f64>,
    max_width: Option<f64>,
    max_height: Option<f64>,
    /// Some of the words in a look of their own; see `TextStyle::runs`.
    runs: Option<Vec<concat_project::model::TextRun>>,
}

impl PresetStyle {
    fn over(self, name: &str) -> TextStyle {
        let base = TextStyle::default();
        let mut style = TextStyle {
            content: self.content.unwrap_or_else(|| name.to_owned()),
            font_family: self
                .font_family
                .unwrap_or_else(|| "Hanken Grotesk".to_owned()),
            font_size: self.font_size.unwrap_or(base.font_size).clamp(0.005, 1.0),
            font_weight: self
                .font_weight
                .unwrap_or(base.font_weight)
                .clamp(100.0, 900.0),
            italic: self.italic.unwrap_or(false),
            text_case: self.text_case.unwrap_or_default(),
            underline: self.underline.unwrap_or(false),
            strikethrough: self.strikethrough.unwrap_or(false),
            color: self.color.unwrap_or(base.color),
            align: match self.align.as_deref() {
                Some("left") => TextAlign::Left,
                Some("right") => TextAlign::Right,
                _ => TextAlign::Center,
            },
            opacity: self.opacity.unwrap_or(1.0).clamp(0.0, 1.0),
            stroke_width: self.stroke_width.unwrap_or(0.0).max(0.0),
            stroke_color: self.stroke_color.unwrap_or(base.stroke_color),
            shadow: self.shadow.unwrap_or(true),
            background: self.background.unwrap_or_default(),
            background_radius: self
                .background_radius
                .unwrap_or(base.background_radius)
                .max(0.0),
            background_padding_x: self
                .background_padding_x
                .unwrap_or(base.background_padding_x)
                .max(0.0),
            background_padding_y: self
                .background_padding_y
                .unwrap_or(base.background_padding_y)
                .max(0.0),
            line_height: self.line_height.unwrap_or(base.line_height).max(0.5),
            tracking: self.tracking.unwrap_or(0.0),
            max_width: self.max_width.unwrap_or(0.0).max(0.0),
            max_height: self.max_height.unwrap_or(0.0).max(0.0),
            runs: self.runs.unwrap_or_default(),
        };
        // A hand-written run past the words, or on top of another, comes
        // out in the shape the editor keeps them in.
        style.tidy_runs();
        style
    }
}

/// Where the user's presets live.
pub fn dir(dirs: &AppDirs) -> PathBuf {
    dirs.config.join("text-presets")
}

/// The presets that ship with the app: the files under text-presets/,
/// embedded at build time (see build.rs), read exactly as a user's are.
/// In the order their files ask for, then by name.
pub fn builtin() -> Vec<TextPreset> {
    mod embedded {
        include!(concat!(env!("OUT_DIR"), "/text_presets.rs"));
    }
    let mut presets: Vec<(i64, TextPreset)> = embedded::BUILTIN
        .iter()
        .filter_map(|text| parse(text, None))
        .collect();
    presets.sort_by(|(a_order, a), (b_order, b)| {
        a_order.cmp(b_order).then_with(|| a.name.cmp(&b.name))
    });
    presets.into_iter().map(|(_, preset)| preset).collect()
}

/// The presets in the user's folder. A file that does not parse is
/// skipped: one broken preset should not empty the page.
pub fn user(dirs: &AppDirs) -> Vec<TextPreset> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir(dirs)) else {
        return found;
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter_map(|path| {
            if path.is_dir() {
                let inner = path.join("preset.toml");
                inner.is_file().then_some(inner)
            } else {
                (path.extension().and_then(|e| e.to_str()) == Some("toml")).then_some(path)
            }
        })
        .collect();
    paths.sort();
    for path in paths {
        if let Some(preset) = read(&path) {
            found.push(preset);
        }
    }
    found
}

fn read(path: &Path) -> Option<TextPreset> {
    let text = std::fs::read_to_string(path).ok()?;
    parse(&text, path.parent()).map(|(_, preset)| preset)
}

/// One preset file's text, and where it sorts. `folder` is where a font
/// it names is looked for; a built-in preset has none and brings no font.
fn parse(text: &str, folder: Option<&Path>) -> Option<(i64, TextPreset)> {
    let file: PresetFile = toml::from_str(text).ok()?;
    let id = file.id.trim().to_owned();
    if id.is_empty() {
        return None;
    }
    let font = file
        .font
        .filter(|name| !name.trim().is_empty())
        .and_then(|name| folder.map(|folder| folder.join(name.trim())));
    let order = file.order.unwrap_or(i64::MAX);
    let language = file
        .language
        .map(|language| language.trim().to_owned())
        .filter(|language| !language.is_empty())
        .unwrap_or_else(|| "Latin".to_owned());
    let style = file.style.over(&file.name);
    let sample = file
        .sample
        .map(|sample| sample.trim().to_owned())
        .filter(|sample| !sample.is_empty())
        .unwrap_or_else(|| {
            if language.eq_ignore_ascii_case("latin") {
                "Aa".to_owned()
            } else {
                style
                    .content
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .take(2)
                    .collect()
            }
        });
    Some((
        order,
        TextPreset {
            name: if file.name.trim().is_empty() {
                id.clone()
            } else {
                file.name.trim().to_owned()
            },
            id,
            style,
            offset_y: file.offset_y,
            font,
            language,
            sample,
            vietnamese: file.vietnamese.unwrap_or(true),
            sales_label: file.sales_label,
        },
    ))
}

/// Every preset the page offers: the built-in ones, then the user's. A
/// user preset with a built-in id replaces it, which is how a look can be
/// overridden without a second card for it.
pub fn all(dirs: &AppDirs) -> Vec<TextPreset> {
    let mut presets = builtin();
    for preset in user(dirs) {
        match presets.iter().position(|held| held.id == preset.id) {
            Some(index) => presets[index] = preset,
            None => presets.push(preset),
        }
    }
    presets
}

/// Where the app keeps fonts: the ones presets brought, and the ones the
/// user imported from the Text inspector. A font here outlives the project
/// it was imported into - it is offered to every title, and registered on
/// a project the moment a title in it is set in the face.
pub fn fonts_dir(dirs: &AppDirs) -> PathBuf {
    dirs.config.join("fonts")
}

/// Copies a font file into [`fonts_dir`], unless one of that name is there
/// already, and says where it landed. None when it cannot be copied.
pub fn install_font_file(dirs: &AppDirs, source: &Path) -> Option<PathBuf> {
    let name = source.file_name()?;
    let fonts = fonts_dir(dirs);
    let installed = fonts.join(name);
    if !installed.is_file() {
        std::fs::create_dir_all(&fonts).ok()?;
        std::fs::copy(source, &installed).ok()?;
    }
    Some(installed)
}

/// Every family in [`fonts_dir`], with the file that carries it: what the
/// font picker offers beyond the bundled face and the system's, in the
/// order the files are found. A file that is not a font is passed over.
pub fn installed_fonts(dirs: &AppDirs) -> Vec<(String, String)> {
    let Ok(entries) = std::fs::read_dir(fonts_dir(dirs)) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .collect();
    paths.sort();
    let mut out = Vec::new();
    for path in paths {
        let file = path.to_string_lossy().into_owned();
        for family in concat_text::families_in(&path) {
            out.push((family, file.clone()));
        }
    }
    out
}

/// The look a title placed from `preset` starts in. The plain title's
/// words are only somewhere to start typing, so they are in the
/// interface's language; every other preset's words are its own.
pub fn placed_style(preset: &TextPreset) -> TextStyle {
    let mut style = preset.style.clone();
    if preset.id == "default" {
        style.content = crate::i18n::t("studio.newTitle");
    }
    style
}

/// Puts the preset's font where the app keeps fonts, if it is not there
/// already, and says how to register it: the family the style names and
/// the installed file. None for a preset that brings no font, or whose
/// file cannot be read.
pub fn install_font(dirs: &AppDirs, preset: &TextPreset) -> Option<(String, String)> {
    let source = preset.font.as_ref().filter(|path| path.is_file())?;
    let installed = install_font_file(dirs, source)?;
    let family = preset.style.font_family.trim().trim_matches('"').to_owned();
    if family.is_empty() {
        return None;
    }
    Some((family, installed.to_string_lossy().into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_ids_are_unique_and_the_plain_title_is_first() {
        let presets = builtin();
        assert_eq!(presets[0].id, "default");
        for (index, preset) in presets.iter().enumerate() {
            assert!(
                !presets[..index].iter().any(|held| held.id == preset.id),
                "{} twice",
                preset.id
            );
        }
    }

    /// A plain title placed in a Vietnamese window starts with Vietnamese
    /// words, and in an English one with English; a styled preset's words
    /// are its own in either.
    #[test]
    fn the_plain_title_starts_in_the_interface_s_language() {
        let _language = crate::i18n::language_lock();
        let root = std::env::temp_dir().join(format!("concat-presets-{}", std::process::id()));
        let dirs = AppDirs::under(&root);
        let presets = builtin();
        let impact = presets
            .iter()
            .find(|preset| preset.id == "concat.impact")
            .expect("ships");
        let words = || [&presets[0], impact].map(|preset| placed_style(preset).content);
        crate::i18n::select("vi", &dirs);
        let vietnamese = words();
        crate::i18n::select(crate::i18n::ENGLISH, &dirs);
        assert_eq!(vietnamese, ["Tiêu đề mới", "IMPACT"]);
        assert_eq!(words(), ["New title", "IMPACT"]);
    }

    /// A file under text-presets/ that does not parse would be skipped
    /// without a word, and its card would simply be missing.
    #[test]
    fn every_shipped_preset_file_parses() {
        mod embedded {
            include!(concat!(env!("OUT_DIR"), "/text_presets.rs"));
        }
        for text in embedded::BUILTIN {
            assert!(parse(text, None).is_some(), "does not parse:\n{text}");
        }
        assert_eq!(builtin().len(), embedded::BUILTIN.len());
    }

    /// Every built-in preset's words are drawn in the face it names, from
    /// the faces the app carries alone: a language preset whose letters
    /// came from a fallback, or were boxes on a machine without the
    /// script, would not be the look its card shows (#675).
    #[test]
    fn every_built_in_preset_is_drawn_in_its_own_face() {
        let fonts = concat_text::Fonts::bundled();
        // The check sees a gap where there is one: Abril Fatface is Latin.
        assert_eq!(fonts.missing("Abril Fatface", 400, "Ж"), vec!['Ж']);
        let mut wrong = Vec::new();
        for preset in builtin() {
            let style = &preset.style;
            let missing = fonts.missing(
                &style.font_family,
                style.font_weight.round() as u16,
                &style.content,
            );
            if !missing.is_empty() {
                wrong.push(format!(
                    "{} ({} {}): {missing:?}",
                    preset.id, style.font_family, style.font_weight
                ));
            }
        }
        assert!(
            wrong.is_empty(),
            "letters their face lacks:\n{}",
            wrong.join("\n")
        );
    }

    /// Every built-in Vietnamese preset is drawn in a face that has every
    /// Vietnamese letter, at the title's weight and at each run's, so
    /// whatever is typed into it stays in its face.
    #[test]
    fn vietnamese_presets_draw_every_vietnamese_letter() {
        let fonts = concat_text::Fonts::bundled();
        let vietnamese: Vec<TextPreset> = builtin()
            .into_iter()
            .filter(|preset| preset.language == "Vietnamese")
            .collect();
        assert!(
            vietnamese.len() >= 6,
            "{} Vietnamese presets",
            vietnamese.len()
        );
        let mut wrong = Vec::new();
        for preset in &vietnamese {
            let style = &preset.style;
            let weights = std::iter::once(style.font_weight)
                .chain(style.runs.iter().filter_map(|run| run.style.font_weight));
            for weight in weights {
                let missing = fonts.missing(
                    &style.font_family,
                    weight.round() as u16,
                    concat_text::VIETNAMESE_LETTERS,
                );
                if !missing.is_empty() {
                    wrong.push(format!(
                        "{} ({} {weight}): {missing:?}",
                        preset.id, style.font_family
                    ));
                }
            }
            assert!(preset.vietnamese, "{} says it lacks Vietnamese", preset.id);
        }
        assert!(
            wrong.is_empty(),
            "Vietnamese letters their face lacks:\n{}",
            wrong.join("\n")
        );
    }

    /// The sales labels have a shelf of their own, in the order a seller
    /// reaches for them: every `pao.label-` preset is on it and no other
    /// is, and the Vietnamese shelf keeps its own looks. Each label is
    /// Vietnamese, which holds its face to every Vietnamese letter in the
    /// test above.
    #[test]
    fn the_sales_labels_have_a_shelf_of_their_own() {
        let presets = builtin();
        let labels: Vec<&TextPreset> = presets
            .iter()
            .filter(|preset| preset.shelf() == Shelf::SalesLabels)
            .collect();
        let shelved: Vec<String> = labels.iter().map(|label| label.id.clone()).collect();
        let expected = [
            "sale",
            "percent-off",
            "discount",
            "shock-price",
            "price",
            "price-cut",
            "freeship",
            "gift",
            "hot",
            "new",
            "today-only",
            "genuine",
            "buy-now",
            "order-now",
            "live",
        ]
        .map(|name| format!("pao.label-{name}"));
        assert_eq!(shelved, expected);
        for preset in &presets {
            assert_eq!(
                preset.id.starts_with("pao.label-"),
                preset.shelf() == Shelf::SalesLabels,
                "{} is on {:?}",
                preset.id,
                preset.shelf()
            );
        }
        for label in &labels {
            assert_eq!(label.language, "Vietnamese", "{}", label.id);
        }
        assert!(
            presets
                .iter()
                .any(|preset| preset.shelf() == Shelf::Vietnamese),
            "the Vietnamese shelf is empty"
        );
    }

    /// A sales label is set in capitals, so whatever a seller types into
    /// one comes out as a label too, and its card, which draws the sample
    /// as written, shows capitals as well.
    #[test]
    fn the_sales_labels_are_set_in_capitals() {
        let mut wrong = Vec::new();
        for label in builtin()
            .iter()
            .filter(|preset| preset.shelf() == Shelf::SalesLabels)
        {
            let case = label.style.text_case;
            if case != concat_project::model::TextCase::Upper
                || label.sample != label.sample.to_uppercase()
            {
                wrong.push(format!("{}: {case:?}, sample {:?}", label.id, label.sample));
            }
        }
        assert!(
            wrong.is_empty(),
            "labels not in capitals:\n{}",
            wrong.join("\n")
        );
    }

    /// A preset file asks for the Sales labels shelf with `salesLabel =
    /// true`, whatever its writing; without it, a preset is on its
    /// writing's shelf.
    #[test]
    fn a_preset_file_can_ask_for_the_sales_labels_shelf() {
        let shelf = |text: &str| parse(text, None).expect("parses").1.shelf();
        assert_eq!(
            shelf("id = \"t.sale\"\nname = \"Sale\"\nsalesLabel = true"),
            Shelf::SalesLabels
        );
        assert_eq!(
            shelf("id = \"t.gift\"\nname = \"Quà\"\nlanguage = \"Vietnamese\"\nsalesLabel = true"),
            Shelf::SalesLabels
        );
        assert_eq!(
            shelf("id = \"t.hello\"\nname = \"Chào\"\nlanguage = \"Vietnamese\""),
            Shelf::Vietnamese
        );
        assert_eq!(
            shelf("id = \"t.kana\"\nname = \"Kana\"\nlanguage = \"Japanese\""),
            Shelf::Languages
        );
        assert_eq!(shelf("id = \"t.plain\"\nname = \"Plain\""), Shelf::Styles);
    }

    /// A Latin preset says `vietnamese = false` exactly when its face lacks
    /// a Vietnamese letter, so a Vietnamese window marks those cards and
    /// no others. These are the eighteen whose faces were drawn without
    /// ơ and ư.
    #[test]
    fn the_latin_presets_whose_face_lacks_vietnamese_say_so() {
        let fonts = concat_text::Fonts::bundled();
        let mut lacking = Vec::new();
        let mut wrong = Vec::new();
        for preset in builtin().iter().filter(|preset| preset.language == "Latin") {
            let style = &preset.style;
            let lacks = !fonts
                .missing(
                    &style.font_family,
                    style.font_weight.round() as u16,
                    concat_text::VIETNAMESE_LETTERS,
                )
                .is_empty();
            if lacks {
                lacking.push(preset.id.clone());
            }
            if lacks == preset.vietnamese {
                wrong.push(format!(
                    "{} ({}): vietnamese = {}, and its face {}",
                    preset.id,
                    style.font_family,
                    preset.vietnamese,
                    if lacks {
                        "lacks letters"
                    } else {
                        "has every letter"
                    }
                ));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        lacking.sort();
        let expected = [
            "atomic",
            "blackletter",
            "block",
            "candy",
            "cartoon",
            "editorial",
            "fashion",
            "friendly",
            "handwritten",
            "marker",
            "mystery",
            "notes",
            "pixel",
            "poster",
            "scribble",
            "stencil",
            "western",
            "zoo",
        ]
        .map(|name| format!("concat.{name}"));
        assert_eq!(lacking, expected);
    }

    /// Every writing a shipped preset is made for has its own name in a
    /// Vietnamese window, where the caption style list shows it beside
    /// the preset, and reads in an English one as the files write it. A
    /// writing nothing ships - a person's own preset's - reads as its file
    /// gives it in either.
    #[test]
    fn every_shipped_writing_is_named_in_the_interface_s_language() {
        let _language = crate::i18n::language_lock();
        let root =
            std::env::temp_dir().join(format!("concat-preset-writing-{}", std::process::id()));
        let dirs = AppDirs::under(&root);
        let shipped: Vec<TextPreset> = builtin()
            .into_iter()
            .filter(|preset| preset.language != "Latin")
            .collect();
        let (_, own) =
            parse("id = \"own\"\nname = \"Own\"\nlanguage = \"Tengwar\"", None).expect("parses");
        crate::i18n::select("vi", &dirs);
        let vietnamese: Vec<String> = shipped.iter().map(TextPreset::writing).collect();
        let own_in_vietnamese = own.writing();
        crate::i18n::select(crate::i18n::ENGLISH, &dirs);
        for (preset, writing) in shipped.iter().zip(&vietnamese) {
            assert_ne!(
                writing, &preset.language,
                "{}: {} has no Vietnamese name",
                preset.id, preset.language
            );
            assert_eq!(
                preset.writing(),
                preset.language,
                "{} in English",
                preset.id
            );
        }
        let japanese = shipped
            .iter()
            .position(|preset| preset.id == "concat.japanese");
        assert_eq!(
            japanese.map(|at| vietnamese[at].as_str()),
            Some("Tiếng Nhật")
        );
        assert_eq!(own_in_vietnamese, "Tengwar");
        assert_eq!(own.writing(), "Tengwar");
    }

    /// The caption style search finds a preset by its name, or by its
    /// writing as a Vietnamese window names it or as its file does, typed
    /// with its marks, without them, or with a tone sent after its letter
    /// as some keyboards send it. An English window's search knows the
    /// writing by its English name alone.
    #[test]
    fn a_preset_is_found_by_its_name_or_writing_typed_with_or_without_marks() {
        let _language = crate::i18n::language_lock();
        let root =
            std::env::temp_dir().join(format!("concat-preset-search-{}", std::process::id()));
        let dirs = AppDirs::under(&root);
        let shipped = builtin();
        let preset = |id: &str| {
            shipped
                .iter()
                .find(|preset| preset.id == id)
                .expect("ships")
        };
        let (japanese, price) = (preset("concat.japanese"), preset("concat.vi-price"));
        // What is typed, and whether it finds the Japanese preset and the
        // Giá sốc label, which is made for Vietnamese.
        let searches = [
            ("Tiếng Nhật", [true, false]),
            ("tieng nhat", [true, false]),
            ("NHAT", [true, false]),
            ("japanese", [true, false]),
            ("Giá sốc", [false, true]),
            ("gia soc", [false, true]),
            // "Nhật" and "việt" as some keyboards send them: the letter
            // with its hat, then its tone as a character of its own.
            ("Nhâ\u{323}t", [true, false]),
            ("viê\u{323}t", [false, true]),
            ("tieng", [true, true]),
            ("  ", [true, true]),
            ("korean", [false, false]),
        ];
        let finds = |typed: &str| [japanese.matches_search(typed), price.matches_search(typed)];
        crate::i18n::select("vi", &dirs);
        let in_vietnamese: Vec<[bool; 2]> =
            searches.iter().map(|&(typed, _)| finds(typed)).collect();
        crate::i18n::select(crate::i18n::ENGLISH, &dirs);
        for ((typed, expected), found) in searches.iter().zip(&in_vietnamese) {
            assert_eq!(found, expected, "{typed:?} in Vietnamese");
        }
        assert_eq!(finds("japanese"), [true, false]);
        assert_eq!(finds("tieng"), [false, false]);
    }

    #[test]
    fn a_partial_style_lays_over_the_default() {
        let file: PresetFile = toml::from_str(
            r##"
            id = "t.red"
            name = "Red"
            offsetY = 0.3
            [style]
            color = "#ff0000"
            align = "left"
            "##,
        )
        .expect("parses");
        let style = file.style.over(&file.name);
        assert_eq!(style.color, "#ff0000");
        assert_eq!(style.align, TextAlign::Left);
        assert_eq!(style.content, "Red");
        assert_eq!(style.font_weight, TextStyle::default().font_weight);
        assert_eq!(file.offset_y, Some(0.3));
        assert!(style.runs.is_empty());
    }

    /// A preset can give some of its words a look of their own, written
    /// as a table per run; one that runs past the words is held to them.
    #[test]
    fn a_preset_carries_its_styled_words() {
        let file: PresetFile = toml::from_str(
            r##"
            id = "t.breaking"
            name = "Breaking"
            [style]
            content = "BREAKING news"
            [[style.runs]]
            start = 0
            end = 8
            color = "#ff0000"
            fontWeight = 900
            [[style.runs]]
            start = 9
            end = 99
            italic = true
            "##,
        )
        .expect("parses");
        let style = file.style.over(&file.name);
        assert_eq!(style.runs.len(), 2);
        assert_eq!(style.runs[0].style.color.as_deref(), Some("#ff0000"));
        assert_eq!(style.runs[0].style.font_weight, Some(900.0));
        assert_eq!((style.runs[1].start, style.runs[1].end), (9, 13));
    }
}
