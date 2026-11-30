// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah

//! Text-to-speech: text in, a narration WAV in the project folder out.
//!
//! Three families of voice, one front. **Chatterbox Turbo**, on the
//! desktop, reads in the voice of a recording - a stock one Concat carries,
//! or the sound of whatever clip is selected, the narrator's own voice from
//! footage already in the project - closer to a studio voice, at a
//! gigabyte and a wait. It runs through ONNX Runtime ([`crate::chatterbox`]).
//! **The Vietnamese voices**, Piper's and Mimic 3's, on Apple silicon and
//! Linux, are small VITS networks read through sherpa-onnx ([`crate::vits`]),
//! each with one voice of its own; their text is written out in words
//! first ([`crate::vi_text`]), since espeak-ng says "199k" as nobody would.
//! **The phone's voice**, on Android, is the phone's own text-to-speech
//! engine - Google's, or whichever the phone has - with nothing to
//! download: the platform crate hands it over through [`set_system_voice`].
//!
//! Three pieces:
//!
//! 1. **Models.** Chatterbox's files and the Vietnamese archives are
//!    downloaded on demand into `<app data>/tts-models/<id>/`, streamed to
//!    a `.part` and renamed, so a torn download never looks usable. The
//!    phone's voice is the phone's.
//! 2. **Voices.** One table per family, below. A voice id says which
//!    family it belongs to, and the sheet shows the voices of the model it
//!    has chosen.
//! 3. **Synthesis.** A model loads once and is cached until the model
//!    changes or is deleted; each request writes a WAV into the project's
//!    `audio/` folder (not `cache/` - cache is regenerable, narration the
//!    user placed on the timeline is not) and returns its path for the
//!    caller to import like any other media file.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock};

use concat_core::Halt;
use concat_host::{AppDirs, SingleFlight, projects};
use serde::{Deserialize, Serialize};

use crate::{DownloadProgress, JobStage};

/// Which voice engine a model is, and so which voices it reads with.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Family {
    /// Resemble's Chatterbox Turbo: a voice is a reference recording.
    #[default]
    Chatterbox,
    /// The phone's own text-to-speech engine, in the phone's voice.
    System,
    /// A Vietnamese VITS network, Piper's or Mimic 3's, read through
    /// sherpa-onnx: each model has one voice of its own.
    Vits,
    /// OmniVoice, through ONNX Runtime: Mongolian in two ready-made voices
    /// of its own ([`crate::omnivoice`]).
    Omni,
    /// Chimege's voice, read on Chimege's servers with the person's token
    /// ([`crate::chimege`]): Mongolian, a voice of its own.
    Chimege,
    /// Orpheus Mongolian, a 3B language model run by llama-server with
    /// SNAC's decoder on ONNX Runtime ([`crate::orpheus`]): one voice.
    Orpheus,
}

/// The phone's voice, as a model id: there is nothing to download, and the
/// settings show it as a model like any other.
pub const SYSTEM_ID: &str = "system-voice";

/// The family a model id belongs to.
pub fn family_of(id: &str) -> Family {
    if id == SYSTEM_ID {
        Family::System
    } else if crate::vits::model(id).is_some() {
        Family::Vits
    } else if id == crate::omnivoice::MODEL_ID {
        Family::Omni
    } else if id == crate::chimege::MODEL_ID {
        Family::Chimege
    } else if id == crate::orpheus::MODEL_ID {
        Family::Orpheus
    } else {
        Family::Chatterbox
    }
}

/// The phone's text-to-speech engine, as the platform crate hands it over:
/// says `text` into a WAV at the path, at a rate where 1 is the voice's
/// own, and returns once the file is written. Android's, set at start.
pub type SystemVoice = dyn Fn(&str, &Path, f32) -> Result<(), String> + Send + Sync;

static SYSTEM_VOICE: OnceLock<Box<SystemVoice>> = OnceLock::new();

/// Hands the phone's voice over. The first call wins; later ones are
/// ignored.
pub fn set_system_voice(voice: Box<SystemVoice>) {
    let _ = SYSTEM_VOICE.set(voice);
}

/// Whether this build has a phone's voice to offer.
fn system_voice() -> Option<&'static SystemVoice> {
    SYSTEM_VOICE.get().map(Box::as_ref)
}

/// The most the phone's engine reads in one go: Android's
/// `getMaxSpeechInputLength` is 4000 characters, and a little under keeps
/// clear of how it counts. Longer text is read in pieces and joined.
const SYSTEM_PIECE: usize = 3_900;

/// One model the settings offer. Sizes are approximate, for progress bars
/// when the server declines to send a Content-Length.
struct KnownModel {
    id: &'static str,
    label: &'static str,
    /// One line for the settings row: what it is for.
    blurb: &'static str,
    approx_bytes: u64,
}

/// The models the settings panel offers: the ones this build has.
const KNOWN_MODELS: &[KnownModel] = &[
    #[cfg(feature = "chatterbox")]
    KnownModel {
        id: crate::chatterbox::BUNDLE_ID,
        label: "Studio voice",
        blurb: "The closest to a studio voice; reads in a stock voice or any sample of your own. English, slow, a gigabyte.",
        approx_bytes: crate::chatterbox::BUNDLE_BYTES,
    },
    KnownModel {
        id: SYSTEM_ID,
        label: "Phone voice",
        blurb: "Your phone's own voice: instant, in its language, with nothing to download.",
        approx_bytes: 0,
    },
    // The window says each Vietnamese voice's licence in the interface's
    // language beside it (panes/settings.rs); these lines are what the API
    // says.
    #[cfg(feature = "vits")]
    KnownModel {
        id: crate::vits::PIPER_ID,
        label: "Vietnamese · Piper",
        blurb: "Reads better. Its base voice's data is licensed for research only: for videos that sell nothing.",
        approx_bytes: crate::vits::MODELS[0].bytes,
    },
    #[cfg(feature = "vits")]
    KnownModel {
        id: crate::vits::MIMIC_ID,
        label: "Vietnamese · Mimic 3",
        blurb: "CC BY 4.0: fine for videos that sell, crediting the VAIS-1000 corpus.",
        approx_bytes: crate::vits::MODELS[1].bytes,
    },
    #[cfg(feature = "omnivoice")]
    KnownModel {
        id: crate::omnivoice::MODEL_ID,
        label: "Mongolian · OmniVoice",
        blurb: "Reads Mongolian close to a person, in a woman's or a man's voice. CC BY-NC: for videos that sell nothing.",
        approx_bytes: crate::omnivoice::BUNDLE_BYTES,
    },
    KnownModel {
        id: crate::chimege::MODEL_ID,
        label: "Mongolian · Chimege (online)",
        blurb: "A Mongolian company's voice, read on its servers: needs your Chimege token in Settings and the internet, and the text is sent to Chimege. Chimege's terms say what the sound may be used for.",
        approx_bytes: 0,
    },
    #[cfg(feature = "orpheus")]
    KnownModel {
        id: crate::orpheus::MODEL_ID,
        label: "Mongolian · Orpheus (Bataa)",
        blurb: "The clearest Mongolian voice tried, a man's, on this machine. Its author licenses it Apache-2.0 but trained it on speech made with ElevenLabs: check before using it to sell.",
        approx_bytes: crate::orpheus::BUNDLE_BYTES,
    },
];

/// Chatterbox's voices. The model has no speakers of its own: its stock
/// voices are recordings Concat carries (`voices/`, all LibriVox readings
/// their readers dedicated to the public domain), and the last is a
/// recording of the caller's choosing.
///
/// A name's prefix is what the voice list says under it, as
/// `speech::voice_label` reads it: the accent (`a` American, `b` British)
/// and the gender (`f`, `m`). `x` is no accent, for a reader whose accent
/// no source states. 2000 was Bria until November 2026, and stays the
/// default.
pub const CHATTERBOX_VOICES: &[(i32, &str, Option<&str>)] = &[
    (2000, "af_elizabeth", Some("elizabeth-klett.flac")),
    (2001, "am_mark", Some("mark-f-smith.flac")),
    (2002, "bf_ruth", Some("ruth-golding.flac")),
    (2003, "xm_bob", Some("bob-neufeld.flac")),
    (CHATTERBOX_CLONE, "chatterbox_clone", None),
];

/// A recording of the caller's choosing, read by Chatterbox.
pub const CHATTERBOX_CLONE: i32 = 2099;

/// The phone's voice: whichever its engine is set to.
pub const SYSTEM_VOICES: &[(i32, &str)] = &[(3000, "system_default")];

/// The Vietnamese voices, one per model, in a range of their own: the voice
/// id, its name, and the one model that reads with it. A name's prefix is
/// read as Chatterbox's are: `v` Vietnamese, `f` a woman.
pub const VITS_VOICES: &[(i32, &str, &str)] = &[
    (3100, "vf_piper", crate::vits::PIPER_ID),
    (3101, "vf_mimic3", crate::vits::MIMIC_ID),
];

/// The model that reads with a Vietnamese voice; `None` for any other.
pub fn vits_model_of(voice: i32) -> Option<&'static str> {
    VITS_VOICES
        .iter()
        .find(|(id, _, _)| *id == voice)
        .map(|(_, _, model)| *model)
}

/// The one model a voice of a model's own reads with - a Vietnamese
/// voice's, an OmniVoice voice's - and `None` for a voice every model of
/// its family reads with.
pub fn own_model_of(voice: i32) -> Option<&'static str> {
    vits_model_of(voice)
        .or_else(|| crate::omnivoice::preset(voice).map(|_| crate::omnivoice::MODEL_ID))
        .or_else(|| crate::chimege::voice_of(voice).map(|_| crate::chimege::MODEL_ID))
        .or_else(|| crate::orpheus::voice_of(voice).map(|_| crate::orpheus::MODEL_ID))
}

