// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! The Vietnamese voices: two VITS networks trained on the VAIS-1000
//! corpus, one woman reading, as sherpa-onnx packages them.
//!
//! - **Piper**'s `vi_VN-vais1000-medium` (int8, 21.6 MB) reads better. Its
//!   weights are MIT and VAIS-1000 is CC BY 4.0, but its model card says it
//!   was fine-tuned from Piper's US English lessac voice, whose data is
//!   licensed for research only: the settings say so beside it.
//! - **Mimic 3**'s `vi_VN-vais1000_low` (66.8 MB) reads less well, and was
//!   trained on VAIS-1000 alone: CC BY 4.0, usable for a video that sells,
//!   with the corpus credited.
//!
//! Both load the same way: sherpa-onnx's `OfflineTtsVitsModelConfig`, the
//! network, its `tokens.txt` and the `espeak-ng-data` that turns the text
//! into phonemes, all inside the archive. espeak-ng reads digits and "199k"
//! badly, so every read is prepared by [`crate::vi_text::normalize`] first
//! (see `tts.rs`, `read_as`).
//!
//! The table and the checks are always built; the engine and the download,
//! which link sherpa-onnx, only with the `vits` feature, which the window
//! turns on for Apple-silicon Macs and Linux.

use std::path::Path;

/// One Vietnamese voice model: a sherpa-onnx archive, unpacked into a
/// folder of its own named for its id.
pub struct KnownModel {
    /// The archive's name less `.tar.bz2`, and the folder it unpacks to.
    pub id: &'static str,
    /// The network in that folder.
    pub network: &'static str,
    /// Where the archive is published: k2-fsa's `tts-models` release.
    pub upstream: &'static str,
    /// SHA-256 of the archive, checked before it is unpacked.
    pub sha256: &'static str,
    /// The archive's size, for a progress bar before the server says.
    pub bytes: u64,
    /// The language its text is written in, which decides how the text is
    /// prepared before it is read.
    pub language: &'static str,
}

/// Piper's Vietnamese voice: the better read.
pub const PIPER_ID: &str = "vits-piper-vi_VN-vais1000-medium-int8";

/// Mimic 3's Vietnamese voice: the cleaner licence.
pub const MIMIC_ID: &str = "vits-mimic3-vi_VN-vais1000_low";

/// Every Vietnamese voice model, in the order the settings list them.
/// `models/manifest.toml` carries the same rows; `scripts/models.py
/// --check` keeps the two agreeing.
pub const MODELS: &[KnownModel] = &[
    KnownModel {
        id: "vits-piper-vi_VN-vais1000-medium-int8",
        network: "vi_VN-vais1000-medium.onnx",
        upstream: "https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/vits-piper-vi_VN-vais1000-medium-int8.tar.bz2",
        sha256: "60e8b82a27cfb9bfa527f5789f0879d02ec73a7397659973b937c823c326d5dd",
        bytes: 21_574_925,
        language: "vi",
    },
    KnownModel {
        id: "vits-mimic3-vi_VN-vais1000_low",
        network: "vi_VN-vais1000_low.onnx",
        upstream: "https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/vits-mimic3-vi_VN-vais1000_low.tar.bz2",
        sha256: "8dcad0d5902bea5bd62994eac0275355ce2cc755232e6d1505bedaace49d2a1f",
        bytes: 66_821_421,
        language: "vi",
    },
];

/// The model `id` names, if it is one of these.
pub fn model(id: &str) -> Option<&'static KnownModel> {
    MODELS.iter().find(|model| model.id == id)
}

/// What the archive of `id` is called.
pub fn archive(id: &str) -> String {
    format!("{id}.tar.bz2")
}

/// Whether the folder holds a whole unpacked model: its network, its
/// tokens and espeak-ng's data. The rename at the end of the unpack makes
/// this all or nothing.
pub fn installed(dir: &Path, id: &str) -> bool {
    let Some(model) = model(id) else {
        return false;
    };
    let file = |name: &str| {
        std::fs::metadata(dir.join(name)).is_ok_and(|meta| meta.is_file() && meta.len() > 0)
    };
    file(model.network) && file("tokens.txt") && dir.join("espeak-ng-data").is_dir()
}

/// How many sentences `text` appears to have: the stretches with words in
/// them between full stops, question and exclamation marks and line
/// breaks. The engine reports once per sentence.
#[cfg_attr(not(feature = "vits"), allow(dead_code))]
fn sentences(text: &str) -> usize {
    text.split(['.', '!', '?', '\n', '…'])
        .filter(|piece| piece.chars().any(char::is_alphanumeric))
        .count()
        .max(1)
}

