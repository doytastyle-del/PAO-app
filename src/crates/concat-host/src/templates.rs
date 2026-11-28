// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah

//! Template bundles: the ones the user saved, and the ones the app ships.
//!
//! A template the user saved is a folder in the app config directory's
//! `templates/`:
//!
//! - `template.json` - an ordinary project document whose placeholder media
//!   (engine `placeholder: true`) have blank paths, and whose bundled media
//!   and fonts - the music, overlays and faces that are part of the design -
//!   have paths relative to the bundle (`assets/...`).
//! - `assets/` - those bundled files, copied in at save time.
//! - `poster.jpg` - a frame of the edit, for the gallery card.
//!
//! Saving packs the open project into a bundle; instantiating unpacks one
//! into a fresh project folder and fills every slot with the user's media
//! *through the engine* (`Command::FillSlot` in a batch), so what a fill
//! means is defined in exactly one place - `concat-project` - and the editor
//! never opens on a slot with a dead path.
//!
//! The templates the app ships are the same two files, compiled in from this
//! crate's `templates/<id>/` folders (see build.rs): listed before the
//! user's and marked built-in, instantiated the same way, never deleted. A
//! built-in has no folder, so its `path` is its id, `pao.template-...`, and
//! it has no assets either: its titles are set in the faces the app
//! bundles, and it carries no music.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use concat_project::{Command, DocumentSettings, Editor};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{media, projects};

const MANIFEST: &str = "template.json";
const ASSETS: &str = "assets";
const POSTER: &str = "poster.jpg";

/// The templates compiled into the binary; see build.rs.
mod shipped {
    include!(concat!(env!("OUT_DIR"), "/builtin_templates.rs"));
}

/// How the built-in templates are made; test-only, since what ships is
/// what it wrote.
#[cfg(test)]
mod design;

/// One template, as the gallery sees it.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TemplateInfo {
    /// What names the template to `template.instantiate`: the bundle
    /// folder, or for a built-in template its id (`pao.template-...`).
    pub path: String,
    /// The template's name.
    pub name: String,
    /// It ships with the app rather than being one the user saved: listed
    /// for everyone, made into projects like any other, never deleted.
    pub built_in: bool,
    /// The edit's length in seconds.
    pub seconds: f64,
    /// Output width in pixels.
    pub width: u32,
    /// Output height in pixels.
    pub height: u32,
    /// Frame rate numerator.
    pub rate_num: i64,
    /// Frame rate denominator.
    pub rate_den: i64,
    /// The slots to fill, in the order they first appear on the timeline.
    pub slots: Vec<SlotInfo>,
    /// Whether the bundle carries a poster.
    pub has_poster: bool,
}

/// One placeholder the user's media will replace.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SlotInfo {
    /// The placeholder media's id in the template document.
    pub media_id: String,
    /// The placeholder's name, as the creator labelled it.
    pub name: String,
    /// What kind of media the slot wants.
    pub kind: concat_project::model::MediaKind,
    /// Timeline seconds this slot covers, summed over its clips.
    pub seconds: f64,
}

/// The user's media for one slot, straight from a probe.
#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SlotFill {
    /// Which slot.
    pub media_id: String,
    /// What fills it.
    pub item: concat_project::commands::NewMedia,
}

/// Where the library lives under the config directory.
pub fn templates_dir(config: &Path) -> PathBuf {
    config.join("templates")
}

/// One template the app ships.
#[derive(Clone, Copy)]
struct BuiltIn {
    /// Its folder's name in this crate's `templates/`.
    id: &'static str,
    /// Its `template.json`.
    document: &'static str,
    /// Its `poster.jpg`, when it has one.
    poster: Option<&'static [u8]>,
}

/// Every template the app ships, in id order.
fn built_ins() -> impl Iterator<Item = BuiltIn> {
    shipped::BUILTIN
        .iter()
        .map(|&(id, document, poster)| BuiltIn {
            id,
            document,
            poster,
        })
}

/// The built-in template with this id, if there is one.
fn built_in(id: &str) -> Option<BuiltIn> {
    built_ins().find(|template| template.id == id)
}

/// Where a template's document, assets and poster are.
enum Source {
    /// A bundle folder in the library.
    Folder(PathBuf),
    /// One of the app's own.
    BuiltIn(BuiltIn),
}