/// Whether this build offers Orpheus's Mongolian voice: on Apple-silicon
/// Macs and Linux.
pub fn offers_orpheus() -> bool {
    KNOWN_MODELS
        .iter()
        .any(|model| family_of(model.id) == Family::Orpheus)
}

/// Whether this build offers a Mongolian voice: OmniVoice's, on
/// Apple-silicon Macs and Linux.
pub fn offers_mongolian() -> bool {
    KNOWN_MODELS
        .iter()
        .any(|model| family_of(model.id) == Family::Omni)
}

/// Whether this build offers a Vietnamese voice to download: Piper's and
/// Mimic 3's are on Apple-silicon Macs and Linux only.
pub fn offers_vietnamese() -> bool {
    KNOWN_MODELS
        .iter()
        .any(|model| family_of(model.id) == Family::Vits)
}

/// The quickest pace a voice is asked to read at, 1 being its own: a
/// request for more is read at this.
pub const FASTEST: f32 = 2.0;

/// The voice a sheet opens on when nobody has chosen one, as a model and
/// one of its voices: in a Vietnamese interface (`locale` "vi", or "vi-VN"
/// and the like), a Vietnamese voice that is downloaded - Piper first,
/// which reads far more clearly (about 15% of words misheard against
/// Mimic 3's 41%), then Mimic 3, whose licence suits a video that sells:
/// the person chose clarity, and the sheet names each voice's licence.
/// `None` everywhere
/// else, which keeps the default there was before: the first model on disk
/// and its family's own voice.
pub fn vietnamese_default<'a>(locale: &str, downloaded: &[&'a str]) -> Option<(&'a str, i32)> {
    let language = locale.split(['-', '_']).next().unwrap_or_default();
    if !language.eq_ignore_ascii_case("vi") {
        return None;
    }
    [crate::vits::PIPER_ID, crate::vits::MIMIC_ID]
        .into_iter()
        .find_map(|wanted| downloaded.iter().find(|id| **id == wanted).copied())
        .and_then(|model| {
            VITS_VOICES
                .iter()
                .find(|(_, _, owner)| *owner == model)
                .map(|(voice, _, _)| (model, *voice))
        })
}

/// The text a model is handed: a Vietnamese voice's written out in words
/// by [`crate::vi_text::normalize`], since espeak-ng reads "199k" and
/// "50%" as nobody would; every other model's as it was typed.
pub fn read_as<'a>(model_id: &str, text: &'a str) -> Cow<'a, str> {
    match crate::vits::model(model_id) {
        Some(model) if model.language == "vi" => Cow::Owned(crate::vi_text::normalize(text)),
        // OmniVoice's Mongolian; Orpheus writes its numbers out itself.
        _ if model_id == crate::omnivoice::MODEL_ID => Cow::Owned(crate::mn_text::normalize(text)),
        _ => Cow::Borrowed(text),
    }
}

/// The stock recordings Concat carries, by file name.
#[cfg(feature = "chatterbox")]
const RECORDINGS: &[(&str, &[u8])] = &[
    (
        "elizabeth-klett.flac",
        include_bytes!("../voices/elizabeth-klett.flac"),
    ),
    (
        "mark-f-smith.flac",
        include_bytes!("../voices/mark-f-smith.flac"),
    ),
    (
        "ruth-golding.flac",
        include_bytes!("../voices/ruth-golding.flac"),
    ),
    (
        "bob-neufeld.flac",
        include_bytes!("../voices/bob-neufeld.flac"),
    ),
];

/// Whether a voice is a recording of the caller's choosing.
pub fn is_clone(voice: i32) -> bool {
    voice == CHATTERBOX_CLONE
}

/// Chatterbox reads the voice from this many seconds of a recording at
/// most; more costs time and adds nothing.
pub const REFERENCE_SECONDS: f64 = 10.0;

/// Which family a voice id belongs to.
pub fn voice_family(voice: i32) -> Option<Family> {
    if CHATTERBOX_VOICES.iter().any(|(id, _, _)| *id == voice) {
        Some(Family::Chatterbox)
    } else if SYSTEM_VOICES.iter().any(|(id, _)| *id == voice) {
        Some(Family::System)
    } else if vits_model_of(voice).is_some() {
        Some(Family::Vits)
    } else if crate::omnivoice::preset(voice).is_some() {
        Some(Family::Omni)
    } else if crate::chimege::voice_of(voice).is_some() {
        Some(Family::Chimege)
    } else if crate::orpheus::voice_of(voice).is_some() {
        Some(Family::Orpheus)
    } else {
        None
    }
}

/// The name of a voice, in either family.
fn voice_name(voice: i32) -> Option<&'static str> {
    CHATTERBOX_VOICES
        .iter()
        .find(|(id, _, _)| *id == voice)
        .map(|(_, name, _)| *name)
        .or_else(|| {
            SYSTEM_VOICES
                .iter()
                .find(|(id, _)| *id == voice)
                .map(|(_, name)| *name)
        })
        .or_else(|| {
            VITS_VOICES
                .iter()
                .find(|(id, _, _)| *id == voice)
                .map(|(_, name, _)| *name)
        })
        .or_else(|| crate::omnivoice::preset(voice).map(|preset| preset.name))
        .or_else(|| {
            crate::chimege::VOICES
                .iter()
                .chain(crate::orpheus::VOICES)
                .find(|(id, _, _)| *id == voice)
                .map(|(_, name, _)| *name)
        })
}

fn known(id: &str) -> Option<&'static KnownModel> {
    KNOWN_MODELS.iter().find(|model| model.id == id)
}

/// Where downloaded models live: `<app data>/tts-models/<id>/`.
fn models_dir(dirs: &AppDirs) -> Result<PathBuf, String> {
    let dir = dirs.data.join("tts-models");
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("could not create {}: {error}", dir.display()))?;
    Ok(dir)
}

fn model_dir(dirs: &AppDirs, id: &str) -> Result<PathBuf, String> {
    // Ids come from our own table; anything else is a bug, not input.
    known(id).ok_or_else(|| format!("unknown model {id:?}"))?;
    Ok(models_dir(dirs)?.join(id))
}

/// Whether a model is ready to read with: every one of Chatterbox's files
/// in place, a Vietnamese archive unpacked whole, or a phone with a voice
/// to offer.
fn model_downloaded(dirs: &AppDirs, id: &str) -> bool {
    match family_of(id) {
        Family::System => system_voice().is_some(),
        Family::Vits => model_dir(dirs, id).is_ok_and(|dir| crate::vits::installed(&dir, id)),
        Family::Omni => model_dir(dirs, id).is_ok_and(|dir| crate::omnivoice::installed(&dir)),
        // Nothing to download: ready once a token is set.
        Family::Chimege => crate::chimege::has_token(),
        // The folder, and a llama-server to run it.
        Family::Orpheus => {
            model_dir(dirs, id).is_ok_and(|dir| crate::orpheus::installed(&dir))
                && crate::orpheus::server_program().is_some()
        }
        #[cfg(feature = "chatterbox")]
        Family::Chatterbox => {
            model_dir(dirs, id).is_ok_and(|dir| crate::chatterbox::installed(&dir))
        }
        #[cfg(not(feature = "chatterbox"))]
        Family::Chatterbox => {
            let _ = dirs;
            false
        }
    }
}

/// Whether this build offers a model at all: the phone's voice only where
/// a phone handed one over.
fn offered(id: &str) -> bool {
    family_of(id) != Family::System || system_voice().is_some()
}

/// One model, as the settings panel shows it.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ModelStatus {
    /// The model id.
    pub id: String,
    /// Which family, and so which voices it reads with.
    pub family: Family,
    /// Display name.
    pub label: String,
    /// One line on what it is for.
    pub blurb: String,
    /// Approximate download size in bytes, for display; 0 for the phone's
    /// voice, which downloads nothing.
    pub size_bytes: u64,
    /// Whether it is ready to read with.
    pub downloaded: bool,
}

/// One speaker.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct VoiceInfo {
    /// The voice id, what synthesis wants back: one of
    /// [`CHATTERBOX_VOICES`], [`SYSTEM_VOICES`] or [`VITS_VOICES`].
    pub id: i32,
    /// The voice's name, `af_elizabeth`, `system_default` or `vf_piper`.
    pub name: String,
    /// The family whose models read with this voice.
    pub family: Family,
    /// The one model that reads with this voice, for a family whose models
    /// each have their own (the Vietnamese voices); `None` where every
    /// model of the family reads with it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// A picture of the voice, as a path to an image file, for the voice
    /// picker's avatar: none of the stock voices has one, and the picker
    /// draws a letter in a colour instead. For a voice someone adds later
    /// with a picture of their own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
}

/// A recording to read in the voice of: the clip the sheet was given.
#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Reference {
    /// The media file.
    pub path: String,
    /// Seconds into the file the voice is heard from.
    #[serde(default)]
    pub start: f64,
}

/// What the settings panel and the speech dialog show.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TtsStatus {
    /// Where models are stored, so the settings panel can say so.
    pub models_dir: String,
    /// Every model the panel offers.
    pub models: Vec<ModelStatus>,
    /// Every speaker on offer.
    pub voices: Vec<VoiceInfo>,
}

/// What to say, and where the file goes.
#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SpeakRequest {
    /// Which model to use, e.g. "chatterbox-turbo-q8".
    pub model_id: String,
    /// The voice, from the voices table; it must belong to the model's
    /// family.
    pub voice: i32,
    /// For [`CHATTERBOX_CLONE`]: the recording to read in the voice of.
    #[serde(default)]
    pub reference: Option<Reference>,
    /// What to say.
    pub text: String,
    /// Speaking rate; 1.0 is the voice's natural pace. The phone's voice
    /// honours it; Chatterbox reads at its own.
    pub speed: f32,
    /// The project folder the WAV should land in.
    pub project: String,
}

