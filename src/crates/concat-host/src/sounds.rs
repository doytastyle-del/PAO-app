// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah

//! The user's own sound library: the Audio page's Mine shelf.
//!
//! A sound brought in here is copied into `<library>/audio/` (see
//! [`AppDirs::library`]), so it is there in every project and survives the
//! original being moved or deleted. Beside the copies is `library.json`,
//! the index: each sound's name, its file, how long it is and a small
//! envelope of it - sixty-four bars, read once at import - so the shelf
//! draws every card without decoding anything when it opens.
//!
//! Beside them, the built-in shelf. In PAO it is the sounds the app
//! carries - `sounds/` beside this crate, compiled in, every one free of
//! rights (CC0) - each written out of the binary on first use into
//! `<data>/sounds/`, checked against its digest as a download is. Concat
//! read its list from its assets repository and fetched each sound from
//! there, which PAO does not ([`ONLINE`]); see `docs/AUDIO_LIBRARY.md`.
//!
//! Nothing here touches a project. A sound put on the timeline is copied
//! again into that project's own folder by the window, so a project never
//! points into the library and removing a sound from it breaks nothing.

use std::path::{Path, PathBuf};

use concat_core::Halt;
use serde::{Deserialize, Serialize};

use crate::AppDirs;

/// How many bars a card's envelope has.
pub const BARS: usize = 64;

/// The extensions the library takes: sound files, the way the bin's
/// import names them. A video's soundtrack is not a library sound.
pub const EXTENSIONS: [&str; 9] = [
    "mp3", "wav", "aac", "m4a", "flac", "ogg", "opus", "aif", "aiff",
];

/// One sound in the library.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Sound {
    /// Stable for as long as the sound is in the library; what a drag
    /// carries and what the index is keyed by.
    pub id: String,
    /// What the card says: the file's name without its extension, at
    /// first.
    pub name: String,
    /// The copy's file name inside the library folder.
    pub file: String,
    /// Seconds.
    pub duration: f64,
    /// A shelf of the user's choosing; empty for none. Kept for the day
    /// the shelf offers categories of one's own.
    #[serde(default)]
    pub category: String,
    /// The envelope: [`BARS`] peaks, each `0..=1`, quantised to hundredths.
    #[serde(default)]
    pub bars: Vec<f32>,
    /// When it came in, as Unix seconds: the shelf's order, newest first.
    #[serde(default)]
    pub added: u64,
}

/// The index on disk.
#[derive(Serialize, Deserialize, Default)]
struct Index {
    #[serde(default)]
    sounds: Vec<Sound>,
}

/// The library: its folder and what is in it.
#[derive(Clone, Debug, Default)]
pub struct Library {
    /// The folder: the copies and the index beside them.
    pub dir: PathBuf,
    /// Newest first.
    pub sounds: Vec<Sound>,
}

impl Library {
    /// Where the library lives on this machine.
    pub fn dir_in(dirs: &AppDirs) -> PathBuf {
        dirs.library().join("audio")
    }

    /// The library as the index has it. A missing or unreadable index is
    /// an empty library, and a sound whose copy has gone is left out.
    pub fn open(dirs: &AppDirs) -> Library {
        Library::at(Self::dir_in(dirs))
    }

    /// The library in `dir`; see [`Library::open`].
    pub fn at(dir: PathBuf) -> Library {
        let index: Index = std::fs::read(dir.join("library.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let sounds = index
            .sounds
            .into_iter()
            .filter(|sound| is_plain_name(&sound.file) && dir.join(&sound.file).is_file())
            .collect();
        Library { dir, sounds }
    }

    /// The copy of `sound` on disk.
    pub fn path_of(&self, sound: &Sound) -> PathBuf {
        self.dir.join(&sound.file)
    }

    /// The sound by its id.
    pub fn get(&self, id: &str) -> Option<&Sound> {
        self.sounds.iter().find(|sound| sound.id == id)
    }

    /// Writes the index, through a temporary file and a rename, so a crash
    /// mid-write leaves the last one whole.
    fn save(&self) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir)
            .map_err(|error| format!("could not create {}: {error}", self.dir.display()))?;
        let index = Index {
            sounds: self.sounds.clone(),
        };
        let bytes = serde_json::to_vec_pretty(&index).map_err(|error| error.to_string())?;
        let path = self.dir.join("library.json");
        let partial = self.dir.join("library.json.partial");
        std::fs::write(&partial, bytes)
            .and_then(|()| std::fs::rename(&partial, &path))
            .map_err(|error| format!("could not write {}: {error}", path.display()))
    }