impl Source {
    /// The template `template` names, as [`TemplateInfo::path`] does: a
    /// built-in's id, or else a bundle folder.
    fn of(template: &str) -> Source {
        match built_in(template) {
            Some(template) => Source::BuiltIn(template),
            None => Source::Folder(PathBuf::from(template)),
        }
    }

    /// The template's document, parsed.
    fn document(&self) -> Result<Value, String> {
        match self {
            Source::Folder(root) => {
                let manifest = root.join(MANIFEST);
                let bytes = std::fs::read(&manifest)
                    .map_err(|error| format!("could not read {}: {error}", manifest.display()))?;
                serde_json::from_slice(&bytes)
                    .map_err(|error| format!("{} is not a template: {error}", manifest.display()))
            }
            Source::BuiltIn(template) => serde_json::from_str(template.document).map_err(|error| {
                format!(
                    "the built-in template {} is not a template: {error}",
                    template.id
                )
            }),
        }
    }

    /// The gallery's view of the template whose document is `document`.
    fn info(&self, document: &Value) -> Result<TemplateInfo, String> {
        match self {
            Source::Folder(root) => info_of(
                root.to_string_lossy().into_owned(),
                document,
                root.join(POSTER).exists(),
                false,
            ),
            Source::BuiltIn(template) => info_of(
                template.id.to_owned(),
                document,
                template.poster.is_some(),
                true,
            ),
        }
    }

    /// The bundle's `assets/` folder; a built-in has none.
    fn assets(&self) -> Option<PathBuf> {
        match self {
            Source::Folder(root) => Some(root.join(ASSETS)),
            Source::BuiltIn(_) => None,
        }
    }

    /// The poster's bytes, or None for a template without one.
    fn poster(&self) -> Option<Vec<u8>> {
        match self {
            Source::Folder(root) => std::fs::read(root.join(POSTER)).ok(),
            Source::BuiltIn(template) => template.poster.map(<[u8]>::to_vec),
        }
    }
}

/// Packs the given document into a new template bundle.
///
/// `project_path` is where the document's media paths currently resolve; it
/// also donates the poster frame. Refuses a name that already exists rather
/// than overwriting someone's work.
pub fn save(
    config: &Path,
    document: &Value,
    settings: &DocumentSettings,
    project_path: &str,
    name: &str,
) -> Result<TemplateInfo, String> {
    let root = templates_dir(config).join(projects::folder_name(name));
    if root.join(MANIFEST).exists() {
        return Err(format!("a template named {name:?} already exists"));
    }
    let assets = root.join(ASSETS);
    std::fs::create_dir_all(&assets)
        .map_err(|error| format!("could not create {}: {error}", assets.display()))?;

    // Typed through the engine's reader and writer, not hand-edited JSON:
    // the manifest is written by the same code path every save uses, and a
    // schema change breaks this at compile time.
    let Some(mut project) = concat_project::from_document(document) else {
        return Err("the open project is not a document this build can read".to_owned());
    };

    // Placeholder media loses its path - it was the creator's own footage,
    // standing in. Everything else is part of the design and ships in the
    // bundle, referenced relative to it.
    for item in &mut project.media {
        if item.placeholder {
            item.path = String::new();
            continue;
        }
        item.path = bundle_file(&assets, &item.id.clone(), &item.path.clone())?;
    }
    for (index, font) in project.fonts.iter_mut().enumerate() {
        font.path = bundle_file(&assets, &format!("font{index}"), &font.path.clone())?;
    }

    let mut settings = settings.clone();
    settings.name = name.to_owned();
    let document = concat_project::to_document(&settings, &project);

    let encoded = serde_json::to_vec_pretty(&document)
        .map_err(|error| format!("could not encode the template: {error}"))?;
    std::fs::write(root.join(MANIFEST), encoded)
        .map_err(|error| format!("could not write the template: {error}"))?;

    // Best effort: a template without a poster is still a template.
    if let Ok(bytes) = media::poster_frame(project_path) {
        let _ = std::fs::write(root.join(POSTER), bytes);
    }

    read_info(&root)
}