/// What synthesis produced.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SpeakResult {
    /// Absolute path of the written WAV, ready for the media import path.
    pub path: String,
    /// Seconds of audio, so the caller can say something useful.
    pub duration: f64,
}

/// A loaded engine: Chatterbox, or a Vietnamese voice. With neither in the
/// build there is nothing to load, and no value of it.
#[cfg_attr(
    not(any(
        feature = "chatterbox",
        feature = "vits",
        feature = "omnivoice",
        feature = "orpheus"
    )),
    allow(dead_code)
)]
enum Loaded {
    #[cfg(feature = "chatterbox")]
    Chatterbox(Box<crate::chatterbox::Engine>),
    #[cfg(feature = "vits")]
    Vits(Box<crate::vits::Engine>),
    #[cfg(feature = "omnivoice")]
    Omni(Box<crate::omnivoice::Engine>),
    #[cfg(feature = "orpheus")]
    Orpheus(Box<crate::orpheus::Engine>),
}

/// The engine loaded for the last read, and which model it is.
#[cfg_attr(
    not(any(
        feature = "chatterbox",
        feature = "vits",
        feature = "omnivoice",
        feature = "orpheus"
    )),
    allow(dead_code)
)]
struct CachedEngine {
    model_id: String,
    tts: Loaded,
}

/// Why a read failed: the runtime failed running one of the networks, or
/// something else did - the text, the recording - or it did not fail at
/// all, having been told to stop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadError {
    /// The runtime failed running a network.
    Runtime(String),
    /// Any other failure.
    Other(String),
    /// The read was told to stop.
    Cancelled,
}

impl From<String> for ReadError {
    fn from(message: String) -> Self {
        ReadError::Other(message)
    }
}

impl From<&str> for ReadError {
    fn from(message: &str) -> Self {
        ReadError::Other(message.to_owned())
    }
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReadError::Runtime(message) | ReadError::Other(message) => f.write_str(message),
            ReadError::Cancelled => f.write_str("cancelled"),
        }
    }
}

/// A read's end as a job's: a cancel is a cancel, and either kind of
/// failure a failure in its own words.
impl From<ReadError> for Halt {
    fn from(error: ReadError) -> Halt {
        match error {
            ReadError::Runtime(message) | ReadError::Other(message) => Halt::Failed(message),
            ReadError::Cancelled => Halt::Cancelled,
        }
    }
}

/// The one synthesis and the one download that can run at a time, plus the
/// loaded engine.
///
/// The engine is cached because loading means parsing a gigabyte of
/// networks; doing that per read would make the feature feel broken. The
/// mutex is held for the whole synthesis, which is what lets
/// [`Speech::delete_model`] use `try_lock` to refuse deleting a model
/// mid-use instead of yanking mapped files out from under the session.
pub struct Speech {
    gate: Arc<SingleFlight>,
    downloads: Arc<SingleFlight>,
    engine: Mutex<Option<CachedEngine>>,
}

impl Default for Speech {
    fn default() -> Self {
        Self::new()
    }
}

impl Speech {
    /// An idle speech engine, loading nothing until asked to speak.
    pub fn new() -> Self {
        Self {
            gate: Arc::new(SingleFlight::new()),
            downloads: Arc::new(SingleFlight::new()),
            engine: Mutex::new(None),
        }
    }

    /// Models and voices, for the settings panel and the speech dialog.
    pub fn status(dirs: &AppDirs) -> Result<TtsStatus, String> {
        let dir = models_dir(dirs)?;
        Ok(TtsStatus {
            models_dir: dir.to_string_lossy().into_owned(),
            models: KNOWN_MODELS
                .iter()
                .filter(|model| offered(model.id))
                .map(|model| ModelStatus {
                    id: model.id.to_owned(),
                    family: family_of(model.id),
                    label: model.label.to_owned(),
                    blurb: model.blurb.to_owned(),
                    size_bytes: model.approx_bytes,
                    downloaded: model_downloaded(dirs, model.id),
                })
                .collect(),
            voices: CHATTERBOX_VOICES
                .iter()
                .filter(|_| {
                    KNOWN_MODELS
                        .iter()
                        .any(|model| family_of(model.id) == Family::Chatterbox)
                })
                .map(|(id, name, _)| VoiceInfo {
                    id: *id,
                    name: (*name).to_owned(),
                    family: Family::Chatterbox,
                    model: None,
                    avatar: None,
                })
                .chain(
                    SYSTEM_VOICES
                        .iter()
                        .filter(|_| offered(SYSTEM_ID))
                        .map(|(id, name)| VoiceInfo {
                            id: *id,
                            name: (*name).to_owned(),
                            family: Family::System,
                            model: None,
                            avatar: None,
                        }),
                )
                .chain(
                    VITS_VOICES
                        .iter()
                        .filter(|(_, _, model)| known(model).is_some())
                        .map(|(id, name, model)| VoiceInfo {
                            id: *id,
                            name: (*name).to_owned(),
                            family: Family::Vits,
                            model: Some((*model).to_owned()),
                            avatar: None,
                        }),
                )
                .chain(
                    crate::omnivoice::PRESETS
                        .iter()
                        .filter(|_| known(crate::omnivoice::MODEL_ID).is_some())
                        .map(|preset| VoiceInfo {
                            id: preset.voice,
                            name: preset.name.to_owned(),
                            family: Family::Omni,
                            model: Some(crate::omnivoice::MODEL_ID.to_owned()),
                            avatar: None,
                        }),
                )
                .chain(
                    crate::chimege::VOICES
                        .iter()
                        .map(|(id, name, _)| VoiceInfo {
                            id: *id,
                            name: (*name).to_owned(),
                            family: Family::Chimege,
                            model: Some(crate::chimege::MODEL_ID.to_owned()),
                            avatar: None,
                        }),
                )
                .chain(
                    crate::orpheus::VOICES
                        .iter()
                        .filter(|_| known(crate::orpheus::MODEL_ID).is_some())
                        .map(|(id, name, _)| VoiceInfo {
                            id: *id,
                            name: (*name).to_owned(),
                            family: Family::Orpheus,
                            model: Some(crate::orpheus::MODEL_ID.to_owned()),
                            avatar: None,
                        }),
                )
                .collect(),
        })
    }

    /// Downloads model `id` from its publisher. Blocks for the whole
    /// download: run it on its own thread. The phone's voice has nothing
    /// to download.
    pub fn download_model(
        &self,
        dirs: &AppDirs,
        id: &str,
        progress: impl FnMut(DownloadProgress),
    ) -> Result<(), Halt> {
        let job = self.downloads.begin("voice model download")?;
        Self::fetch_model_dir(dirs, id, job.cancel_flag(), progress)
    }

    /// [`Speech::download_model`], stopped by `stop` as well: a flag the
    /// caller made for this download alone and keeps - an API's job's own,
    /// which a server stopping raises - and which [`Speech::cancel_download`]
    /// raises too while the download holds the slot. One raised before it
    /// holds the slot ends it there, with nothing fetched and nobody's
    /// download refused on its account. Stopped part-way, it leaves what a
    /// cancel in Settings leaves: a `.part` for the next download of the
    /// model to take up from, and nothing that could be taken for a model.
    pub fn download_model_stopped_by(
        &self,
        dirs: &AppDirs,
        id: &str,
        stop: Arc<std::sync::atomic::AtomicBool>,
        progress: impl FnMut(DownloadProgress),
    ) -> Result<(), Halt> {
        if stop.load(Ordering::Relaxed) {
            return Err(Halt::Cancelled);
        }
        let job = self.downloads.begin_with("voice model download", stop)?;
        // Raised between the look above and the claim.
        if job.cancelled() {
            return Err(Halt::Cancelled);
        }
        Self::fetch_model_dir(dirs, id, job.cancel_flag(), progress)
    }

    /// The download itself, the slot held and stopped by `cancel`.
    fn fetch_model_dir(
        dirs: &AppDirs,
        id: &str,
        cancel: &std::sync::atomic::AtomicBool,
        mut progress: impl FnMut(DownloadProgress),
    ) -> Result<(), Halt> {
        let destination = model_dir(dirs, id)?;
        match family_of(id) {
            Family::System => Ok(()),
            #[cfg(feature = "chatterbox")]
            Family::Chatterbox => crate::chatterbox::download(&destination, cancel, &mut progress),
            #[cfg(not(feature = "chatterbox"))]
            Family::Chatterbox => {
                let _ = (destination, cancel, &mut progress);
                Err("The studio voice is not part of this build".into())
            }
            #[cfg(feature = "vits")]
            Family::Vits => crate::vits::download(&destination, id, cancel, &mut progress),
            #[cfg(not(feature = "vits"))]
            Family::Vits => {
                let _ = (destination, cancel, &mut progress);
                Err("The Vietnamese voices are not part of this build".into())
            }
            Family::Omni => crate::omnivoice::download(&destination),
            Family::Chimege => {
                let _ = (destination, cancel, &mut progress);
                Err(Halt::Failed(
                    "Chimege has nothing to download: paste your token from console.chimege.com in Settings > Speech"
                        .to_owned(),
                ))
            }
            Family::Orpheus => crate::orpheus::download(&destination),
        }
    }

    /// What model `id` is called as a file, and every address a download
    /// of it tries, in order; see [`crate::Transcriber::model_sources`].
    /// A Vietnamese voice is one archive; `None` for the rest: Chatterbox
    /// is several files rather than one, and the phone's voice is no file
    /// at all.
    pub fn model_sources(id: &str) -> Option<(String, Vec<String>)> {
        let _ = known(id)?;
        let model = crate::vits::model(id)?;
        let file = crate::vits::archive(id);
        let sources = concat_host::models::sources(&file, model.upstream);
        Some((file, sources))
    }