#[cfg(feature = "vits")]
pub use engine::{Engine, download};

#[cfg(feature = "vits")]
mod engine {
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use concat_core::Halt;
    use sherpa_onnx::{
        GenerationConfig, OfflineTts, OfflineTtsConfig, OfflineTtsModelConfig,
        OfflineTtsVitsModelConfig,
    };

    use super::{archive, installed, model, sentences};
    use crate::DownloadProgress;
    use crate::tts::ReadError;

    /// Fetches model `id`'s archive into `destination`'s parent and unpacks
    /// it to `destination`. Blocks for the whole download: run it on its
    /// own thread.
    ///
    /// The archive lands in a `.part`, unpacks into a `.staging-<id>`
    /// folder, and only the final rename puts `<id>/` in place: killed at
    /// any earlier point, nothing is left that could be taken for a model.
    pub fn download(
        destination: &Path,
        id: &str,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(DownloadProgress),
    ) -> Result<(), Halt> {
        let known = model(id).ok_or_else(|| format!("unknown model {id:?}"))?;
        if installed(destination, id) {
            return Ok(());
        }
        let parent = destination
            .parent()
            .ok_or_else(|| format!("{} has no parent folder", destination.display()))?;
        let partial = parent.join(format!("{}.part", archive(id)));
        let staging = parent.join(format!(".staging-{id}"));
        let mut fetched = false;
        let result = (|| {
            let (received, total) = crate::fetch_model(
                &archive(id),
                known.upstream,
                &partial,
                id,
                known.bytes,
                known.sha256,
                cancel,
                progress,
            )?;
            fetched = true;
            progress(DownloadProgress {
                id: id.to_owned(),
                received,
                total,
                unpacking: true,
                done: false,
            });
            let _ = std::fs::remove_dir_all(&staging);
            std::fs::create_dir_all(&staging)
                .map_err(|error| format!("could not create {}: {error}", staging.display()))?;
            let file = std::fs::File::open(&partial)
                .map_err(|error| format!("could not reopen the download: {error}"))?;
            let mut tar =
                tar::Archive::new(bzip2::read::BzDecoder::new(std::io::BufReader::new(file)));
            for entry in tar
                .entries()
                .map_err(|error| format!("could not read the archive: {error}"))?
            {
                if cancel.load(Ordering::Relaxed) {
                    return Err(Halt::Cancelled);
                }
                // `unpack_in` refuses a path that leaves the staging
                // folder, so the archive can put files nowhere else.
                entry
                    .and_then(|mut entry| entry.unpack_in(&staging).map(|_| ()))
                    .map_err(|error| format!("could not unpack the archive: {error}"))?;
            }
            let unpacked = staging.join(id);
            if !installed(&unpacked, id) {
                return Err(Halt::Failed(
                    "the archive did not hold the voice it is named for".to_owned(),
                ));
            }
            // A folder left by an older torn unpack would fail the rename;
            // it holds no model (checked above), so it goes.
            let _ = std::fs::remove_dir_all(destination);
            std::fs::rename(&unpacked, destination)
                .map_err(|error| format!("could not finish {}: {error}", destination.display()))?;
            progress(DownloadProgress {
                id: id.to_owned(),
                received,
                total,
                unpacking: false,
                done: true,
            });
            Ok(())
        })();
        // Once fetched, the archive and the staging folder are dead weight
        // whether the unpack finished or not; only `<id>/` matters now. A
        // partial a failed fetch left stays, for the next try to take up
        // from.
        if fetched {
            let _ = std::fs::remove_file(&partial);
        }
        let _ = std::fs::remove_dir_all(&staging);
        result
    }

    /// A loaded Vietnamese voice.
    pub struct Engine {
        tts: OfflineTts,
    }

    /// The threads a read may use: every core up to four, which is as
    /// many as a network this small can keep busy.
    fn threads() -> i32 {
        std::thread::available_parallelism()
            .map(|count| count.get().min(4))
            .unwrap_or(2) as i32
    }

    impl Engine {
        /// Loads model `id` from its unpacked folder.
        pub fn load(dir: &Path, id: &str) -> Result<Engine, String> {
            let known = model(id).ok_or_else(|| format!("unknown model {id:?}"))?;
            if !installed(dir, id) {
                return Err(format!(
                    "{} is not a whole voice model - download it again",
                    dir.display()
                ));
            }
            let path = |name: &str| Some(dir.join(name).to_string_lossy().into_owned());
            let config = OfflineTtsConfig {
                model: OfflineTtsModelConfig {
                    vits: OfflineTtsVitsModelConfig {
                        model: path(known.network),
                        tokens: path("tokens.txt"),
                        data_dir: path("espeak-ng-data"),
                        ..Default::default()
                    },
                    num_threads: threads(),
                    provider: Some("cpu".to_owned()),
                    ..Default::default()
                },
                max_num_sentences: 1,
                silence_scale: 0.2,
                ..Default::default()
            };
            let tts = OfflineTts::create(&config).ok_or_else(|| {
                "the Vietnamese voice failed to load - try downloading it again".to_owned()
            })?;
            Ok(Engine { tts })
        }