/// Copies one source file into `assets/` and returns its bundle-relative
/// path. The bundle must be self-contained, so a missing source is an error,
/// not a warning - a template that cannot find its own music is not one.
fn bundle_file(assets: &Path, id: &str, source: &str) -> Result<String, String> {
    if source.is_empty() {
        return Err(
            "a media item has no file behind it; fill or remove it before saving a template"
                .to_owned(),
        );
    }
    let base = Path::new(source)
        .file_name()
        .and_then(|name| name.to_str())
        .map(projects::folder_name)
        .unwrap_or_else(|| "file".to_owned());
    let name = format!("{}-{base}", projects::folder_name(id));
    let destination = assets.join(&name);
    std::fs::copy(source, &destination)
        .map_err(|error| format!("could not bundle {source}: {error}"))?;
    Ok(format!("{ASSETS}/{name}"))
}

/// Every template in the library: the built-in ones, then the user's, each
/// in name order.
///
/// A folder that does not parse is skipped rather than sinking the whole
/// gallery - the same grace the recents list extends to vanished projects.
pub fn list(config: &Path) -> Vec<TemplateInfo> {
    let mut templates = built_in_infos().to_vec();
    let Ok(entries) = std::fs::read_dir(templates_dir(config)) else {
        return templates;
    };
    let mut saved: Vec<TemplateInfo> = entries
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| read_info(&entry.path()).ok())
        .collect();
    saved.sort_by(|left, right| left.name.cmp(&right.name));
    templates.extend(saved);
    templates
}

/// The built-in templates in gallery form, in name order: read once, since
/// they cannot change while the app runs.
fn built_in_infos() -> &'static [TemplateInfo] {
    static INFOS: OnceLock<Vec<TemplateInfo>> = OnceLock::new();
    INFOS.get_or_init(|| {
        let mut infos: Vec<TemplateInfo> = built_ins()
            .filter_map(|template| {
                let source = Source::BuiltIn(template);
                source
                    .document()
                    .and_then(|document| source.info(&document))
                    .inspect_err(|error| {
                        log::warn!("templates: {error}; the gallery goes on without it");
                    })
                    .ok()
            })
            .collect();
        infos.sort_by(|left, right| left.name.cmp(&right.name));
        infos
    })
}

/// Reads one bundle's manifest into gallery form.
fn read_info(root: &Path) -> Result<TemplateInfo, String> {
    let source = Source::Folder(root.to_path_buf());
    source.info(&source.document()?)
}

/// A template's document in gallery form, `path` being what names it.
fn info_of(
    path: String,
    document: &Value,
    has_poster: bool,
    built_in: bool,
) -> Result<TemplateInfo, String> {
    let video = document
        .get("video")
        .ok_or("the template names no output format")?;
    let dimension = |field: &str| {
        video
            .get(field)
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok())
            .filter(|value| *value > 0)
            .ok_or_else(|| format!("the template has no usable {field}"))
    };
    let rate = |field: &str| {
        video
            .get(field)
            .and_then(Value::as_i64)
            .filter(|value| *value > 0)
            .ok_or_else(|| format!("the template has no usable {field}"))
    };

    // Typed through the engine's own reader: a schema change breaks this at
    // compile time, not as a gallery that silently shows no slots.
    let project = concat_project::from_document(document);
    Ok(TemplateInfo {
        path,
        name: document
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("Template")
            .to_owned(),
        built_in,
        seconds: project
            .as_ref()
            .map_or(0.0, |project| project.active().duration()),
        width: dimension("width")?,
        height: dimension("height")?,
        rate_num: rate("rateNum")?,
        rate_den: rate("rateDen")?,
        slots: project.as_ref().map(slots_of).unwrap_or_default(),
        has_poster,
    })
}

/// The placeholder media of a project, ordered by when each first appears
/// on the active timeline - the order a user fills them in.
fn slots_of(project: &concat_project::Project) -> Vec<SlotInfo> {
    let clips = project.active().clips.as_slice();

    let mut slots: Vec<(f64, SlotInfo)> = Vec::new();
    for item in &project.media {
        if !item.placeholder {
            continue;
        }

        let mut first = f64::MAX;
        let mut seconds = 0.0;
        for clip in clips.iter().filter(|clip| clip.media_id == item.id) {
            first = first.min(clip.start);
            seconds += clip.duration;
        }

        slots.push((
            first,
            SlotInfo {
                media_id: item.id.clone(),
                name: item.name.clone(),
                kind: item.kind,
                seconds,
            },
        ));
    }
    slots.sort_by(|(left, _), (right, _)| left.total_cmp(right));
    slots.into_iter().map(|(_, slot)| slot).collect()
}