    /// Asks the running download to stop. Idle is a harmless no-op.
    pub fn cancel_download(&self) {
        self.downloads.cancel();
    }

    /// Removes a downloaded model folder, unless the engine is speaking from
    /// it. The phone's voice is the phone's, and is not Concat's to remove.
    pub fn delete_model(&self, dirs: &AppDirs, id: &str) -> Result<(), String> {
        if family_of(id) == Family::System {
            return Err("the phone's voice is part of the phone".to_owned());
        }
        if family_of(id) == Family::Chimege {
            return Err(
                "Chimege keeps nothing on this machine: clear the token in Settings > Speech"
                    .to_owned(),
            );
        }
        let dir = model_dir(dirs, id)?;
        let mut engine = self
            .engine
            .try_lock()
            .map_err(|_| "speech is being generated - wait for it or cancel it first".to_owned())?;
        if engine.as_ref().is_some_and(|cached| cached.model_id == id) {
            *engine = None;
        }
        std::fs::remove_dir_all(&dir)
            .map_err(|error| format!("could not remove {}: {error}", dir.display()))
    }

    /// The model still loaded from the last read, which the next read
    /// with it does not load again. None while a read holds it.
    pub fn loaded_model(&self) -> Option<String> {
        let engine = self.engine.try_lock().ok()?;
        engine.as_ref().map(|cached| cached.model_id.clone())
    }

    /// Synthesizes one narration clip into `<project>/audio/`. Blocks for
    /// the whole synthesis: run it on its own thread. `progress` is told
    /// each stage as it begins, and in the reading itself how far it is:
    /// Chatterbox's as it writes, the phone's as each piece is done.
    pub fn speak(
        &self,
        dirs: &AppDirs,
        request: &SpeakRequest,
        progress: impl FnMut(JobStage) + Send + 'static,
    ) -> Result<SpeakResult, Halt> {
        let job = self.gate.begin("speech generation")?;
        self.synthesize(dirs, request, job.cancel_handle(), progress)
    }

    /// Holds the voice for a reading of several lines, each read with
    /// [`Lease::speak`]; see [`Lease`]. Refused, as a read is, while
    /// another read or reading holds it.
    pub fn lease(self: &Arc<Self>) -> Result<Lease, String> {
        Ok(Lease {
            speech: Arc::clone(self),
            job: self.gate.begin("speech generation")?,
        })
    }

    /// [`Speech::speak`]'s synthesis, with the voice already held: `cancel`
    /// is the hold's stop flag.
    fn synthesize(
        &self,
        dirs: &AppDirs,
        request: &SpeakRequest,
        cancel: Arc<std::sync::atomic::AtomicBool>,
        mut progress: impl FnMut(JobStage) + Send + 'static,
    ) -> Result<SpeakResult, Halt> {
        let started = std::time::Instant::now();

        let text = request.text.trim();
        if text.is_empty() {
            return Err("nothing to say: the text is empty".into());
        }
        let family = family_of(&request.model_id);
        log::info!(
            "tts: {} reading {} characters with voice {} ({}), speed {:.2}{}",
            request.model_id,
            text.chars().count(),
            request.voice,
            voice_name(request.voice).unwrap_or("?"),
            request.speed,
            request
                .reference
                .as_ref()
                .map(|reference| format!(
                    ", voice from {} at {:.1}s",
                    reference.path, reference.start
                ))
                .unwrap_or_default()
        );
        match voice_family(request.voice) {
            // A Vietnamese voice, or an OmniVoice one, is its own model's
            // alone.
            Some(owner)
                if owner == family
                    && own_model_of(request.voice)
                        .is_some_and(|own| own != request.model_id.as_str()) =>
            {
                return Err(format!(
                    "voice {} does not belong to {}",
                    request.voice, request.model_id
                )
                .into());
            }
            Some(owner) if owner == family => {}
            Some(_) => {
                return Err(format!(
                    "voice {} does not belong to {}",
                    request.voice, request.model_id
                )
                .into());
            }
            None => return Err(format!("unknown voice {}", request.voice).into()),
        }
        let speed = if request.speed.is_finite() {
            request.speed.clamp(0.5, FASTEST)
        } else {
            1.0
        };

        let dir = model_dir(dirs, &request.model_id)?;
        if family == Family::Chimege && !crate::chimege::has_token() {
            return Err(
                "Chimege needs your token: paste it from console.chimege.com in Settings > Speech"
                    .into(),
            );
        }
        if !model_downloaded(dirs, &request.model_id) {
            return Err(format!(
                "model {} is not downloaded - see Settings > Speech",
                request.model_id
            )
            .into());
        }

        // The WAV goes in the project so it travels (and dies) with it - and
        // in `audio/`, not `cache/`, because a clip on the timeline points at
        // it: cache is for things that can be regenerated.
        let root = Path::new(&request.project);
        if !projects::is_project(root) {
            return Err(format!("{} is not a project folder", request.project).into());
        }
        let out_dir = root.join("audio");
        std::fs::create_dir_all(&out_dir)
            .map_err(|error| format!("could not create {}: {error}", out_dir.display()))?;

        // Wall-clock millis plus process id: unique enough for files created
        // by one human clicking a button, and stable for the media bin name.
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_millis())
            .unwrap_or(0);
        let voice_name = voice_name(request.voice).unwrap_or("voice");
        let file = out_dir.join(format!("speech-{voice_name}-{stamp}.wav"));

        if family == Family::Vits {
            return self.read_vits(request, &dir, speed, &file, cancel, progress, started);
        }

        if family == Family::Omni {
            return self.read_omni(request, &dir, speed, &file, cancel, progress, started);
        }

        if family == Family::Orpheus {
            return self.read_orpheus(request, &dir, &file, cancel, progress, started);
        }

        if family == Family::Chimege {
            progress(JobStage::Working {
                done: 0.0,
                next: 0.2,
            });
            let (samples, rate) =
                crate::chimege::speak(text, request.voice, speed, &cancel, &mut |done| {
                    progress(JobStage::Working {
                        done,
                        next: (done + 0.2).min(1.0),
                    });
                })
                .map_err(Halt::from)?;
            if samples.is_empty() {
                return Err("Chimege sent no sound for this text".into());
            }
            std::fs::write(&file, wav_bytes(&samples, rate))
                .map_err(|error| format!("could not write {}: {error}", file.display()))?;
            let duration = samples.len() as f64 / f64::from(rate);
            log::info!(
                "tts: wrote {} ({duration:.2}s at {rate} Hz) in {:.1}s",
                file.display(),
                started.elapsed().as_secs_f32()
            );
            return Ok(SpeakResult {
                path: file.to_string_lossy().into_owned(),
                duration,
            });
        }

        if family == Family::System {
            let voice = system_voice().ok_or("this device has no voice of its own")?;
            let duration = speak_on_the_phone(voice, text, speed, &file, &cancel, &mut progress)?;
            log::info!(
                "tts: wrote {} ({duration:.2}s) in {:.1}s",
                file.display(),
                started.elapsed().as_secs_f32()
            );
            return Ok(SpeakResult {
                path: file.to_string_lossy().into_owned(),
                duration,
            });
        }