    /// Takes in a sound [`prepare`] made, and writes the index.
    pub fn add(&mut self, sound: Sound) -> Result<(), String> {
        self.sounds.retain(|held| held.id != sound.id);
        self.sounds.insert(0, sound);
        self.save()
    }

    /// Deletes the copy and forgets the sound. A copy already gone is not
    /// an error: what the person asked for is that it be gone.
    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        let Some(at) = self.sounds.iter().position(|sound| sound.id == id) else {
            return Ok(());
        };
        let sound = self.sounds.remove(at);
        let path = self.path_of(&sound);
        if let Err(error) = std::fs::remove_file(&path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            self.sounds.insert(at, sound);
            return Err(format!("could not delete {}: {error}", path.display()));
        }
        self.save()
    }
}

/// Whether a path is a sound the library takes, by its extension.
pub fn is_sound(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            EXTENSIONS
                .iter()
                .any(|known| known.eq_ignore_ascii_case(extension))
        })
}

/// A file name with nothing in it that could walk out of a folder.
fn is_plain_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', ':'])
        && Path::new(name).file_name().is_some_and(|file| file == name)
}

/// Copies `source` into the library folder `dir` and reads what its card
/// needs: how long it is, and its envelope. Slow - a decode of the whole
/// file - so a worker's; [`Library::add`] then takes the result in on the
/// window's thread.
///
/// The copy keeps the file's own name, numbered when the folder already
/// has one by it, and a file that is not sound is refused before anything
/// is copied.
pub fn prepare(dir: &Path, source: &Path) -> Result<Sound, String> {
    if !is_sound(source) {
        return Err(format!("{} is not a sound file", source.display()));
    }
    let summary = crate::media::probe(&source.to_string_lossy())?;
    if summary.audio.is_none() {
        return Err(format!("{} has no sound in it", source.display()));
    }
    std::fs::create_dir_all(dir)
        .map_err(|error| format!("could not create {}: {error}", dir.display()))?;
    let stem = source
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Sound".to_owned());
    let extension = source
        .extension()
        .map(|extension| extension.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let file = free_name(dir, &stem, &extension);
    let target = dir.join(&file);
    std::fs::copy(source, &target)
        .map_err(|error| format!("could not copy {}: {error}", source.display()))?;
    let duration = summary.duration.unwrap_or(0.0);
    let bars = envelope(&target, duration).unwrap_or_default();
    let added = now();
    Ok(Sound {
        id: format!(
            "{:012x}",
            crate::media::fnv1a(format!("{file}|{added}").as_bytes()) & 0xffff_ffff_ffff
        ),
        name: stem,
        file,
        duration,
        category: String::new(),
        bars,
        added,
    })
}

/// `stem.extension` in `dir`, or `stem 2.extension` and on, whichever is
/// free, with anything that could not be a plain file name taken out.
fn free_name(dir: &Path, stem: &str, extension: &str) -> String {
    let clean: String = stem
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let clean = clean.trim().trim_matches('.');
    let clean = if clean.is_empty() { "Sound" } else { clean };
    let named = |n: u32| {
        let stem = if n == 1 {
            clean.to_owned()
        } else {
            format!("{clean} {n}")
        };
        if extension.is_empty() {
            stem
        } else {
            format!("{stem}.{extension}")
        }
    };
    (1..)
        .map(named)
        .find(|name| name != "library.json" && !dir.join(name).exists())
        .unwrap_or_else(|| "Sound".to_owned())
}

/// The envelope a card draws: [`BARS`] peaks across the whole file.
pub fn envelope(path: &Path, duration: f64) -> Option<Vec<f32>> {
    // A hundred buckets a second is plenty for sixty-four bars, and a
    // tenth of the work of the timeline's resolution.
    let peaks = concat_media::peaks::extract(path, 100, None).ok()?;
    let span = if duration > 0.0 {
        duration as f32
    } else {
        peaks.len() as f32 / peaks.buckets_per_second.max(1.0)
    };
    if span <= 0.0 {
        return None;
    }
    let pitch = span / BARS as f32;
    Some(
        (0..BARS)
            .map(|bar| {
                let (low, high) = peaks.extremes(bar as f32 * pitch, (bar + 1) as f32 * pitch);
                (high.max(-low).clamp(0.0, 1.0) * 100.0).round() / 100.0
            })
            .collect(),
    )
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

// ── Concat's own sounds ─────────────────────────────────────────────────

/// The Concat shelf's manifest, as `concatapp/assets/audio/manifest.json`
/// has it; the schema is `docs/AUDIO_LIBRARY.md`.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Catalogue {
    /// The format: 1.
    #[serde(default)]
    pub version: u32,
    /// The sounds, in the order the shelf shows them.
    #[serde(default)]
    pub sounds: Vec<Listed>,
}

/// One sound of Concat's.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Listed {
    /// Stable for ever: `[a-z0-9-]`.
    pub id: String,
    /// What the row shows.
    pub name: String,
    /// Whoosh, Impact, Riser, Ambience or Music.
    #[serde(default)]
    pub category: String,
    /// The file's name in the repository's `audio/` folder.
    pub file: String,
    /// Seconds.
    #[serde(default)]
    pub duration: f64,
    /// Its size, for the progress bar; 0 when not given.
    #[serde(default)]
    pub bytes: u64,
    /// CC0-1.0, and nothing else is shown.
    #[serde(default)]
    pub license: String,
    /// Where it was found.
    #[serde(default)]
    pub source: String,
    /// Who made it, when known.
    #[serde(default)]
    pub author: String,
    /// Lowercase hex: what the download must match.
    #[serde(default)]
    pub sha256: String,
    /// The envelope its card draws, [`BARS`] peaks each `0..=1` as
    /// [`envelope`] reads them, written in the list so the card has it
    /// before the file is ever opened; empty for none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bars: Vec<f32>,
    /// Where a sound neither carried nor on Concat's mirror is downloaded
    /// from, tried in order: the music library's tracks (see
    /// [`music_catalogue`]). `https` only; empty for none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub urls: Vec<String>,
}