        /// What the voice reads at, in hertz: 22 050 for both.
        pub fn sample_rate(&self) -> u32 {
            self.tts.sample_rate().max(1) as u32
        }

        /// Reads `text`, already prepared, at `speed` times the voice's own
        /// pace. `progress` hears (done, next) as each sentence is read;
        /// raising `cancel` stops at the next sentence.
        pub fn speak(
            &self,
            text: &str,
            speed: f32,
            cancel: Arc<AtomicBool>,
            mut progress: impl FnMut(f32, f32) + 'static,
        ) -> Result<(Vec<f32>, u32), ReadError> {
            let first = 1.0 / sentences(text) as f32;
            progress(0.0, first);
            let stop = Arc::clone(&cancel);
            let mut reports = 0u32;
            let generation = GenerationConfig {
                speed,
                ..Default::default()
            };
            let audio = self
                .tts
                .generate_with_config(
                    text,
                    &generation,
                    Some(move |_samples: &[f32], fraction: f32| -> bool {
                        if stop.load(Ordering::Relaxed) {
                            return false;
                        }
                        reports += 1;
                        // The next sentence is taken to be as long as the
                        // average so far.
                        let step = fraction / reports as f32;
                        progress(fraction, (fraction + step).min(1.0));
                        true
                    }),
                )
                .ok_or_else(|| ReadError::Runtime("the Vietnamese voice could not read".into()))?;
            // A run told to stop still returns what it made; none of it
            // was asked for.
            if cancel.load(Ordering::Relaxed) {
                return Err(ReadError::Cancelled);
            }
            let rate = audio.sample_rate().max(1) as u32;
            Ok((audio.samples().to_vec(), rate))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RELEASE: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/";

    #[test]
    fn the_table_names_each_archive_where_k2_fsa_publishes_it() {
        assert_eq!(MODELS.len(), 2);
        assert!(model(PIPER_ID).is_some() && model(MIMIC_ID).is_some());
        assert!(model("kokoro-multi-lang-v1_0").is_none());
        for known in MODELS {
            assert!(known.id.starts_with("vits-"), "{}", known.id);
            assert_eq!(known.upstream, format!("{RELEASE}{}", archive(known.id)));
            assert_eq!(known.sha256.len(), 64);
            assert!(known.sha256.chars().all(|c| c.is_ascii_hexdigit()));
            assert!(known.bytes > 1_000_000);
            assert!(known.network.ends_with(".onnx"));
            assert_eq!(known.language, "vi");
        }
    }

    /// A download asks the archive's publisher first and never Concat's
    /// mirror: PAO calls none of Concat's servers.
    #[test]
    fn each_archive_is_asked_of_its_publisher_first_and_never_of_concats_mirror() {
        for known in MODELS {
            let sources = concat_host::models::sources(&archive(known.id), known.upstream);
            assert_eq!(sources[0], known.upstream);
            assert!(
                sources
                    .iter()
                    .all(|url| !url.contains(concat_host::models::REPO)),
                "{sources:?}"
            );
        }
    }

    #[test]
    fn a_model_is_installed_only_when_whole() {
        let dir = std::env::temp_dir().join(format!("concat-vits-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!installed(&dir, PIPER_ID));
        std::fs::create_dir_all(dir.join("espeak-ng-data")).expect("mkdir");
        std::fs::write(dir.join("tokens.txt"), b"_ 0\n").expect("write");
        assert!(!installed(&dir, PIPER_ID), "no network");
        std::fs::write(dir.join("vi_VN-vais1000-medium.onnx"), b"onnx").expect("write");
        assert!(installed(&dir, PIPER_ID));
        assert!(!installed(&dir, MIMIC_ID), "another model's network");
        assert!(!installed(&dir, "nothing"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sentences_are_the_stretches_with_words() {
        assert_eq!(sentences("Xin chào. Bạn khoẻ không? Tốt!"), 3);
        assert_eq!(sentences("Một câu…"), 1);
        assert_eq!(sentences("..."), 1);
        assert_eq!(sentences("Một\n\nHai"), 2);
    }
}