        #[cfg(not(feature = "chatterbox"))]
        {
            let _ = (dir, speed, cancel, &mut progress);
            Err("The studio voice is not part of this build".into())
        }
        #[cfg(feature = "chatterbox")]
        {
            let _ = speed;
            let mut engine = self
                .engine
                .lock()
                .map_err(|_| "speech state poisoned".to_owned())?;
            let stale = engine
                .as_ref()
                .is_none_or(|cached| cached.model_id != request.model_id);
            if stale {
                // Load before overwriting: a failed load keeps the old engine.
                progress(JobStage::Loading);
                let loading = std::time::Instant::now();
                log::info!("tts: loading {} from {}", request.model_id, dir.display());
                let tts = Box::new(crate::chatterbox::Engine::load(&dir)?);
                log::info!(
                    "tts: {} loaded in {:.1}s",
                    request.model_id,
                    loading.elapsed().as_secs_f32()
                );
                *engine = Some(CachedEngine {
                    model_id: request.model_id.clone(),
                    tts: Loaded::Chatterbox(tts),
                });
            }
            let Some(CachedEngine {
                tts: Loaded::Chatterbox(chatterbox),
                ..
            }) = engine.as_ref()
            else {
                return Err("the studio voice did not stay loaded".into());
            };

            // A named voice's recording is one Concat carries; a chosen
            // recording is the request's own.
            let recordings = if is_clone(request.voice) {
                dir.clone()
            } else {
                recordings_dir(dirs)?
            };
            progress(JobStage::Reading);
            let samples = reference_samples(&recordings, request)?;
            progress(JobStage::Working {
                done: 0.0,
                next: CHATTERBOX_STEP,
            });
            let spoken = chatterbox
                .speak(text, &samples, &cancel, &mut |done| {
                    progress(JobStage::Working {
                        done,
                        next: (done + CHATTERBOX_STEP).min(1.0),
                    });
                })
                .map_err(Halt::from);
            let spoken = spoken?;
            if spoken.is_empty() {
                return Err("the engine produced no audio for this text".into());
            }
            let rate = crate::chatterbox::SAMPLE_RATE;
            std::fs::write(&file, wav_bytes(&spoken, rate))
                .map_err(|error| format!("could not write {}: {error}", file.display()))?;
            let duration = spoken.len() as f64 / f64::from(rate);
            log::info!(
                "tts: wrote {} ({duration:.2}s) in {:.1}s",
                file.display(),
                started.elapsed().as_secs_f32()
            );
            Ok(SpeakResult {
                path: file.to_string_lossy().into_owned(),
                duration,
            })
        }
    }

    /// Reads `request` with a Vietnamese voice into `file`: its text
    /// written out in words first ([`read_as`]), the model loaded unless
    /// it still is, and the samples written as one WAV.
    #[cfg(feature = "vits")]
    #[allow(clippy::too_many_arguments)]
    fn read_vits(
        &self,
        request: &SpeakRequest,
        dir: &Path,
        speed: f32,
        file: &Path,
        cancel: Arc<std::sync::atomic::AtomicBool>,
        mut progress: impl FnMut(JobStage) + Send + 'static,
        started: std::time::Instant,
    ) -> Result<SpeakResult, Halt> {
        let text = read_as(&request.model_id, request.text.trim());
        if text.trim().is_empty() {
            return Err("nothing to say: the text is empty".into());
        }
        let mut engine = self
            .engine
            .lock()
            .map_err(|_| "speech state poisoned".to_owned())?;
        let stale = engine
            .as_ref()
            .is_none_or(|cached| cached.model_id != request.model_id);
        if stale {
            // Load before overwriting: a failed load keeps the old engine.
            progress(JobStage::Loading);
            let loading = std::time::Instant::now();
            log::info!("tts: loading {} from {}", request.model_id, dir.display());
            let tts = Box::new(crate::vits::Engine::load(dir, &request.model_id)?);
            log::info!(
                "tts: {} loaded in {:.1}s",
                request.model_id,
                loading.elapsed().as_secs_f32()
            );
            *engine = Some(CachedEngine {
                model_id: request.model_id.clone(),
                tts: Loaded::Vits(tts),
            });
        }
        let Some(CachedEngine {
            tts: Loaded::Vits(vits),
            ..
        }) = engine.as_ref()
        else {
            return Err("the Vietnamese voice did not stay loaded".into());
        };
        let (samples, rate) = vits
            .speak(&text, speed, cancel, move |done, next| {
                progress(JobStage::Working { done, next });
            })
            .map_err(Halt::from)?;
        if samples.is_empty() {
            return Err("the engine produced no audio for this text".into());
        }
        std::fs::write(file, wav_bytes(&samples, rate))
            .map_err(|error| format!("could not write {}: {error}", file.display()))?;
        let duration = samples.len() as f64 / f64::from(rate);
        log::info!(
            "tts: wrote {} ({duration:.2}s at {rate} Hz) in {:.1}s",
            file.display(),
            started.elapsed().as_secs_f32()
        );
        Ok(SpeakResult {
            path: file.to_string_lossy().into_owned(),
            duration,
        })
    }

    /// Without the Vietnamese voices in the build, there is none to read
    /// with.
    #[cfg(not(feature = "vits"))]
    #[allow(clippy::too_many_arguments)]
    fn read_vits(
        &self,
        _request: &SpeakRequest,
        _dir: &Path,
        _speed: f32,
        _file: &Path,
        _cancel: Arc<std::sync::atomic::AtomicBool>,
        _progress: impl FnMut(JobStage) + Send + 'static,
        _started: std::time::Instant,
    ) -> Result<SpeakResult, Halt> {
        Err("The Vietnamese voices are not part of this build".into())
    }

    /// Reads `request` with an OmniVoice voice into `file`: the model
    /// loaded unless it still is, the text read a piece at a time, and the
    /// samples written as one WAV.
    #[cfg(feature = "omnivoice")]
    #[allow(clippy::too_many_arguments)]
    fn read_omni(
        &self,
        request: &SpeakRequest,
        dir: &Path,
        speed: f32,
        file: &Path,
        cancel: Arc<std::sync::atomic::AtomicBool>,
        mut progress: impl FnMut(JobStage) + Send + 'static,
        started: std::time::Instant,
    ) -> Result<SpeakResult, Halt> {
        let preset = crate::omnivoice::preset(request.voice)
            .ok_or_else(|| format!("voice {} is not an OmniVoice voice", request.voice))?;
        let text = read_as(&request.model_id, request.text.trim());
        let text = text.trim();
        let mut engine = self
            .engine
            .lock()
            .map_err(|_| "speech state poisoned".to_owned())?;
        let stale = engine
            .as_ref()
            .is_none_or(|cached| cached.model_id != request.model_id);
        if stale {
            // Load before overwriting: a failed load keeps the old engine.
            progress(JobStage::Loading);
            let loading = std::time::Instant::now();
            log::info!("tts: loading {} from {}", request.model_id, dir.display());
            let tts = Box::new(crate::omnivoice::Engine::load(dir)?);
            log::info!(
                "tts: {} loaded in {:.1}s",
                request.model_id,
                loading.elapsed().as_secs_f32()
            );
            *engine = Some(CachedEngine {
                model_id: request.model_id.clone(),
                tts: Loaded::Omni(tts),
            });
        }
        let Some(CachedEngine {
            tts: Loaded::Omni(omni),
            ..
        }) = engine.as_ref()
        else {
            return Err("the Mongolian voice did not stay loaded".into());
        };
        progress(JobStage::Working {
            done: 0.0,
            next: OMNI_STEP,
        });
        let samples = omni
            .speak(text, preset, speed, &cancel, &mut |done| {
                progress(JobStage::Working {
                    done,
                    next: (done + OMNI_STEP).min(1.0),
                });
            })
            .map_err(Halt::from)?;
        if samples.is_empty() {
            return Err("the engine produced no audio for this text".into());
        }
        let rate = crate::omnivoice::SAMPLE_RATE;
        std::fs::write(file, wav_bytes(&samples, rate))
            .map_err(|error| format!("could not write {}: {error}", file.display()))?;
        let duration = samples.len() as f64 / f64::from(rate);
        log::info!(
            "tts: wrote {} ({duration:.2}s at {rate} Hz) in {:.1}s",
            file.display(),
            started.elapsed().as_secs_f32()
        );
        Ok(SpeakResult {
            path: file.to_string_lossy().into_owned(),
            duration,
        })
    }

    /// Reads `request` with Orpheus into `file`: llama-server started with
    /// the model unless it still runs, the text read a sentence at a time,
    /// the samples written as one WAV. Orpheus reads at its own pace.
    #[cfg(feature = "orpheus")]
    fn read_orpheus(
        &self,
        request: &SpeakRequest,
        dir: &Path,
        file: &Path,
        cancel: Arc<std::sync::atomic::AtomicBool>,
        mut progress: impl FnMut(JobStage) + Send + 'static,
        started: std::time::Instant,
    ) -> Result<SpeakResult, Halt> {
        let text = request.text.trim();
        let mut engine = self
            .engine
            .lock()
            .map_err(|_| "speech state poisoned".to_owned())?;
        let stale = engine
            .as_ref()
            .is_none_or(|cached| cached.model_id != request.model_id);
        if stale {
            // The old engine goes first: two language models at once is
            // more memory than a laptop should be asked for.
            *engine = None;
            progress(JobStage::Loading);
            let loading = std::time::Instant::now();
            log::info!("tts: loading {} from {}", request.model_id, dir.display());
            let tts = Box::new(crate::orpheus::Engine::load(dir)?);
            log::info!(
                "tts: {} loaded in {:.1}s",
                request.model_id,
                loading.elapsed().as_secs_f32()
            );
            *engine = Some(CachedEngine {
                model_id: request.model_id.clone(),
                tts: Loaded::Orpheus(tts),
            });
        }
        let Some(CachedEngine {
            tts: Loaded::Orpheus(orpheus),
            ..
        }) = engine.as_ref()
        else {
            return Err("the Orpheus voice did not stay loaded".into());
        };
        progress(JobStage::Working {
            done: 0.0,
            next: 0.2,
        });
        let samples = orpheus
            .speak(text, request.voice, &cancel, &mut |done| {
                progress(JobStage::Working {
                    done,
                    next: (done + 0.2).min(1.0),
                });
            })
            .map_err(Halt::from)?;
        if samples.is_empty() {
            return Err("the engine produced no audio for this text".into());
        }
        let rate = crate::orpheus::SAMPLE_RATE;
        std::fs::write(file, wav_bytes(&samples, rate))
            .map_err(|error| format!("could not write {}: {error}", file.display()))?;
        let duration = samples.len() as f64 / f64::from(rate);
        log::info!(
            "tts: wrote {} ({duration:.2}s at {rate} Hz) in {:.1}s",
            file.display(),
            started.elapsed().as_secs_f32()
        );
        Ok(SpeakResult {
            path: file.to_string_lossy().into_owned(),
            duration,
        })
    }

    /// Without Orpheus in the build, there is no Orpheus voice.
    #[cfg(not(feature = "orpheus"))]
    fn read_orpheus(
        &self,
        _request: &SpeakRequest,
        _dir: &Path,
        _file: &Path,
        _cancel: Arc<std::sync::atomic::AtomicBool>,
        _progress: impl FnMut(JobStage) + Send + 'static,
        _started: std::time::Instant,
    ) -> Result<SpeakResult, Halt> {
        Err("The Orpheus voice is not part of this build".into())
    }

    /// Without OmniVoice in the build, there is no Mongolian voice.
    #[cfg(not(feature = "omnivoice"))]
    #[allow(clippy::too_many_arguments)]
    fn read_omni(
        &self,
        _request: &SpeakRequest,
        _dir: &Path,
        _speed: f32,
        _file: &Path,
        _cancel: Arc<std::sync::atomic::AtomicBool>,
        _progress: impl FnMut(JobStage) + Send + 'static,
        _started: std::time::Instant,
    ) -> Result<SpeakResult, Halt> {
        Err("The Mongolian voice is not part of this build".into())
    }

    /// Asks the running synthesis to stop.
    pub fn cancel(&self) {
        self.gate.cancel();
    }

    /// Whether a synthesis is running.
    pub fn is_busy(&self) -> bool {
        self.gate.is_busy()
    }
}