/// Unpacks a template into a fresh project with every slot filled.
///
/// `template` is what [`TemplateInfo::path`] says: a bundle folder, or a
/// built-in template's id. The fills go through the engine as one `Batch`
/// of `FillSlot` commands, so the semantics live in `concat-project` and a
/// half-fillable set of media leaves no half-made project behind.
pub fn instantiate(
    template: &str,
    location: &str,
    name: &str,
    fills: Vec<SlotFill>,
) -> Result<projects::ProjectInfo, String> {
    let source = Source::of(template);
    let mut document = source.document()?;
    let info = source.info(&document)?;

    let unfilled: Vec<&SlotInfo> = info
        .slots
        .iter()
        .filter(|slot| !fills.iter().any(|fill| fill.media_id == slot.media_id))
        .collect();
    if !unfilled.is_empty() {
        return Err(format!("{} slot(s) still need a clip", unfilled.len()));
    }

    let project = projects::create(
        location,
        name,
        info.width,
        info.height,
        info.rate_num,
        info.rate_den,
        [0, 0, 0, 255],
    )?;
    let root = PathBuf::from(&project.path);

    // The bundle's assets move into the project so it stands alone; the
    // document's relative paths become project-local absolute ones.
    if let Some(assets) = source.assets() {
        copy_assets(&assets, &root.join(ASSETS))?;
    }
    document["name"] = Value::String(project.name.clone());
    for section in ["media", "fonts"] {
        if let Some(items) = document.get_mut(section).and_then(Value::as_array_mut) {
            for item in items {
                let Some(path) = item.get("path").and_then(Value::as_str) else {
                    continue;
                };
                if let Some(relative) = path.strip_prefix(&format!("{ASSETS}/")) {
                    let absolute = root.join(ASSETS).join(relative);
                    item["path"] = Value::String(absolute.to_string_lossy().into_owned());
                }
            }
        }
    }

    let mut editor = Editor::from_document(&document)
        .ok_or("this template holds a document this build cannot read")?;
    // A template saved before an effect was retired opens the way a
    // project does: its links read as links to the stand-ins.
    let catalogue = concat_effects::Catalogue::builtin();
    editor.upgrade_links(|link| catalogue.upgrade(link));
    if !fills.is_empty() {
        editor
            .apply(Command::Batch {
                commands: fills
                    .into_iter()
                    .map(|fill| Command::FillSlot {
                        media_id: fill.media_id,
                        item: fill.item,
                    })
                    .collect(),
            })
            .map_err(|error| format!("could not fill the template: {error}"))?;
    }

    let settings = DocumentSettings {
        name: project.name.clone(),
        width: info.width,
        height: info.height,
        rate_num: info.rate_num,
        rate_den: info.rate_den,
        canvas: editor.project().active().video.canvas,
    };
    projects::save(&project.path, &editor.to_document(&settings))?;

    // After the save, so the cached poster reads as fresh.
    if let Some(poster) = source.poster() {
        let cache = root.join("cache");
        let _ = std::fs::create_dir_all(&cache);
        let _ = std::fs::write(cache.join("preview.jpg"), poster);
    }

    Ok(project)
}

fn copy_assets(from: &Path, to: &Path) -> Result<(), String> {
    let Ok(entries) = std::fs::read_dir(from) else {
        return Ok(()); // a template with no bundled assets
    };
    std::fs::create_dir_all(to)
        .map_err(|error| format!("could not create {}: {error}", to.display()))?;
    for entry in entries.filter_map(|entry| entry.ok()) {
        let source = entry.path();
        if source.is_file() {
            let destination = to.join(entry.file_name());
            std::fs::copy(&source, &destination)
                .map_err(|error| format!("could not copy {}: {error}", source.display()))?;
        }
    }
    Ok(())
}

/// Removes one template bundle for good.
///
/// Only ever a folder inside the templates directory that actually holds a
/// manifest - this function deletes recursively, and a stray path here would
/// be a catastrophe, so it is checked rather than trusted. A built-in
/// template is refused by name: it is part of the app, not the library.
pub fn delete(config: &Path, path: &str) -> Result<(), String> {
    if built_in(path).is_some() {
        let name = built_in_infos()
            .iter()
            .find(|template| template.path == path)
            .map_or(path, |template| template.name.as_str());
        return Err(format!(
            "“{name}” is a built-in template: it comes with the app and cannot be deleted"
        ));
    }
    let target = PathBuf::from(path);
    let library = templates_dir(config);
    let (Ok(target), Ok(library)) = (target.canonicalize(), library.canonicalize()) else {
        return Err(format!("{path} is not a template"));
    };
    if !target.starts_with(&library) || target == library || !target.join(MANIFEST).is_file() {
        return Err(format!("{path} is not a template"));
    }
    std::fs::remove_dir_all(&target)
        .map_err(|error| format!("could not delete {}: {error}", target.display()))
}