impl Listed {
    /// Whether the entry can be offered: a plain file name, an id of the
    /// shape the cache keys on, a digest to check against, CC0, and only
    /// `https` addresses to fetch it from.
    pub fn is_offered(&self) -> bool {
        let license = self.license.to_ascii_uppercase();
        !self.id.is_empty()
            && self
                .id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            && is_plain_name(&self.file)
            && self.sha256.len() == 64
            && self.sha256.chars().all(|c| c.is_ascii_hexdigit())
            && (license == "CC0" || license == "CC0-1.0")
            && self.urls.iter().all(|url| url.starts_with("https://"))
    }
}

impl Catalogue {
    /// Read from the manifest's bytes, keeping only the entries that can be
    /// offered.
    pub fn parse(bytes: &[u8]) -> Result<Catalogue, String> {
        let mut catalogue: Catalogue = serde_json::from_slice(bytes)
            .map_err(|error| format!("the sound list is not readable: {error}"))?;
        catalogue.sounds.retain(Listed::is_offered);
        for sound in &mut catalogue.sounds {
            sound.sha256.make_ascii_lowercase();
        }
        Ok(catalogue)
    }

    /// The sound by its id.
    pub fn get(&self, id: &str) -> Option<&Listed> {
        self.sounds.iter().find(|sound| sound.id == id)
    }
}

/// Where the built-in sounds and their manifest are cached:
/// `<data>/sounds/`.
pub fn cache_dir(dirs: &AppDirs) -> PathBuf {
    dirs.data.join("sounds")
}

/// The sounds the app carries: the built-in shelf's manifest and the files
/// it names, compiled in from `sounds/` (see `build.rs`); none on a phone.
mod builtin {
    include!(concat!(env!("OUT_DIR"), "/builtin_sounds.rs"));
}

/// The built-in shelf the app carries, when it carries one.
pub fn builtin_catalogue() -> Option<Catalogue> {
    if builtin::MANIFEST.is_empty() {
        return None;
    }
    Catalogue::parse(builtin::MANIFEST)
        .ok()
        .filter(|catalogue| !catalogue.sounds.is_empty())
}

/// Whether the app carries `sound`: it plays and lays down at once, with
/// nothing to fetch, whether or not it has been written out yet.
pub fn carries(sound: &Listed) -> bool {
    builtin_bytes(&sound.file).is_some()
}