/// The voice held for a reading of several lines, every one read with
/// [`Lease::speak`], from its first line to its last and not only inside
/// each: no read of anyone else's - the window's, or a server's sharing
/// its voice - begins between two lines to fail the reading part-way. Its
/// stop flag is the reading's own ([`Lease::stop`]), raised by
/// [`Speech::cancel`] as a read's is; raised, it stops the line under way
/// and every line after it. Let go on drop.
pub struct Lease {
    speech: Arc<Speech>,
    job: concat_host::Job,
}

impl Lease {
    /// The reading's stop flag, for its caller to stop it by: a cancel that
    /// never reaches a read of anyone else's.
    pub fn stop(&self) -> Arc<std::sync::atomic::AtomicBool> {
        self.job.cancel_handle()
    }

    /// Reads `request` as [`Speech::speak`] does, in the voice held;
    /// cancelled before it begins once the reading has been stopped.
    pub fn speak(
        &self,
        dirs: &AppDirs,
        request: &SpeakRequest,
        progress: impl FnMut(JobStage) + Send + 'static,
    ) -> Result<SpeakResult, Halt> {
        if self.job.cancelled() {
            return Err(Halt::Cancelled);
        }
        self.speech
            .synthesize(dirs, request, self.job.cancel_handle(), progress)
    }
}

/// What Chatterbox listens to a voice at, and the rate of the recordings
/// Concat carries.
#[cfg_attr(not(feature = "chatterbox"), allow(dead_code))]
const REFERENCE_RATE: u32 = 24_000;

/// Where the stock recordings are: written out of the app beside the
/// models the first time one is asked for, so the decoder reads them as it
/// reads any file.
#[cfg(feature = "chatterbox")]
fn recordings_dir(dirs: &AppDirs) -> Result<PathBuf, String> {
    let dir = models_dir(dirs)?.join("voices");
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("could not create {}: {error}", dir.display()))?;
    for (name, bytes) in RECORDINGS {
        let path = dir.join(name);
        if std::fs::metadata(&path).is_ok_and(|meta| meta.len() == bytes.len() as u64) {
            continue;
        }
        std::fs::write(&path, bytes)
            .map_err(|error| format!("could not write {}: {error}", path.display()))?;
    }
    Ok(dir)
}

/// How far ahead of Chatterbox's last report its next is taken to be: it
/// reports every few tokens, so a short way.
#[cfg(feature = "chatterbox")]
const CHATTERBOX_STEP: f32 = 0.02;

/// How far one step of an OmniVoice read goes, as a share of a short
/// line: sixteen steps.
#[cfg(feature = "omnivoice")]
const OMNI_STEP: f32 = 1.0 / 16.0;

/// `text` in pieces of at most `limit` characters, each ending at a
/// sentence where one fits and at a space where none does, so the phone's
/// engine is never handed more than it reads at once.
fn pieces(text: &str, limit: usize) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text.trim();
    while rest.chars().count() > limit {
        let cut = rest
            .char_indices()
            .nth(limit)
            .map_or(rest.len(), |(index, _)| index);
        let window = &rest[..cut];
        let end = window
            .rfind(['.', '!', '?', '。', '！', '？', '\n'])
            .map(|index| index + window[index..].chars().next().map_or(1, char::len_utf8))
            .or_else(|| window.rfind(' '))
            .filter(|end| *end > 0)
            .unwrap_or(cut);
        out.push(rest[..end].trim());
        rest = rest[end..].trim_start();
    }
    if !rest.is_empty() {
        out.push(rest);
    }
    out.retain(|piece| !piece.is_empty());
    out
}

/// Reads `text` on the phone's engine into `file`, a piece at a time, and
/// joins the pieces: each is written to a file of its own, decoded at the
/// rate of the first, and the samples written as one WAV. Returns the
/// seconds written.
fn speak_on_the_phone(
    voice: &SystemVoice,
    text: &str,
    speed: f32,
    file: &Path,
    cancel: &std::sync::atomic::AtomicBool,
    progress: &mut dyn FnMut(JobStage),
) -> Result<f64, Halt> {
    let pieces = pieces(text, SYSTEM_PIECE);
    let count = pieces.len().max(1) as f32;
    let mut samples: Vec<f32> = Vec::new();
    let mut rate = 0u32;
    for (index, piece) in pieces.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err(Halt::Cancelled);
        }
        progress(JobStage::Working {
            done: index as f32 / count,
            next: (index + 1) as f32 / count,
        });
        let part = file.with_extension(format!("part{index}.wav"));
        let read = voice(piece, &part, speed).and_then(|()| {
            if rate == 0 {
                rate = concat_media::probe(&part)
                    .ok()
                    .and_then(|info| info.audio.map(|audio| audio.sample_rate))
                    .filter(|rate| *rate > 0)
                    .unwrap_or(24_000);
            }
            let options = concat_media::AudioOptions {
                rate,
                channels: 1,
                format: concat_media::SampleFormat::F32,
                ..Default::default()
            };
            concat_media::AudioDecoder::open(&part, &options)
                .and_then(|mut decoder| decoder.collect_f32())
                .map_err(|error| format!("could not read the phone's voice back: {error}"))
        });
        let _ = std::fs::remove_file(&part);
        samples.extend(read?);
    }
    if samples.is_empty() {
        return Err("the phone's voice produced no audio for this text".into());
    }
    std::fs::write(file, wav_bytes(&samples, rate))
        .map_err(|error| format!("could not write {}: {error}", file.display()))?;
    Ok(samples.len() as f64 / f64::from(rate))
}