/// The poster bytes for one template, bundle or built-in, or an error the
/// caller treats as "no art".
pub fn poster(path: &str) -> Result<Vec<u8>, String> {
    Source::of(path)
        .poster()
        .ok_or_else(|| format!("no poster for {path}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use concat_project::model::MediaKind;
    use serde_json::json;

    fn template_document() -> Value {
        json!({
            "concat": "0.1.0", "version": 1, "name": "Beat Intro",
            "video": { "width": 1920, "height": 1080, "rateNum": 30, "rateDen": 1 },
            "media": [
                { "id": "m1", "path": "", "name": "A-roll", "duration": 4.0, "kind": "video",
                  "hasAudio": true, "placeholder": true },
                { "id": "m2", "path": "", "name": "B-roll", "duration": 2.0, "kind": "video",
                  "hasAudio": false, "placeholder": true }
            ],
            "tracks": [{ "id": "T1", "name": "Track 1", "visible": true, "muted": false }],
            "clips": [
                { "id": "c2", "trackId": "T1", "mediaId": "m2", "name": "B-roll",
                  "kind": "video", "start": 4.0, "duration": 2.0, "sourceStart": 0.0,
                  "volume": 1.0, "fadeIn": 0.0, "fadeOut": 0.0, "scale": 1.0,
                  "offsetX": 0.0, "offsetY": 0.0, "rotation": 0.0, "opacity": 1.0,
                  "speed": 1.0, "preservePitch": true, "filters": [], "videoEffects": [] },
                { "id": "c1", "trackId": "T1", "mediaId": "m1", "name": "A-roll",
                  "kind": "video", "start": 0.0, "duration": 4.0, "sourceStart": 1.0,
                  "volume": 1.0, "fadeIn": 0.0, "fadeOut": 0.0, "scale": 1.0,
                  "offsetX": 0.0, "offsetY": 0.0, "rotation": 0.0, "opacity": 1.0,
                  "speed": 1.0, "preservePitch": true, "filters": [], "videoEffects": [] }
            ]
        })
    }

    fn fill(media_id: &str, path: &str, duration: f64) -> SlotFill {
        SlotFill {
            media_id: media_id.to_owned(),
            item: concat_project::commands::NewMedia {
                path: path.to_owned(),
                name: path.rsplit('/').next().unwrap_or(path).to_owned(),
                duration: Some(duration),
                kind: MediaKind::Video,
                width: Some(1920),
                height: Some(1080),
                frame_rate: Some(30.0),
                frame_rate_fraction: Some("30/1".to_owned()),
                video_codec: Some("h264".to_owned()),
                audio_codec: None,
                has_audio: false,
                audio_tracks: Vec::new(),
                origin: None,
                color_space: Default::default(),
            },
        }
    }

    #[test]
    fn slots_come_back_in_timeline_order() {
        // c2 is listed first but starts later; the fill order is by time.
        let project = concat_project::from_document(&template_document()).expect("reads");
        let slots = slots_of(&project);
        assert_eq!(slots.len(), 2);
        assert_eq!(slots[0].media_id, "m1");
        assert_eq!(slots[0].seconds, 4.0);
        assert_eq!(slots[1].media_id, "m2");
    }

    #[test]
    fn saving_packs_a_bundle_and_it_round_trips() {
        let scratch = std::env::temp_dir().join("concat-template-save-test");
        let _ = std::fs::remove_dir_all(&scratch);
        let config = scratch.join("config");
        let project = scratch.join("project");
        std::fs::create_dir_all(&project).expect("scratch dirs");

        // A real file for the bundled music; the placeholder needs none.
        let music = project.join("music.mp3");
        std::fs::write(&music, b"not really an mp3").expect("writes");

        let mut document = template_document();
        {
            let media = document["media"].as_array_mut().expect("media");
            // m1 stays a placeholder; m2 becomes ordinary bundled media.
            media[1]["placeholder"] = Value::Bool(false);
            media[1]["path"] = Value::String(music.to_string_lossy().into_owned());
            media[1]["kind"] = Value::String("audio".to_owned());
        }

        let settings = DocumentSettings {
            canvas: [0, 0, 0, 255],
            name: "Beat Intro".to_owned(),
            width: 1920,
            height: 1080,
            rate_num: 30,
            rate_den: 1,
        };
        let info = save(
            &config,
            &document,
            &settings,
            &project.to_string_lossy(),
            "Beat Intro",
        )
        .expect("saves");
        assert_eq!(info.name, "Beat Intro");
        assert_eq!(info.slots.len(), 1, "only the placeholder is a slot");
        assert_eq!(info.slots[0].media_id, "m1");

        // The same name again is refused, not overwritten.
        assert!(
            save(
                &config,
                &document,
                &settings,
                &project.to_string_lossy(),
                "Beat Intro"
            )
            .is_err()
        );

        let bundle = PathBuf::from(&info.path);
        let packed: Value =
            serde_json::from_slice(&std::fs::read(bundle.join(MANIFEST)).expect("manifest"))
                .expect("parses");
        let media = packed["media"].as_array().expect("media");
        assert_eq!(media[0]["path"], "", "the placeholder's path is blanked");
        let bundled = media[1]["path"].as_str().expect("path");
        assert!(
            bundled.starts_with("assets/"),
            "bundled media went relative: {bundled}"
        );
        assert!(
            bundle.join(bundled).is_file(),
            "and the file really is in the bundle"
        );

        let library = list(&config);
        let saved: Vec<&TemplateInfo> = library
            .iter()
            .filter(|template| !template.built_in)
            .collect();
        assert_eq!(saved.len(), 1, "the library sees it");
        assert_eq!(saved[0].path, info.path);
        assert!(
            library
                .iter()
                .position(|template| !template.built_in)
                .is_some_and(|first| library[first..].iter().all(|template| !template.built_in)),
            "after every built-in"
        );

        // And it instantiates: the asset lands in the project, absolute.
        let location = scratch.join("projects");
        std::fs::create_dir_all(&location).expect("scratch dir");
        let made = instantiate(
            &info.path,
            &location.to_string_lossy(),
            "From bundle",
            vec![fill("m1", "/mine/clip.mp4", 6.0)],
        )
        .expect("instantiates");

        let opened = projects::read_document(&made.path)
            .expect("reads back")
            .expect("a document");
        let media = opened["media"].as_array().expect("media");
        let sound = media[1]["path"].as_str().expect("path");
        assert!(
            Path::new(sound).is_absolute() && Path::new(sound).is_file(),
            "the bundled asset was copied into the project and repointed: {sound}"
        );

        // The user's own goes when asked; the library is left with the
        // built-in ones alone.
        delete(&config, &info.path).expect("deletes");
        assert!(!bundle.exists(), "the bundle is gone");
        assert!(list(&config).iter().all(|template| template.built_in));

        let _ = std::fs::remove_dir_all(&scratch);
    }

    #[test]
    fn instantiating_fills_through_the_engine() {
        let scratch = std::env::temp_dir().join("concat-template-test");
        let _ = std::fs::remove_dir_all(&scratch);
        let bundle = scratch.join("templates").join("Beat Intro");
        std::fs::create_dir_all(&bundle).expect("scratch dir");
        std::fs::write(
            bundle.join(MANIFEST),
            serde_json::to_vec(&template_document()).expect("encodes"),
        )
        .expect("writes");

        let projects_dir = scratch.join("projects");
        std::fs::create_dir_all(&projects_dir).expect("scratch dir");
        let location = projects_dir.to_string_lossy().into_owned();

        // Missing a slot is refused before any folder is written.
        let refused = instantiate(
            &bundle.to_string_lossy(),
            &location,
            "Missing",
            vec![fill("m1", "/mine/a.mp4", 9.0)],
        );
        assert!(refused.unwrap_err().contains("slot"));

        let project = instantiate(
            &bundle.to_string_lossy(),
            &location,
            "My edit",
            vec![
                fill("m1", "/mine/a.mp4", 9.0),
                fill("m2", "/mine/b.mp4", 9.0),
            ],
        )
        .expect("instantiates");
        assert_eq!((project.width, project.height), (1920, 1080));

        let document = projects::read_document(&project.path)
            .expect("reads back")
            .expect("a document");
        let media = document["media"].as_array().expect("media");
        assert!(media.iter().all(|item| {
            !item
                .get("placeholder")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        }));
        assert_eq!(media[0]["path"], "/mine/a.mp4");
        // The slot kept the template's timing; the in-point reset (c1 had 1.0).
        let clips = document["clips"].as_array().expect("clips");
        let c1 = clips.iter().find(|clip| clip["id"] == "c1").expect("c1");
        assert_eq!(c1["start"], 0.0);
        assert_eq!(c1["duration"], 4.0);
        assert_eq!(c1["sourceStart"], 0.0);

        let _ = std::fs::remove_dir_all(&scratch);
    }

    /// The names the built-in templates ship under, in the language of
    /// their words.
    const SHIPPED: [&str; 4] = [
        "Giới thiệu sản phẩm",
        "Flash sale",
        "Review nhanh",
        "Đập hộp",
    ];

    /// An empty library lists every built-in template, each marked so, in
    /// name order: upright 1080p at 30, three to six slots, a poster, and
    /// an id for a path.
    #[test]
    fn the_built_in_templates_are_listed_and_marked() {
        let scratch = tempfile::tempdir().expect("a scratch folder");
        let library = list(scratch.path());
        let mut names: Vec<&str> = library
            .iter()
            .map(|template| template.name.as_str())
            .collect();
        assert!(names.is_sorted(), "in name order: {names:?}");
        names.sort_unstable();
        let mut shipped = SHIPPED.to_vec();
        shipped.sort_unstable();
        assert_eq!(names, shipped);
        for template in &library {
            let id = template.path.as_str();
            assert!(template.built_in, "{id}");
            assert!(
                id.starts_with("pao.template-") && built_in(id).is_some(),
                "{id}"
            );
            assert_eq!((template.width, template.height), (1080, 1920), "{id}");
            assert_eq!((template.rate_num, template.rate_den), (30, 1), "{id}");
            assert!(
                (3..=6).contains(&template.slots.len()),
                "{id}: {} slots",
                template.slots.len()
            );
            for slot in &template.slots {
                assert!(
                    slot.seconds > 0.0 && !slot.name.is_empty(),
                    "{id}: {slot:?}"
                );
            }
            assert!(
                (8.0..=20.0).contains(&template.seconds),
                "{id}: {} s",
                template.seconds
            );
            assert!(template.has_poster, "{id}");
            let poster = poster(id).expect("a poster");
            assert!(poster.starts_with(&[0xff, 0xd8]), "{id}: a JPEG");
        }
    }

    /// A built-in template is part of the app: deleting one is refused by
    /// its name, and it is still there after.
    #[test]
    fn a_built_in_template_is_not_deleted() {
        let scratch = tempfile::tempdir().expect("a scratch folder");
        for template in list(scratch.path()) {
            let refused = delete(scratch.path(), &template.path).unwrap_err();
            assert!(
                refused.contains(&template.name) && refused.contains("built-in"),
                "{refused}"
            );
        }
        assert_eq!(list(scratch.path()).len(), SHIPPED.len());
    }

    /// Every built-in template makes a project like any other: refused
    /// with a slot unfilled, and otherwise an upright 1080p project at 30
    /// with each slot's clips playing its file for as long as the template
    /// says, which opens as the window opens a project with nothing to
    /// upgrade, take off or hold back.
    #[test]
    fn every_built_in_template_makes_an_upright_project_with_its_slots_filled() {
        let scratch = tempfile::tempdir().expect("a scratch folder");
        let location = scratch.path().join("projects");
        std::fs::create_dir_all(&location).expect("a projects folder");
        let location = location.to_string_lossy().into_owned();
        for template in list(&scratch.path().join("config")) {
            let file = |index: usize| format!("/mine/{}-{index}.mp4", template.path);
            let short: Vec<SlotFill> = template
                .slots
                .iter()
                .enumerate()
                .skip(1)
                .map(|(index, slot)| fill(&slot.media_id, &file(index), 30.0))
                .collect();
            let refused = instantiate(&template.path, &location, "Short", short).unwrap_err();
            assert!(refused.contains("slot"), "{refused}");
            assert!(!Path::new(&location).join("Short").exists());

            let fills = template
                .slots
                .iter()
                .enumerate()
                .map(|(index, slot)| fill(&slot.media_id, &file(index), 30.0))
                .collect();
            let made =
                instantiate(&template.path, &location, &template.name, fills).expect("makes it");
            assert_eq!(
                (made.width, made.height, made.rate_num, made.rate_den),
                (1080, 1920, 30, 1)
            );
            let document = projects::read_document(&made.path)
                .expect("reads back")
                .expect("a document");
            assert_eq!(document["name"], template.name.as_str());
            let project = concat_project::from_document(&document).expect("a project");
            let timeline = project.active();
            assert_eq!((timeline.video.width, timeline.video.height), (1080, 1920));
            assert_eq!((timeline.video.rate_num, timeline.video.rate_den), (30, 1));
            assert!(project.media.iter().all(|item| !item.placeholder));
            for (index, slot) in template.slots.iter().enumerate() {
                let item = project
                    .media
                    .iter()
                    .find(|item| item.id == slot.media_id)
                    .expect("the slot's media");
                assert_eq!(item.path, file(index), "{}", template.path);
                let seconds: f64 = timeline
                    .clips
                    .iter()
                    .filter(|clip| clip.media_id == slot.media_id)
                    .map(|clip| clip.duration)
                    .sum();
                assert!((seconds - slot.seconds).abs() < 1e-9, "{}", template.path);
            }

            let session = crate::Session::open_info(&made).expect("opens");
            assert!(session.upgraded().is_empty(), "{}", template.path);
            let retired = session.retired();
            assert!(
                retired.reversed.is_empty() && retired.animated.is_empty(),
                "{}",
                template.path
            );
            assert!(session.unread().is_empty(), "{}", template.path);
        }
    }

    /// Each built-in document reads whole and writes back exactly as it
    /// is: nothing held back, upgraded or taken off, no number pulled back
    /// into range. It names only packages this build has, carries no file
    /// but its slots and no font file, and sets every title in a bundled
    /// face that spells every Vietnamese letter and every letter of its
    /// words. A change to the document format fails here: write the
    /// templates again (see `design.rs`).
    #[test]
    fn the_built_in_documents_read_without_repairs() {
        let catalogue = concat_effects::Catalogue::builtin();
        let fonts = concat_text::Fonts::bundled();
        for template in built_ins() {
            let id = template.id;
            let document: Value = serde_json::from_str(template.document).expect("JSON");
            assert_eq!(
                concat_project::document_version(&document),
                concat_project::DOCUMENT_VERSION,
                "{id}"
            );
            let mut editor = Editor::from_document(&document).expect("reads");
            assert!(editor.project().unread_summary().is_empty(), "{id}");
            assert!(
                !editor.upgrade_links(|link| catalogue.upgrade(link)),
                "{id}: a retired effect"
            );
            let retired = editor.drop_retired_fields();
            assert!(
                retired.reversed.is_empty() && retired.animated.is_empty(),
                "{id}"
            );
            let info = Source::BuiltIn(template).info(&document).expect("info");
            let settings = DocumentSettings {
                name: info.name.clone(),
                width: info.width,
                height: info.height,
                rate_num: info.rate_num,
                rate_den: info.rate_den,
                canvas: editor.project().active().video.canvas,
            };
            assert!(
                editor.to_document(&settings) == document,
                "{id}: it does not write back as it reads"
            );

            let project = editor.project();
            assert!(project.fonts.is_empty(), "{id}");
            for item in &project.media {
                assert!(
                    item.placeholder && item.path.is_empty(),
                    "{id}: {}",
                    item.name
                );
            }
            for clip in &project.active().clips {
                for link in &clip.video_effects {
                    assert!(catalogue.get(&link.id).is_some(), "{id}: {}", link.id);
                }
                let Some(text) = &clip.text else {
                    continue;
                };
                let weights = std::iter::once(text.font_weight)
                    .chain(text.runs.iter().filter_map(|run| run.style.font_weight));
                for weight in weights {
                    let weight = weight.round() as u16;
                    for (what, letters) in [
                        ("a Vietnamese letter", concat_text::VIETNAMESE_LETTERS),
                        ("a letter of its words", text.content.as_str()),
                    ] {
                        let lacking = fonts.missing(&text.font_family, weight, letters);
                        assert!(
                            lacking.is_empty(),
                            "{id}: {} {weight} lacks {what}, {lacking:?}, for {:?}",
                            text.font_family,
                            text.content
                        );
                    }
                }
            }
        }
    }
}