/// The bytes the app carries for the file `file`, when it carries them.
fn builtin_bytes(file: &str) -> Option<&'static [u8]> {
    builtin::FILES
        .iter()
        .find(|(name, _)| *name == file)
        .map(|(_, bytes)| *bytes)
}

/// What the built-in shelf lists from its first frame: the sounds the app
/// carries while the online list is off ([`ONLINE`]), else the list as
/// last fetched.
pub fn shelf_catalogue(dirs: &AppDirs) -> Option<Catalogue> {
    if ONLINE {
        return cached_catalogue(dirs);
    }
    builtin_catalogue().or_else(|| cached_catalogue(dirs))
}

/// Whether the Audio page's built-in shelf is fetched at all. PAO does not
/// fetch it: Concat's list and files live in its author's repository, and
/// PAO's own sounds come with the app. Sounds already downloaded by an
/// earlier build still play from the cache.
pub const ONLINE: bool = false;

/// Why a sound was not fetched, when [`ONLINE`] is off.
pub const OFFLINE: &str = "PAO does not download online sounds";

// ── The music library ──────────────────────────────────────────────────

/// The music library's list, compiled in from `music/manifest.json`:
/// tracks free of rights (CC0), without words, picked for a seller's
/// videos; `music/README.md` says where they come from. The files are not
/// carried - some three hundred megabytes of them - but downloaded from each
/// track's own `urls` the first time it is heard or laid down, checked
/// against its digest, and kept in [`cache_dir`] after. Those addresses
/// are public repositories of free music, not Concat's, so [`ONLINE`]
/// does not govern them.
const MUSIC_MANIFEST: &[u8] = include_bytes!("../music/manifest.json");

/// The music library, when its list reads and offers a track.
pub fn music_catalogue() -> Option<Catalogue> {
    Catalogue::parse(MUSIC_MANIFEST)
        .ok()
        .filter(|catalogue| !catalogue.sounds.is_empty())
}

/// A sound the app offers by its id: one it carries, else a track of the
/// music library.
pub fn offered(id: &str) -> Option<Listed> {
    builtin_catalogue()
        .and_then(|catalogue| catalogue.get(id).cloned())
        .or_else(|| music_catalogue().and_then(|catalogue| catalogue.get(id).cloned()))
}

/// The manifest as last fetched, when it has been.
pub fn cached_catalogue(dirs: &AppDirs) -> Option<Catalogue> {
    let bytes = std::fs::read(cache_dir(dirs).join("manifest.json")).ok()?;
    Catalogue::parse(&bytes).ok()
}

/// Fetches the manifest, and keeps it for the sessions after. `Ok(None)`
/// when there is none yet - the repository answers 404 until the pack is
/// published - which the shelf says as "coming soon" rather than as an
/// error.
pub fn fetch_catalogue(dirs: &AppDirs) -> Result<Option<Catalogue>, String> {
    use std::io::Read;
    if !ONLINE {
        return Ok(shelf_catalogue(dirs));
    }
    let response = match crate::net::get(
        crate::models::SOUNDS_MANIFEST,
        std::time::Duration::from_secs(15),
        std::time::Duration::from_secs(30),
        crate::net::Trust::Shipped,
        &|request| request,
    ) {
        Ok(response) => response,
        Err(failure) if matches!(failure.error, ureq::Error::Status(404, _)) => return Ok(None),
        Err(failure) => {
            return Err(format!(
                "the sound list did not answer: {}: {failure}",
                failure.cause.describe()
            ));
        }
    };
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(4 * 1024 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("the sound list did not arrive: {error}"))?;
    let catalogue = Catalogue::parse(&bytes)?;
    let dir = cache_dir(dirs);
    if std::fs::create_dir_all(&dir).is_ok() {
        let _ = std::fs::write(dir.join("manifest.json"), &bytes);
    }
    Ok(Some(catalogue))
}

/// Where `sound` is kept once downloaded: its digest's head in the name,
/// so new bytes under the same name are a new file.
pub fn cached_file(dirs: &AppDirs, sound: &Listed) -> PathBuf {
    cache_dir(dirs).join(format!("{}-{}", &sound.sha256[..12], sound.file))
}