/// Mono samples as a 16-bit PCM WAV.
pub(crate) fn wav_bytes(samples: &[f32], rate: u32) -> Vec<u8> {
    let data = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for sample in samples {
        let value = (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16;
        out.extend_from_slice(&value.to_le_bytes());
    }
    out
}

/// The recording a request reads the voice from, as mono samples at
/// [`REFERENCE_RATE`]: one of the stock recordings in `dir` for a named
/// voice, or the request's reference for a chosen one, cut to
/// [`REFERENCE_SECONDS`] from where the voice is heard.
#[cfg_attr(not(feature = "chatterbox"), allow(dead_code))]
fn reference_samples(dir: &Path, request: &SpeakRequest) -> Result<Vec<f32>, String> {
    let (path, start) = if is_clone(request.voice) {
        let reference = request.reference.as_ref().ok_or_else(|| {
            "no recording to take the voice from - pick a sample with a voice in it".to_owned()
        })?;
        (
            PathBuf::from(&reference.path),
            if reference.start.is_finite() {
                reference.start.max(0.0)
            } else {
                0.0
            },
        )
    } else {
        let file = CHATTERBOX_VOICES
            .iter()
            .find(|(id, _, _)| *id == request.voice)
            .and_then(|(_, _, file)| *file)
            .ok_or_else(|| format!("voice {} has no recording", request.voice))?;
        (dir.join(file), 0.0)
    };
    let options = concat_media::AudioOptions {
        start: (start > 0.0).then_some(start),
        duration: Some(REFERENCE_SECONDS),
        rate: REFERENCE_RATE,
        channels: 1,
        format: concat_media::SampleFormat::F32,
        ..Default::default()
    };
    let mut decoder = concat_media::AudioDecoder::open(&path, &options)
        .map_err(|error| format!("could not read the voice from {}: {error}", path.display()))?;
    let samples = decoder
        .collect_f32()
        .map_err(|error| format!("could not read the voice from {}: {error}", path.display()))?;
    // Half a second is the least a voice can be told from; under that the
    // model reads in nobody's.
    if samples.len() < REFERENCE_RATE as usize / 2 {
        return Err(format!(
            "too little sound in {} to take a voice from",
            path.display()
        ));
    }
    let peak = samples
        .iter()
        .fold(0.0f32, |peak, sample| peak.max(sample.abs()));
    log::info!(
        "tts: voice from {} at {start:.1}s: {:.1}s of sound, peak {peak:.2}",
        path.display(),
        samples.len() as f32 / REFERENCE_RATE as f32
    );
    if peak < 0.01 {
        log::warn!("tts: the voice recording is near silent - the read will be in nobody's voice");
    }
    Ok(samples)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Text longer than the phone reads at once is cut at sentences where
    /// one fits and at spaces where none does, never mid-word, and nothing
    /// is lost but the space between pieces.
    #[test]
    fn long_text_is_read_in_pieces_at_sentences() {
        assert_eq!(pieces("Hello there.", 100), ["Hello there."]);
        assert_eq!(
            pieces("One two. Three four. Five six.", 20),
            ["One two. Three four.", "Five six."]
        );
        assert_eq!(
            pieces("alpha beta gamma delta", 11),
            ["alpha beta", "gamma delta"]
        );
        assert_eq!(
            pieces("你好。再见！你好。", 4),
            ["你好。", "再见！", "你好。"]
        );
        assert_eq!(pieces("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        assert!(pieces("   ", 10).is_empty());
        let long = "Word. ".repeat(2_000);
        let cut = pieces(&long, SYSTEM_PIECE);
        assert!(
            cut.iter()
                .all(|piece| piece.chars().count() <= SYSTEM_PIECE)
        );
        assert_eq!(cut.concat().matches("Word.").count(), 2_000);
    }

    /// The phone's voice told to stop is a cancel; its engine failing on a
    /// file under a folder named `cancelled` is a failure, and says so.
    #[test]
    fn a_read_on_the_phone_tells_its_cancel_from_a_failure_that_has_the_word() {
        let dir = std::env::temp_dir().join(format!("concat-tts-halt-{}", std::process::id()));
        let file = dir.join("cancelled").join("speech.wav");
        let refuses: Box<SystemVoice> = Box::new(|_: &str, part: &Path, _: f32| {
            Err(format!("the engine could not write {}", part.display()))
        });
        let go = std::sync::atomic::AtomicBool::new(false);
        let failed = speak_on_the_phone(&refuses, "Hello there.", 1.0, &file, &go, &mut |_| {})
            .expect_err("the engine refuses");
        assert!(!failed.is_cancelled(), "{failed}");
        assert!(
            failed.failure().is_some_and(
                |message| message.contains("could not write") && message.contains("cancelled")
            ),
            "{failed}"
        );

        let never: Box<SystemVoice> =
            Box::new(|_: &str, _: &Path, _: f32| panic!("read after it was told to stop"));
        let stop = std::sync::atomic::AtomicBool::new(true);
        let stopped = speak_on_the_phone(&never, "Hello there.", 1.0, &file, &stop, &mut |_| {});
        assert_eq!(stopped, Err(Halt::Cancelled));
    }

    #[test]
    fn a_voice_belongs_to_one_family_and_a_model_says_which_it_reads_with() {
        assert_eq!(family_of("chatterbox-turbo-q8"), Family::Chatterbox);
        assert_eq!(family_of(SYSTEM_ID), Family::System);
        assert_eq!(voice_family(2000), Some(Family::Chatterbox));
        assert_eq!(voice_family(CHATTERBOX_CLONE), Some(Family::Chatterbox));
        assert_eq!(voice_family(3000), Some(Family::System));
        assert!(is_clone(CHATTERBOX_CLONE) && !is_clone(2000) && !is_clone(3000));
        assert_eq!(voice_family(3), None);
        assert_eq!(voice_family(-1), None);
        for (id, name, _) in CHATTERBOX_VOICES {
            assert_eq!(voice_name(*id), Some(*name));
            assert!(!SYSTEM_VOICES.iter().any(|(other, _)| other == id));
        }
        for (id, name) in SYSTEM_VOICES {
            assert_eq!(voice_name(*id), Some(*name));
        }
        assert_eq!(voice_name(999), None);
        for model in KNOWN_MODELS {
            assert!(known(model.id).is_some());
        }
        // The Vietnamese voices: a family of their own, one voice per
        // model, in the 3100s.
        assert_eq!(
            family_of("vits-piper-vi_VN-vais1000-medium-int8"),
            Family::Vits
        );
        assert_eq!(family_of("vits-mimic3-vi_VN-vais1000_low"), Family::Vits);
        assert_eq!(voice_family(3100), Some(Family::Vits));
        assert_eq!(voice_family(3101), Some(Family::Vits));
        assert_eq!(vits_model_of(3100), Some(crate::vits::PIPER_ID));
        assert_eq!(vits_model_of(3101), Some(crate::vits::MIMIC_ID));
        assert_eq!(vits_model_of(2000), None);
        assert_eq!(family_of(crate::orpheus::MODEL_ID), Family::Orpheus);
        assert_eq!(own_model_of(3400), Some(crate::orpheus::MODEL_ID));
        assert_eq!(voice_name(3400), Some("mm_bataa"));
        // Chimege's voice is its own model's, and OmniVoice's theirs.
        assert_eq!(family_of(crate::chimege::MODEL_ID), Family::Chimege);
        assert_eq!(voice_family(3300), Some(Family::Chimege));
        assert_eq!(own_model_of(3300), Some(crate::chimege::MODEL_ID));
        assert_eq!(voice_family(3201), Some(Family::Omni));
        assert_eq!(own_model_of(3200), Some(crate::omnivoice::MODEL_ID));
        assert_eq!(own_model_of(2000), None);
        assert_eq!(voice_name(3101), Some("vf_mimic3"));
    }

    #[test]
    fn voice_ids_are_unique_and_names_well_formed() {
        let ids: Vec<i32> = CHATTERBOX_VOICES
            .iter()
            .map(|(id, _, _)| *id)
            .chain(SYSTEM_VOICES.iter().map(|(id, _)| *id))
            .chain(VITS_VOICES.iter().map(|(id, _, _)| *id))
            .collect();
        let mut unique = ids.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), ids.len(), "{ids:?}");
        // Each family keeps to its hundred.
        assert!(
            CHATTERBOX_VOICES
                .iter()
                .all(|(id, _, _)| (2000..2100).contains(id))
        );
        assert!(
            SYSTEM_VOICES
                .iter()
                .all(|(id, _)| (3000..3100).contains(id))
        );
        assert!(
            VITS_VOICES
                .iter()
                .all(|(id, _, _)| (3100..3200).contains(id))
        );
        for (_, name, model) in VITS_VOICES {
            assert!(name.starts_with("vf_"), "{name}");
            assert!(crate::vits::model(model).is_some(), "{model}");
        }
        // One voice per Vietnamese model, and a voice for each.
        for model in crate::vits::MODELS {
            assert_eq!(
                VITS_VOICES
                    .iter()
                    .filter(|(_, _, owner)| *owner == model.id)
                    .count(),
                1,
                "{}",
                model.id
            );
        }
    }

    /// Text handed to a Vietnamese voice is written out in words first;
    /// Chatterbox and the phone's voice are handed it as it was typed.
    #[test]
    fn a_vietnamese_voice_reads_the_text_written_out_and_the_others_as_typed() {
        let typed = "Giá chỉ 199k, giảm 50%";
        let said = "Giá chỉ một trăm chín mươi chín nghìn, giảm năm mươi phần trăm";
        for model in crate::vits::MODELS {
            assert_eq!(read_as(model.id, typed), said, "{}", model.id);
        }
        assert_eq!(read_as("chatterbox-turbo-q8", typed), typed);
        assert!(matches!(
            read_as("chatterbox-turbo-q8", typed),
            Cow::Borrowed(_)
        ));
        assert_eq!(read_as(SYSTEM_ID, typed), typed);
    }

    /// In a Vietnamese interface the sheet opens on Piper when it is
    /// downloaded, else on Mimic 3, else on what it opened on before; in any
    /// other interface, on what it opened on before.
    #[test]
    fn a_vietnamese_interface_opens_on_a_vietnamese_voice() {
        let piper = crate::vits::PIPER_ID;
        let mimic = crate::vits::MIMIC_ID;
        let studio = "chatterbox-turbo-q8";
        assert_eq!(
            vietnamese_default("vi", &[studio, piper, mimic]),
            Some((piper, 3100))
        );
        assert_eq!(vietnamese_default("vi", &[mimic]), Some((mimic, 3101)));
        assert_eq!(vietnamese_default("vi", &[piper]), Some((piper, 3100)));
        assert_eq!(
            vietnamese_default("vi-VN", &[studio, piper]),
            Some((piper, 3100))
        );
        assert_eq!(vietnamese_default("vi", &[studio]), None);
        assert_eq!(vietnamese_default("vi", &[]), None);
        assert_eq!(vietnamese_default("en", &[piper, mimic]), None);
        assert_eq!(vietnamese_default("pt-BR", &[mimic]), None);
    }

    /// The phone's voice is offered only where a phone handed one over,
    /// and is never Concat's to download or remove.
    #[test]
    fn the_phones_voice_is_offered_only_with_a_phone() {
        assert!(
            !offered(SYSTEM_ID),
            "no phone has handed a voice over in a test"
        );
        assert!(offered("chatterbox-turbo-q8"));
        let speech = Speech::new();
        let dirs = AppDirs {
            config: std::env::temp_dir().join(format!("concat-tts-system-{}", std::process::id())),
            data: std::env::temp_dir().join(format!("concat-tts-system-{}", std::process::id())),
        };
        assert!(speech.delete_model(&dirs, SYSTEM_ID).is_err());
        assert_eq!(Speech::model_sources(SYSTEM_ID), None);
        let _ = std::fs::remove_dir_all(&dirs.data);
    }

    /// The Vietnamese voices are offered by a build that has them, and by
    /// no other.
    #[test]
    fn the_vietnamese_voices_are_offered_only_by_a_build_with_them() {
        assert_eq!(offers_vietnamese(), cfg!(feature = "vits"));
        assert_eq!(known(crate::vits::PIPER_ID).is_some(), offers_vietnamese());
    }

    #[test]
    fn the_clone_voice_needs_a_recording_and_a_named_voice_has_one() {
        let dir = std::env::temp_dir().join(format!("concat-voices-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let request = |voice: i32, reference: Option<Reference>| SpeakRequest {
            model_id: "chatterbox-turbo-q8".to_owned(),
            voice,
            reference,
            text: "hello".to_owned(),
            speed: 1.0,
            project: String::new(),
        };
        let error = reference_samples(&dir, &request(CHATTERBOX_CLONE, None)).expect_err("no clip");
        assert!(error.contains("pick a sample"), "{error}");
        // A recording that is not there names itself.
        let error = reference_samples(&dir, &request(2000, None)).expect_err("no file");
        assert!(error.contains("elizabeth-klett.flac"), "{error}");
        let error = reference_samples(
            &dir,
            &request(
                CHATTERBOX_CLONE,
                Some(Reference {
                    path: dir.join("nobody.mp4").to_string_lossy().into_owned(),
                    start: f64::NAN,
                }),
            ),
        )
        .expect_err("no file");
        assert!(error.contains("nobody.mp4"), "{error}");
        // A voice with no recording in the table is refused, not read.
        let error = reference_samples(&dir, &request(2098, None)).expect_err("no such voice");
        assert!(error.contains("2098"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Every stock voice Concat carries is written out beside the models and
    /// reads as ten seconds of someone talking.
    #[cfg(feature = "chatterbox")]
    #[test]
    fn the_stock_voices_are_carried_and_read() {
        let dirs = AppDirs {
            config: std::env::temp_dir().join(format!("concat-tts-stock-{}", std::process::id())),
            data: std::env::temp_dir().join(format!("concat-tts-stock-{}", std::process::id())),
        };
        let dir = recordings_dir(&dirs).expect("written");
        let stock: Vec<(i32, &str)> = CHATTERBOX_VOICES
            .iter()
            .filter_map(|(id, _, file)| file.map(|file| (*id, file)))
            .collect();
        assert!(stock.len() >= 4, "{stock:?}");
        for (voice, file) in stock {
            assert!(
                RECORDINGS.iter().any(|(name, _)| *name == file),
                "{file} is carried"
            );
            let request = SpeakRequest {
                model_id: "chatterbox-turbo-q8".to_owned(),
                voice,
                reference: None,
                text: "hello".to_owned(),
                speed: 1.0,
                project: String::new(),
            };
            let samples = reference_samples(&dir, &request).expect("reads");
            let seconds = samples.len() as f64 / f64::from(REFERENCE_RATE);
            assert!(
                (seconds - REFERENCE_SECONDS).abs() < 0.1,
                "{file}: {seconds}"
            );
            assert!(
                samples.iter().any(|sample| sample.abs() > 0.1),
                "someone is talking in {file}"
            );
        }
        let _ = std::fs::remove_dir_all(&dirs.data);
    }

    /// A Vietnamese voice's voice is refused by another model, and a model
    /// not downloaded says so, before anything is loaded.
    #[test]
    fn a_vietnamese_voice_is_read_only_by_its_own_model() {
        let dirs = AppDirs {
            config: std::env::temp_dir().join(format!("concat-tts-vits-{}", std::process::id())),
            data: std::env::temp_dir().join(format!("concat-tts-vits-{}", std::process::id())),
        };
        let speech = Speech::new();
        let request = |model: &str, voice: i32| SpeakRequest {
            model_id: model.to_owned(),
            voice,
            reference: None,
            text: "Xin chào".to_owned(),
            speed: 1.0,
            project: String::new(),
        };
        let refused = speech
            .speak(&dirs, &request(crate::vits::PIPER_ID, 3101), |_| {})
            .expect_err("Mimic 3's voice");
        assert!(refused.to_string().contains("does not belong"), "{refused}");
        let refused = speech
            .speak(&dirs, &request("chatterbox-turbo-q8", 3100), |_| {})
            .expect_err("Piper's voice");
        assert!(refused.to_string().contains("does not belong"), "{refused}");
        let _ = std::fs::remove_dir_all(&dirs.data);
    }

    /// A reading of several lines holds the voice from the first to the
    /// last: no read and no other reading begins while it does, between
    /// its lines as much as inside them, and once it is let go the voice
    /// is free again.
    #[test]
    fn a_reading_holds_the_voice_between_its_lines() {
        let dirs = AppDirs {
            config: std::env::temp_dir().join(format!("concat-tts-lease-{}", std::process::id())),
            data: std::env::temp_dir().join(format!("concat-tts-lease-{}", std::process::id())),
        };
        let speech = Arc::new(Speech::new());
        let request = SpeakRequest {
            model_id: crate::vits::PIPER_ID.to_owned(),
            voice: 3100,
            reference: None,
            text: "Xin chào".to_owned(),
            speed: 1.0,
            project: String::new(),
        };
        let reading = speech.lease().expect("the voice is free");
        assert!(speech.is_busy(), "held with no line being read");
        let refused = speech
            .speak(&dirs, &request, |_| {})
            .expect_err("the voice is held");
        assert!(refused.to_string().contains("already running"), "{refused}");
        assert!(speech.lease().is_err(), "another reading waits its turn");
        drop(reading);
        assert!(!speech.is_busy());
        assert!(speech.lease().is_ok(), "free once let go");
        let _ = std::fs::remove_dir_all(&dirs.data);
    }

    /// A reading's stop flag is its own, and a cancel of the voice raises
    /// it as it would a read's: every line still to read is then cancelled
    /// before it begins.
    #[test]
    fn a_stopped_reading_reads_no_more_lines() {
        let dirs = AppDirs {
            config: std::env::temp_dir().join(format!("concat-tts-stop-{}", std::process::id())),
            data: std::env::temp_dir().join(format!("concat-tts-stop-{}", std::process::id())),
        };
        let speech = Arc::new(Speech::new());
        let request = SpeakRequest {
            model_id: crate::vits::MIMIC_ID.to_owned(),
            voice: 3101,
            reference: None,
            text: "Giảm 50% hôm nay".to_owned(),
            speed: 1.0,
            project: String::new(),
        };
        let reading = speech.lease().expect("the voice is free");
        let stop = reading.stop();
        assert!(!stop.load(Ordering::Relaxed));
        speech.cancel();
        assert!(
            stop.load(Ordering::Relaxed),
            "the voice's cancel is the reading's"
        );
        assert_eq!(
            reading.speak(&dirs, &request, |_| {}).expect_err("stopped"),
            Halt::Cancelled
        );
        drop(reading);
        let again = speech.lease().expect("free again");
        assert!(
            !again.stop().load(Ordering::Relaxed),
            "the next reading is not stopped by the last one's cancel"
        );
        let _ = std::fs::remove_dir_all(&dirs.data);
    }

    /// A download whose flag was raised before it began fetches nothing
    /// and says it was cancelled rather than refused, even while another -
    /// the window's, in Settings - holds the slot, which it leaves running.
    #[test]
    fn a_download_stopped_before_it_begins_fetches_nothing() {
        let scratch =
            std::env::temp_dir().join(format!("concat-tts-stopped-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&scratch);
        let dirs = AppDirs::under(&scratch);
        let speech = Speech::new();
        let voice = crate::vits::PIPER_ID;
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let stopped = speech.download_model_stopped_by(&dirs, voice, Arc::clone(&stop), |_| {
            panic!("nothing is fetched")
        });
        assert_eq!(stopped, Err(Halt::Cancelled));
        let theirs = speech
            .downloads
            .begin("voice model download")
            .expect("the slot was never taken");
        let stopped = speech.download_model_stopped_by(&dirs, voice, stop, |_| {});
        assert_eq!(stopped, Err(Halt::Cancelled), "cancelled, not refused");
        assert!(!theirs.cancelled(), "the other download goes on");
        assert!(!scratch.exists(), "nothing was written");
    }

    /// Reads with a downloaded Vietnamese voice, from the unpacked archive
    /// at `CONCAT_TTS_VITS_DIR` (the folder holding the `.onnx`), and
    /// writes what it read as WAVs a decoder opens again, into
    /// `CONCAT_TTS_VITS_OUT` when set:
    ///
    /// `CONCAT_TTS_VITS_DIR=… cargo test -p concat-speech --features vits -- --ignored vits`
    #[cfg(feature = "vits")]
    #[test]
    #[ignore = "needs a Vietnamese voice unpacked at CONCAT_TTS_VITS_DIR"]
    fn a_downloaded_vits_voice_reads_vietnamese() {
        let dir = PathBuf::from(
            std::env::var_os("CONCAT_TTS_VITS_DIR").expect("CONCAT_TTS_VITS_DIR is not set"),
        );
        let model = crate::vits::MODELS
            .iter()
            .find(|model| crate::vits::installed(&dir, model.id))
            .expect("no Vietnamese voice in CONCAT_TTS_VITS_DIR");
        let out = std::env::var_os("CONCAT_TTS_VITS_OUT")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::temp_dir().join(format!("concat-vits-{}", std::process::id()))
            });
        std::fs::create_dir_all(&out).expect("mkdir");
        let engine = crate::vits::Engine::load(&dir, model.id).expect("loads");
        assert_eq!(engine.sample_rate(), 22_050);
        let lines = [
            (
                "sample",
                "Xin chào các bạn, hôm nay mình giới thiệu sản phẩm mới. Bấm vào giỏ hàng để mua ngay nhé.",
            ),
            (
                "numbers",
                "Giá chỉ 199k, giảm 50%, gọi 0912 345 678 trước ngày 21/11",
            ),
            (
                "jacket",
                "Chiếc áo khoác này được may từ vải mềm, mặc rất thoáng mát vào mùa hè.",
            ),
            (
                "sale",
                "Chương trình khuyến mãi chỉ kéo dài đến hết tuần này, các bạn nhanh tay đặt hàng nhé.",
            ),
        ];
        for (name, line) in lines {
            let text = read_as(model.id, line);
            let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let (samples, rate) = engine.speak(&text, 1.0, cancel, |_, _| {}).expect("reads");
            assert_eq!(rate, 22_050);
            let seconds = samples.len() as f64 / f64::from(rate);
            if name == "sample" {
                assert!((3.0..=12.0).contains(&seconds), "{seconds}s");
            }
            let file = out.join(format!("{}-{name}.wav", model.id));
            std::fs::write(&file, wav_bytes(&samples, rate)).expect("write");
            let info = concat_media::probe(&file).expect("the WAV opens again");
            let audio = info.audio.expect("it has sound");
            assert_eq!(audio.sample_rate, 22_050);
            let options = concat_media::AudioOptions {
                rate: 22_050,
                channels: 1,
                format: concat_media::SampleFormat::F32,
                ..Default::default()
            };
            let decoded = concat_media::AudioDecoder::open(&file, &options)
                .and_then(|mut decoder| decoder.collect_f32())
                .expect("decodes");
            assert!(
                (decoded.len() as f64 / 22_050.0 - seconds).abs() < 0.05,
                "{name}: {} samples of {}",
                decoded.len(),
                samples.len()
            );
            println!("{name}: {seconds:.2}s -> {}  [{text}]", file.display());
        }
    }

    #[test]
    fn a_wav_says_its_rate_and_length() {
        let wav = wav_bytes(&[0.0, 0.5, -0.5], 22_050);
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 22_050);
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 6);
        assert_eq!(wav.len(), 50);
    }
}