/// A sound the app carries, written out of it to `target` in the cache once
/// its bytes are checked against the manifest's digest, as a download's
/// are: a build whose list and files disagree says so rather than play the
/// wrong sound.
fn write_builtin(
    dirs: &AppDirs,
    sound: &Listed,
    bytes: &[u8],
    target: &Path,
) -> Result<PathBuf, Halt> {
    use sha2::{Digest, Sha256};
    let digest: String = Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if digest != sound.sha256 {
        return Err(format!(
            "the built-in sound {} is not the file its list names (sha256 {digest})",
            sound.file
        )
        .into());
    }
    let dir = cache_dir(dirs);
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("could not create {}: {error}", dir.display()))?;
    let partial = partial_of(target);
    std::fs::write(&partial, bytes).map_err(|error| {
        let _ = std::fs::remove_file(&partial);
        format!("could not write {}: {error}", partial.display())
    })?;
    if let Err(error) = std::fs::rename(&partial, target) {
        let _ = std::fs::remove_file(&partial);
        // Another write got there first - on Windows a sound being played
        // cannot be replaced - and what is there is the same sound whole.
        let whole = std::fs::metadata(target).is_ok_and(|meta| meta.len() == bytes.len() as u64);
        if !whole {
            return Err(format!("could not keep {}: {error}", target.display()).into());
        }
    }
    Ok(target.to_path_buf())
}

/// A name of one write's own beside `target` - the window's pane and an
/// API server in the same process can write the same sound at once, and
/// so can two processes - so each finishes its own copy before it is moved
/// into place.
fn partial_of(target: &Path) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    /// Numbers each write in this process, so no two share a partial file.
    static WRITES: AtomicU64 = AtomicU64::new(0);
    target.with_extension(format!(
        "partial-{}-{}",
        std::process::id(),
        WRITES.fetch_add(1, Ordering::Relaxed)
    ))
}

/// Brings `sound` into the cache and returns where it is: written out of
/// the app when the app carries it (see [`write_builtin`]), else
/// downloaded - from its own `urls`, a music library track's, or, online
/// only ([`ONLINE`]), from Concat's mirror and then its repository - and
/// checked against its digest, a file that does not match deleted. Blocks:
/// a worker's.
pub fn fetch_sound(
    dirs: &AppDirs,
    sound: &Listed,
    cancel: &std::sync::atomic::AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<PathBuf, Halt> {
    let target = cached_file(dirs, sound);
    if target.is_file() {
        return Ok(target);
    }
    if let Some(bytes) = builtin_bytes(&sound.file) {
        return write_builtin(dirs, sound, bytes, &target);
    }
    let sources = if !sound.urls.is_empty() {
        sound.urls.clone()
    } else if ONLINE {
        crate::models::sound_sources(&sound.file)
    } else {
        return Err(OFFLINE.into());
    };
    let dir = cache_dir(dirs);
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("could not create {}: {error}", dir.display()))?;
    let partial = partial_of(&target);
    let mut last = String::new();
    for url in sources.iter().filter(|url| url.starts_with("https://")) {
        // Each source from its first byte: a piece of another's file is
        // not resumed into this one's.
        let _ = std::fs::remove_file(&partial);
        match crate::models::download(url, &partial, sound.bytes, cancel, progress) {
            Ok(_) => match crate::models::verify(&partial, &sound.sha256) {
                Ok(()) => {
                    return std::fs::rename(&partial, &target)
                        .map(|()| target.clone())
                        .map_err(|error| {
                            let _ = std::fs::remove_file(&partial);
                            format!("could not keep {}: {error}", target.display()).into()
                        });
                }
                Err(error) => last = error,
            },
            Err(Halt::Cancelled) => {
                let _ = std::fs::remove_file(&partial);
                return Err(Halt::Cancelled);
            }
            Err(Halt::Failed(error)) => last = error,
        }
    }
    let _ = std::fs::remove_file(&partial);
    Err(Halt::Failed(last))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("concat-sounds-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The shelf the app carries: every sound offered (CC0, a digest), its
    /// bytes carried and matching its digest and size, every file carried
    /// named by a sound, ids unique, each in one of the shelf's categories,
    /// and the lot small enough to carry. A desktop app must carry one.
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    #[test]
    fn the_sounds_the_app_carries_are_offered_whole_and_named() {
        use sha2::{Digest, Sha256};
        let raw: serde_json::Value =
            serde_json::from_slice(builtin::MANIFEST).expect("the manifest is JSON");
        let listed = raw["sounds"].as_array().expect("a list of sounds").len();
        let catalogue = builtin_catalogue().expect("a desktop app carries the built-in shelf");
        assert_eq!(
            catalogue.sounds.len(),
            listed,
            "every sound is offered: CC0, a plain file name, a digest"
        );
        let categories = [
            "whoosh", "impact", "riser", "pop", "ding", "fun", "ambience", "music",
        ];
        let mut ids = std::collections::HashSet::new();
        let mut total = 0;
        for sound in &catalogue.sounds {
            assert!(ids.insert(sound.id.clone()), "{} twice", sound.id);
            assert!(
                categories.contains(&sound.category.to_ascii_lowercase().as_str()),
                "{}: {}",
                sound.id,
                sound.category
            );
            assert!(!sound.name.trim().is_empty(), "{} has no name", sound.id);
            assert!(sound.duration > 0.0, "{} has no length", sound.id);
            assert_eq!(sound.bars.len(), BARS, "{} draws its card", sound.id);
            assert!(
                sound.bars.iter().all(|bar| (0.0..=1.0).contains(bar)),
                "{}",
                sound.id
            );
            let bytes = builtin_bytes(&sound.file)
                .unwrap_or_else(|| panic!("{} is listed but not carried", sound.file));
            assert_eq!(bytes.len() as u64, sound.bytes, "{}", sound.file);
            let digest: String = Sha256::digest(bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            assert_eq!(digest, sound.sha256, "{}", sound.file);
            total += bytes.len();
        }
        for (name, _) in builtin::FILES {
            assert!(
                catalogue.sounds.iter().any(|sound| sound.file == *name),
                "{name} is carried but not listed"
            );
        }
        assert!(total <= 25 * 1024 * 1024, "{total} bytes to carry");
    }

    /// A sound the app carries is written into the cache on first use, as
    /// its digest says, and found there after without being written again;
    /// the shelf lists the carried sounds from its first frame; and a list
    /// whose digest disagrees with the carried bytes is refused, nothing
    /// written. Nothing goes online.
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    #[test]
    fn a_carried_sound_is_written_out_once_and_found_after() {
        let dir = scratch("builtin");
        let dirs = AppDirs::under(&dir);
        let catalogue = builtin_catalogue().expect("carried");
        let sound = &catalogue.sounds[0];
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let path = fetch_sound(&dirs, sound, &cancel, &mut |_, _| {}).expect("written out");
        assert_eq!(path, cached_file(&dirs, sound));
        assert_eq!(
            std::fs::read(&path).expect("the copy"),
            builtin_bytes(&sound.file).expect("carried")
        );
        let written = std::fs::metadata(&path)
            .and_then(|meta| meta.modified())
            .expect("a time");
        let again = fetch_sound(&dirs, sound, &cancel, &mut |_, _| {}).expect("found");
        assert_eq!(again, path);
        assert_eq!(
            std::fs::metadata(&path)
                .and_then(|meta| meta.modified())
                .expect("a time"),
            written,
            "not written twice"
        );
        assert_eq!(
            shelf_catalogue(&dirs).map(|shelf| shelf.sounds.len()),
            Some(catalogue.sounds.len())
        );

        let mut wrong = sound.clone();
        wrong.sha256 = "0".repeat(64);
        match fetch_sound(&dirs, &wrong, &cancel, &mut |_, _| {}) {
            Err(Halt::Failed(why)) => assert!(why.contains("not the file"), "{why}"),
            other => panic!("refused, not {other:?}"),
        }
        assert!(!cached_file(&dirs, &wrong).exists(), "nothing written");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Several writes of one carried sound at once - the window's pane and
    /// an API server in one process, say - each end with the whole sound in
    /// place, none failing, and leave no partial file behind.
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    #[test]
    fn a_carried_sound_written_by_several_at_once_ends_whole_for_each() {
        let dir = scratch("builtin-race");
        let dirs = AppDirs::under(&dir);
        let catalogue = builtin_catalogue().expect("carried");
        let sound = catalogue
            .sounds
            .iter()
            .max_by_key(|sound| sound.bytes)
            .expect("a sound")
            .clone();
        let bytes = builtin_bytes(&sound.file).expect("carried");
        let writers: Vec<_> = (0..8)
            .map(|_| {
                let (dirs, sound) = (dirs.clone(), sound.clone());
                std::thread::spawn(move || {
                    let cancel = std::sync::atomic::AtomicBool::new(false);
                    fetch_sound(&dirs, &sound, &cancel, &mut |_, _| {})
                })
            })
            .collect();
        for writer in writers {
            let path = writer
                .join()
                .expect("a writer")
                .expect("each write ends well");
            assert_eq!(std::fs::read(&path).expect("the sound"), bytes);
        }
        let leftovers: Vec<String> = std::fs::read_dir(cache_dir(&dirs))
            .expect("the cache")
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains("partial"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_name_is_numbered_rather_than_overwritten() {
        let dir = scratch("names");
        assert_eq!(free_name(&dir, "Whoosh", "wav"), "Whoosh.wav");
        std::fs::write(dir.join("Whoosh.wav"), b"x").unwrap();
        assert_eq!(free_name(&dir, "Whoosh", "wav"), "Whoosh 2.wav");
        assert_eq!(free_name(&dir, "../up", "wav"), "_up.wav");
        assert_eq!(free_name(&dir, "  ", "mp3"), "Sound.mp3");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_sound_files_are_taken() {
        assert!(is_sound(Path::new("/a/Rain.WAV")));
        assert!(is_sound(Path::new("b.m4a")));
        assert!(!is_sound(Path::new("clip.mp4")));
        assert!(!is_sound(Path::new("noextension")));
    }

    /// The index keeps what is added, newest first, survives a reopen, and
    /// forgets a sound whose copy has gone; a removal deletes the copy.
    #[test]
    fn the_index_round_trips_and_a_removal_deletes_the_copy() {
        let dir = scratch("index");
        let mut library = Library::at(dir.clone());
        assert!(library.sounds.is_empty());
        for (id, file) in [("a", "One.wav"), ("b", "Two.wav")] {
            std::fs::write(dir.join(file), b"riff").unwrap();
            library
                .add(Sound {
                    id: id.into(),
                    name: file.trim_end_matches(".wav").into(),
                    file: file.into(),
                    duration: 1.5,
                    category: String::new(),
                    bars: vec![0.5; BARS],
                    added: 1,
                })
                .unwrap();
        }
        let reopened = Library::at(dir.clone());
        assert_eq!(
            reopened
                .sounds
                .iter()
                .map(|s| s.id.as_str())
                .collect::<Vec<_>>(),
            ["b", "a"]
        );
        assert_eq!(reopened.get("a").unwrap().bars.len(), BARS);

        library.remove("b").unwrap();
        assert!(!dir.join("Two.wav").exists());
        std::fs::remove_file(dir.join("One.wav")).unwrap();
        assert!(
            Library::at(dir.clone()).sounds.is_empty(),
            "a missing copy is left out"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Only CC0 entries with a digest and a plain file name are offered.
    #[test]
    fn a_manifest_offers_only_what_it_can_check() {
        let digest = "A".repeat(64);
        let bytes = format!(
            r#"{{"version":1,"sounds":[
                {{"id":"whoosh-1","name":"Whoosh","category":"Whoosh","file":"w.ogg","duration":1.2,"license":"CC0-1.0","source":"s","sha256":"{digest}"}},
                {{"id":"bad","name":"No digest","file":"x.ogg","license":"CC0"}},
                {{"id":"paid","name":"Not CC0","file":"y.ogg","license":"CC-BY-4.0","sha256":"{digest}"}},
                {{"id":"up","name":"Escapes","file":"../z.ogg","license":"CC0","sha256":"{digest}"}}
            ]}}"#
        );
        let catalogue = Catalogue::parse(bytes.as_bytes()).expect("parses");
        assert_eq!(catalogue.sounds.len(), 1);
        let sound = catalogue.get("whoosh-1").unwrap();
        assert_eq!(sound.sha256, "a".repeat(64), "digests compare in lowercase");
        let dirs = AppDirs::under(Path::new("/cache"));
        assert_eq!(
            cached_file(&dirs, sound),
            Path::new("/cache/sounds/aaaaaaaaaaaa-w.ogg")
        );
        assert!(Catalogue::parse(b"not json").is_err());
    }

    /// The Music library: every track offered (CC0, a digest, a plain file
    /// name), none carried, ids unique and apart from the built-in shelf's,
    /// each under one of the four moods with every mood filled, a length
    /// and an envelope; and each fetched only over `https` from the two
    /// free music mirrors - never from Concat's servers.
    #[test]
    fn the_music_library_is_offered_from_free_mirrors_only() {
        let raw: serde_json::Value =
            serde_json::from_slice(MUSIC_MANIFEST).expect("the music list is JSON");
        let listed = raw["sounds"].as_array().expect("a list of tracks").len();
        let catalogue = music_catalogue().expect("a music library");
        assert_eq!(catalogue.sounds.len(), listed, "every track is offered");
        assert!(listed >= 40, "{listed} tracks");
        let builtin: Vec<String> = builtin_catalogue()
            .map(|catalogue| catalogue.sounds.into_iter().map(|sound| sound.id).collect())
            .unwrap_or_default();
        let moods = ["Upbeat", "Playful", "Electronic", "Groove"];
        let mut ids = std::collections::HashSet::new();
        for track in &catalogue.sounds {
            assert!(ids.insert(track.id.clone()), "{} twice", track.id);
            assert!(
                !builtin.contains(&track.id),
                "{} is a built-in id",
                track.id
            );
            assert!(moods.contains(&track.category.as_str()), "{}", track.id);
            assert!(!carries(track), "{} would be carried", track.id);
            assert!(!track.name.trim().is_empty(), "{} has no name", track.id);
            assert!(
                track.duration > 0.0 && track.bytes > 0,
                "{} has no length",
                track.id
            );
            assert_eq!(track.bars.len(), BARS, "{} draws its card", track.id);
            assert!(
                !track.urls.is_empty(),
                "{} has nowhere to come from",
                track.id
            );
            for url in &track.urls {
                assert!(
                    url.starts_with("https://raw.githubusercontent.com/0lhi/FreePD/")
                        || url.starts_with(
                            "https://raw.githubusercontent.com/SoundSafari/CC0-1.0-Music/main/freepd.com/"
                        ),
                    "{}: {url}",
                    track.id
                );
            }
            assert_eq!(offered(&track.id).as_ref(), Some(track));
        }
        for mood in moods {
            assert!(
                catalogue.sounds.iter().any(|track| track.category == mood),
                "no track is {mood}"
            );
        }
        let text = String::from_utf8_lossy(MUSIC_MANIFEST).to_ascii_lowercase();
        for host in ["jub0t", "concatapp", "standalones.org", "api.github.com"] {
            assert!(!text.contains(host), "the music list names {host}");
        }
    }

    /// A sound with addresses of its own is fetched from them even with
    /// Concat's sounds off - only `https`, a plain `http` address not
    /// offered at all - and one that cannot be reached fails with why,
    /// leaving nothing half-written in the cache.
    #[test]
    fn a_track_is_fetched_from_its_own_addresses_and_leaves_nothing_when_missed() {
        let plain = Listed {
            id: "plain".into(),
            name: "Plain".into(),
            file: "plain.mp3".into(),
            license: "CC0-1.0".into(),
            sha256: "a".repeat(64),
            urls: vec!["http://example.com/plain.mp3".into()],
            ..Listed::default()
        };
        assert!(!plain.is_offered(), "http is not offered");
        let track = Listed {
            urls: vec!["https://127.0.0.1:9/track.mp3".into()],
            ..plain
        };
        assert!(track.is_offered());
        let dir = scratch("track");
        let dirs = AppDirs::under(&dir);
        let cancel = std::sync::atomic::AtomicBool::new(false);
        match fetch_sound(&dirs, &track, &cancel, &mut |_, _| {}) {
            Err(Halt::Failed(error)) => assert_ne!(error, OFFLINE, "its own address was tried"),
            other => panic!("nothing answers there: {other:?}"),
        }
        let left: Vec<_> = std::fs::read_dir(cache_dir(&dirs))
            .map(|entries| entries.flatten().map(|entry| entry.file_name()).collect())
            .unwrap_or_default();
        assert!(left.is_empty(), "{left:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An index that names a file outside the folder is not believed.
    #[test]
    fn an_index_cannot_point_out_of_the_folder() {
        let dir = scratch("escape");
        std::fs::write(
            dir.join("library.json"),
            br#"{"sounds":[{"id":"x","name":"x","file":"../x.wav","duration":1}]}"#,
        )
        .unwrap();
        assert!(Library::at(dir.clone()).sounds.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
