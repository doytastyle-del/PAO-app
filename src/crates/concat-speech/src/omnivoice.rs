// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! OmniVoice: k2-fsa's many-language voice, here reading Mongolian in two
//! ready-made voices, run through ONNX Runtime.
//!
//! OmniVoice is a Qwen3-0.6B backbone that writes the eight codebooks of
//! the Higgs Audio v2 codec all at once and then firms them up: every
//! frame of the answer starts masked, and over a fixed number of steps the
//! most confident of the still-masked codes are kept, until none is left.
//! A voice is a prompt - a sentence and the codes of that sentence spoken -
//! that the new speech carries on from; the two voices here are sentences
//! OmniVoice spoke in voices it designed itself (`omnivoice_voices.rs`).
//! Measured against a Mongolian wav2vec2 recogniser, it reads Mongolian
//! within a few points of a person reading (about 6-12% of characters
//! misheard, where the person scores 9-10%), far ahead of any other voice
//! that runs on the machine.
//!
//! The algorithm is the official `OmniVoice.generate` with a voice prompt,
//! step for step (`omnivoice/models/omnivoice.py`): the prompt laid out as
//! `<|denoise|>`, the language and no instruction, the reference text and
//! the text to read between `<|text_start|>` and `<|text_end|>`, the
//! reference codes and then the masked frames; classifier-free guidance at
//! 2 against the masked frames alone; confidence less five per codebook
//! layer, Gumbel noise at temperature 5 on where to unmask, argmax on what;
//! the shifted time-step schedule (`t_shift` 0.1). Sixteen steps rather
//! than the official 32: measured, the reads are as clear and twice as
//! quick. The text is read a sentence or two at a time, as the official
//! code reads anything long in chunks.
//!
//! The files are an export made for PAO (`scripts/omnivoice/`): the
//! backbone, embeddings, layers and audio heads in one graph with the
//! bidirectional mask the official code passes, its weights quantised to
//! int8 per channel (617 MB; the read stays as clear as `f32`'s), the
//! codec's decoder (87 MB), and Qwen's tokenizer. They are published
//! nowhere yet, so there is no download: a folder copied from a machine
//! that has them is the way in, which [`download`] says.
//!
//! **Licences.** OmniVoice's weights are CC BY-NC 4.0: no use that sells
//! or earns. The codec is Boson AI's Higgs Audio v2 tokenizer under its
//! community licence, whose notice is in the model folder and in
//! THIRD_PARTY_NOTICES.md. The settings and the speech sheet say so.

use std::path::Path;

/// The model id, as the settings and a request name it.
pub const MODEL_ID: &str = "omnivoice-int8";

/// What the codec writes: 24 kHz mono.
pub const SAMPLE_RATE: u32 = 24_000;

/// Codec frames a second: one frame is 960 samples.
pub const FRAME_RATE: usize = 25;

/// Codebooks a frame has.
const CODEBOOKS: usize = 8;

/// Each codebook's codes, and the mask that is the 1025th.
const VOCAB: usize = 1025;
const MASK: i64 = 1024;

/// Unmasking steps: half the official 32, as clear when measured.
const STEPS: usize = 16;
/// The official defaults (`OmniVoiceGenerationConfig`).
const GUIDANCE: f32 = 2.0;
const T_SHIFT: f64 = 0.1;
const LAYER_PENALTY: f32 = 5.0;
const POSITION_TEMPERATURE: f32 = 5.0;

/// The most characters read in one go: long text costs time twice over
/// (the prompt attends to all of it), and the official code reads long
/// text in pieces too.
const CHUNK_CHARS: usize = 180;

/// One file of the model folder.
pub struct KnownFile {
    /// Its name in the folder.
    pub local: &'static str,
    /// Its size.
    pub bytes: u64,
    /// Its SHA-256, as lowercase hex.
    pub sha256: &'static str,
}

/// The folder's files.
pub const FILES: &[KnownFile] = &[
    KnownFile {
        local: "tokenizer.json",
        bytes: 11_423_986,
        sha256: "408f669b7e2b045fdf54201d815bd364e6667dbd845115da81239c40bc6dcfd1",
    },
    KnownFile {
        local: "decoder.onnx",
        bytes: 86_504_250,
        sha256: "eb7a8b82ded29e5a5e5a9f4072ac94bc73756e774d301cddb5f7a83edbc63293",
    },
    KnownFile {
        local: "omnivoice.onnx",
        bytes: 616_690_679,
        sha256: "379ca38fe5917e3a02e817405545c5bc2f9c8e70ca2ce5a74d0cab3966576abd",
    },
];

/// The whole folder's size, for the settings row.
pub const BUNDLE_BYTES: u64 = 11_423_986 + 86_504_250 + 616_690_679;

/// Whether every file is in `dir` at its size. The digests are checked
/// when a folder is copied in ([`check`]), not at every look: hashing
/// 700 MB each time the settings open would be felt.
pub fn installed(dir: &Path) -> bool {
    FILES.iter().all(|file| {
        std::fs::metadata(dir.join(file.local))
            .is_ok_and(|meta| meta.is_file() && meta.len() == file.bytes)
    })
}

/// Each file's digest against the table: the files that do not match, by
/// name. Empty is a whole model.
pub fn check(dir: &Path) -> Vec<&'static str> {
    FILES
        .iter()
        .filter(|file| concat_host::models::verify(&dir.join(file.local), file.sha256).is_err())
        .map(|file| file.local)
        .collect()
}

/// There is nowhere to download the model from yet: the export is PAO's
/// own and published nowhere. Says where the folder goes instead.
pub fn download(dir: &Path) -> Result<(), concat_core::Halt> {
    Err(concat_core::Halt::Failed(format!(
        "OmniVoice is not published for download: copy the folder omnivoice-int8 from a Mac that has it (or from the handover folder's mo-hinh/tts-models) to {}",
        dir.display()
    )))
}

include!("omnivoice_voices.rs");

/// A ready-made voice: a sentence and the codes of it spoken.
pub struct Preset {
    /// The voice id, in the speech tables' range for OmniVoice.
    pub voice: i32,
    /// Its name, as the voice list reads it: `m` Mongolian, then `f` or `m`.
    pub name: &'static str,
    /// The language it reads, as OmniVoice names it.
    pub language: &'static str,
    /// What the codes say.
    pub text: &'static str,
    /// The loudness the official code measured of it, which scales what is
    /// read in it.
    pub rms: f32,
    /// Eight rows of `frames` codes.
    pub codes: &'static [u16],
}

impl Preset {
    /// Frames of the prompt.
    pub fn frames(&self) -> usize {
        self.codes.len() / CODEBOOKS
    }
}

/// The sentence both voices were made from.
const PRESET_TEXT: &str = "Сайн байна уу, би танд хамгийн сайн бүтээгдэхүүнийг санал болгож байна.";

/// The two voices, a woman's first.
pub const PRESETS: &[Preset] = &[
    Preset {
        voice: 3200,
        name: "mf_saran",
        language: "mn",
        text: PRESET_TEXT,
        rms: 0.084_712_9,
        codes: &SARAN_CODES,
    },
    Preset {
        voice: 3201,
        name: "mm_bat",
        language: "mn",
        text: PRESET_TEXT,
        rms: 0.086_680_38,
        codes: &BAT_CODES,
    },
];

/// The voice `id`, if it is one of these.
pub fn preset(id: i32) -> Option<&'static Preset> {
    PRESETS.iter().find(|preset| preset.voice == id)
}

// ── The text ────────────────────────────────────────────────────────────

/// How long a character takes to say, as the official estimator weighs it
/// (`RuleDurationEstimator`): a letter of an alphabet 1, a digit 3.5 (it
/// is read as a word), punctuation 0.5, a space 0.2, a combining mark
/// nothing, and the syllabic scripts more.
fn weight(c: char) -> f64 {
    let code = c as u32;
    if c.is_ascii_alphabetic() {
        return 1.0;
    }
    if c == ' ' {
        return 0.2;
    }
    if code == 0x0640 || is_mark(code) {
        return 0.0;
    }
    if c.is_numeric() {
        return 3.5;
    }
    if is_punctuation_or_symbol(c) {
        return 0.5;
    }
    if c.is_whitespace() {
        return 0.2;
    }
    script_weight(code)
}

/// Combining marks: what Unicode files under M.
fn is_mark(code: u32) -> bool {
    matches!(code,
        0x0300..=0x036F | 0x0483..=0x0489 | 0x0591..=0x05BD | 0x0610..=0x061A
        | 0x064B..=0x065F | 0x0670 | 0x06D6..=0x06DC | 0x06DF..=0x06E4 | 0x0E31
        | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF
        | 0x20D0..=0x20FF | 0x3099..=0x309A | 0xFE20..=0xFE2F)
}

/// Punctuation and symbols: ASCII's, Latin-1's, and the general
/// punctuation, currency, arrow, maths and CJK punctuation blocks.
fn is_punctuation_or_symbol(c: char) -> bool {
    let code = c as u32;
    c.is_ascii_punctuation()
        || matches!(code,
            0x00A1..=0x00A9 | 0x00AB..=0x00B1 | 0x00B4 | 0x00B6..=0x00B8 | 0x00BB | 0x00BF
            | 0x00D7 | 0x00F7 | 0x2010..=0x2027 | 0x2030..=0x205E | 0x20A0..=0x20CF
            | 0x2100..=0x214F | 0x2190..=0x23FF | 0x2500..=0x27BF | 0x3001..=0x3003
            | 0x3008..=0x3011 | 0x3014..=0x301F | 0xFF01..=0xFF0F | 0xFF1A..=0xFF20)
}

/// A letter's weight by its script, from the estimator's table: the upper
/// bound of each range and the weight of what is in it.
fn script_weight(code: u32) -> f64 {
    const CJK: f64 = 3.0;
    const HANGUL: f64 = 2.5;
    const KANA: f64 = 2.2;
    const INDIC: f64 = 1.8;
    const THAI: f64 = 1.5;
    const KHMER: f64 = 1.8;
    const ARABIC: f64 = 1.5;
    const ETHIOPIC: f64 = 3.0;
    const RANGES: &[(u32, f64)] = &[
        (0x02AF, 1.0),
        (0x03FF, 1.0),
        (0x052F, 1.0),
        (0x058F, 1.0),
        (0x05FF, 1.5),
        (0x08FF, ARABIC),
        (0x0DFF, INDIC),
        (0x0EFF, THAI),
        (0x0FFF, INDIC),
        (0x109F, KHMER),
        (0x10FF, 1.0),
        (0x11FF, HANGUL),
        (0x139F, ETHIOPIC),
        (0x177F, 1.0),
        (0x17FF, KHMER),
        (0x18FF, 1.0),
        (0x194F, INDIC),
        (0x19DF, INDIC),
        (0x19FF, KHMER),
        (0x1C7F, INDIC),
        (0x1C8F, 1.0),
        (0x1CBF, 1.0),
        (0x1CFF, INDIC),
        (0x1DBF, 1.0),
        (0x1DFF, 1.0),
        (0x1EFF, 1.0),
        (0x309F, KANA),
        (0x30FF, KANA),
        (0x312F, CJK),
        (0x318F, HANGUL),
        (0x9FFF, CJK),
        (0xA4CF, 3.0),
        (0xA69F, 1.0),
        (0xA7FF, 1.0),
        (0xA97F, INDIC),
        (0xA9FF, INDIC),
        (0xAAFF, INDIC),
        (0xAB2F, ETHIOPIC),
        (0xAB6F, 1.0),
        (0xABFF, INDIC),
        (0xD7AF, HANGUL),
        (0xFAFF, CJK),
        (0xFDFF, ARABIC),
        (0xFE6F, 1.0),
        (0xFEFF, ARABIC),
        (0xFFEF, 1.0),
    ];
    match RANGES.iter().find(|(top, _)| code <= *top) {
        Some((_, weight)) => *weight,
        None if code > 0x20000 => CJK,
        None => 1.0,
    }
}

/// The text's weight: how long it takes to say, in letters. Summed in
/// `f64`, as Python sums it, so a count truncated to frames truncates the
/// same.
fn total_weight(text: &str) -> f64 {
    text.chars().map(weight).sum()
}

/// Frames to write for `text`, at the pace the voice's own sentence was
/// spoken at, as the official `estimate_duration` reckons it in frames:
/// short text given a little more than its share (the cube-root boost
/// under 50 frames), and `speed` dividing the lot.
pub fn target_frames(text: &str, preset_text: &str, preset_frames: usize, speed: f32) -> usize {
    let (reference, frames) = match total_weight(preset_text) {
        weight if weight > 0.0 && preset_frames > 0 => (weight, preset_frames as f64),
        _ => (total_weight("Nice to meet you."), 25.0),
    };
    let mut estimate = total_weight(text) / (reference / frames);
    if estimate < 50.0 {
        estimate = 50.0 * (estimate / 50.0).powf(1.0 / 3.0);
    }
    if speed > 0.0 && speed != 1.0 {
        estimate /= f64::from(speed);
    }
    (estimate as usize).max(1)
}

/// How many codes each step unmasks: a share of all of them by the shifted
/// time steps, the last step taking whatever is left.
pub fn schedule(frames: usize, steps: usize) -> Vec<usize> {
    let total = frames * CODEBOOKS;
    let at = |step: usize| {
        let t = step as f64 / steps as f64;
        T_SHIFT * t / (1.0 + (T_SHIFT - 1.0) * t)
    };
    let mut left = total;
    (0..steps)
        .map(|step| {
            let take = if step + 1 == steps {
                left
            } else {
                ((total as f64 * (at(step + 1) - at(step))).ceil() as usize).min(left)
            };
            left -= take;
            take
        })
        .collect()
}

/// The voice's sentence and the text, as one: the official `_combine_text`
/// for an alphabetic script - one space between, line breaks dropped,
/// runs of spaces made one.
pub fn combine(preset_text: &str, text: &str) -> String {
    let joined = format!("{} {}", preset_text.trim(), text.trim());
    let mut out = String::with_capacity(joined.len());
    let mut space = false;
    for c in joined.chars() {
        match c {
            '\r' | '\n' => {}
            ' ' | '\t' => {
                if !space {
                    out.push(' ');
                }
                space = true;
            }
            c => {
                out.push(c);
                space = false;
            }
        }
    }
    out
}

/// The text in pieces of at most [`CHUNK_CHARS`]: whole sentences where
/// they fit, a long one cut after a comma or a space.
pub fn chunks(text: &str) -> Vec<String> {
    let mut sentences: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\n' || c == '\r' {
            if !current.trim().is_empty() {
                sentences.push(current.trim().to_owned());
            }
            current.clear();
            continue;
        }
        current.push(c);
        let ends = matches!(c, '.' | '!' | '?' | '…' | '。' | '！' | '？');
        if ends && chars.peek().is_none_or(|next| next.is_whitespace()) {
            sentences.push(current.trim().to_owned());
            current.clear();
        }
    }
    if !current.trim().is_empty() {
        sentences.push(current.trim().to_owned());
    }
    let mut pieces: Vec<String> = Vec::new();
    for sentence in sentences {
        for part in split_long(&sentence) {
            match pieces.last_mut() {
                Some(last) if last.chars().count() + 1 + part.chars().count() <= CHUNK_CHARS => {
                    last.push(' ');
                    last.push_str(&part);
                }
                _ => pieces.push(part),
            }
        }
    }
    pieces
}

/// A sentence longer than [`CHUNK_CHARS`] cut after the last comma, else
/// the last space, before the limit.
fn split_long(sentence: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut rest: Vec<char> = sentence.chars().collect();
    while rest.len() > CHUNK_CHARS {
        let window = &rest[..CHUNK_CHARS];
        let cut = window
            .iter()
            .rposition(|c| matches!(c, ',' | ';' | ':' | '，'))
            .or_else(|| window.iter().rposition(|c| c.is_whitespace()))
            .map_or(CHUNK_CHARS, |at| at + 1);
        let head: String = rest[..cut].iter().collect();
        if !head.trim().is_empty() {
            parts.push(head.trim().to_owned());
        }
        rest.drain(..cut);
    }
    let tail: String = rest.iter().collect();
    if !tail.trim().is_empty() {
        parts.push(tail.trim().to_owned());
    }
    parts
}

// ── The sound ───────────────────────────────────────────────────────────

/// Loudness in dBFS of 10 ms windows, as pydub reads it.
fn window_db(samples: &[f32], window: usize) -> Vec<f32> {
    samples
        .chunks(window)
        .map(|chunk| {
            let mean = chunk.iter().map(|s| s * s).sum::<f32>() / chunk.len().max(1) as f32;
            20.0 * mean.sqrt().max(1e-9).log10()
        })
        .collect()
}

/// What the official post-processing does to a read: silences inside it
/// longer than a second cut to one (pydub's `split_on_silence` keeping
/// half a second each side), the edges trimmed to 100 ms of quiet, the
/// level brought to the voice's own, a 100 ms fade at each end, and
/// 100 ms of silence padded on either side.
pub fn finish(samples: &[f32], rms: f32) -> Vec<f32> {
    let rate = SAMPLE_RATE as usize;
    let window = rate / 100;
    let db = window_db(samples, window);
    let loud: Vec<bool> = db.iter().map(|level| *level > -50.0).collect();
    let mut out: Vec<f32> = Vec::with_capacity(samples.len());
    if let (Some(first), Some(last)) = (loud.iter().position(|l| *l), loud.iter().rposition(|l| *l))
    {
        let keep_edge = 10; // windows: 100 ms
        let keep_inside = 50; // windows: 500 ms each side of a long silence
        let start = first.saturating_sub(keep_edge);
        let end = (last + 1 + keep_edge).min(loud.len());
        let mut index = start;
        while index < end {
            if !loud[index] && index > first && index < last {
                let run_end = (index..=last).find(|i| loud[*i]).unwrap_or(last);
                let run = run_end - index;
                if run > 2 * keep_inside {
                    for w in (index..index + keep_inside).chain(run_end - keep_inside..run_end) {
                        let from = w * window;
                        out.extend_from_slice(&samples[from..(from + window).min(samples.len())]);
                    }
                    index = run_end;
                    continue;
                }
            }
            let from = index * window;
            out.extend_from_slice(&samples[from..(from + window).min(samples.len())]);
            index += 1;
        }
    }
    if rms > 0.0 && rms < 0.1 {
        let gain = rms / 0.1;
        out.iter_mut().for_each(|s| *s *= gain);
    }
    let fade = (rate / 10).min(out.len() / 2);
    if fade > 1 {
        let n = out.len();
        for i in 0..fade {
            let ramp = i as f32 / (fade - 1) as f32;
            out[i] *= ramp;
            out[n - 1 - i] *= ramp;
        }
    }
    let pad = rate / 10;
    let mut padded = vec![0.0f32; pad];
    padded.extend_from_slice(&out);
    padded.extend(std::iter::repeat_n(0.0f32, pad));
    padded
}

/// A small xorshift, seeded per read, for the Gumbel noise.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed.max(1))
    }

    /// Uniform in `(0, 1)`.
    fn unit(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        let word = x.wrapping_mul(0x2545_F491_4F6C_DD1D);
        ((word >> 40) as f32 + 0.5) / (1u64 << 24) as f32
    }
}

/// `x` made log-probabilities, in place.
fn log_softmax(x: &mut [f32]) {
    let max = x.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let sum: f32 = x.iter().map(|v| (v - max).exp()).sum();
    let shift = max + sum.ln();
    x.iter_mut().for_each(|v| *v -= shift);
}

/// One step's choice for every masked code: what it would be (the guided
/// argmax) and how sure, less the codebook's layer penalty. `cond` and
/// `uncond` are the target frames' logits, `[8][frames][1025]`.
fn predict(cond: &[f32], uncond: &[f32], frames: usize) -> (Vec<i64>, Vec<f32>) {
    let mut tokens = Vec::with_capacity(CODEBOOKS * frames);
    let mut scores = Vec::with_capacity(CODEBOOKS * frames);
    let mut c = vec![0.0f32; VOCAB];
    let mut u = vec![0.0f32; VOCAB];
    for book in 0..CODEBOOKS {
        for frame in 0..frames {
            let at = (book * frames + frame) * VOCAB;
            c.copy_from_slice(&cond[at..at + VOCAB]);
            u.copy_from_slice(&uncond[at..at + VOCAB]);
            log_softmax(&mut c);
            log_softmax(&mut u);
            for (cv, uv) in c.iter_mut().zip(&u) {
                *cv += GUIDANCE * (*cv - uv);
            }
            log_softmax(&mut c);
            c[MASK as usize] = f32::NEG_INFINITY;
            let (best, sure) =
                c.iter()
                    .enumerate()
                    .fold((0usize, f32::NEG_INFINITY), |(bi, bv), (i, v)| {
                        if *v > bv { (i, *v) } else { (bi, bv) }
                    });
            tokens.push(best as i64);
            scores.push(sure - book as f32 * LAYER_PENALTY);
        }
    }
    (tokens, scores)
}

/// Unmasks `take` of the still-masked codes: the highest of their scores
/// over the position temperature plus Gumbel noise, as the official code
/// draws where to write next.
fn unmask(codes: &mut [i64], predicted: &[i64], scores: &[f32], take: usize, rng: &mut Rng) {
    let mut ranked: Vec<(f32, usize)> = scores
        .iter()
        .enumerate()
        .filter(|(index, _)| codes[*index] == MASK)
        .map(|(index, score)| {
            let u = rng.unit();
            let gumbel = -(-(u + 1e-10).ln() + 1e-10).ln();
            (score / POSITION_TEMPERATURE + gumbel, index)
        })
        .collect();
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, index) in ranked.into_iter().take(take) {
        codes[index] = predicted[index];
    }
}

#[cfg(feature = "omnivoice")]
pub use engine::Engine;

#[cfg(feature = "omnivoice")]
mod engine {
    use std::path::Path;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    use ort::session::Session;
    use ort::value::Tensor;

    use super::*;
    use crate::tts::ReadError;

    /// The backbone, the decoder and the tokenizer, loaded once.
    pub struct Engine {
        tokenizer: tokenizers::Tokenizer,
        backbone: Mutex<Session>,
        decoder: Mutex<Session>,
    }

    /// One network, for the CPU with the runtime's own thread count: every
    /// step is a whole pass over a few hundred positions, which takes
    /// every core it is given. CoreML refuses the graph (a squeeze it
    /// cannot place), and the int8 weights are already the graph's.
    fn session(path: &Path) -> Result<Session, String> {
        concat_vision::runtime::ready()?;
        Session::builder()
            .map_err(|error| format!("onnx runtime: {error}"))?
            .commit_from_file(path)
            .map_err(|error| format!("{}: {error}", path.display()))
    }

    fn runtime(error: impl std::fmt::Display) -> ReadError {
        ReadError::Runtime(format!("omnivoice: {error}"))
    }

    /// One named input, as a session takes it.
    type Fed = (
        std::borrow::Cow<'static, str>,
        ort::session::SessionInputValue<'static>,
    );

    fn ids(name: &'static str, dims: Vec<usize>, data: Vec<i64>) -> Result<Fed, ReadError> {
        let tensor = Tensor::from_array((dims, data)).map_err(runtime)?;
        Ok((name.into(), tensor.into_dyn().into()))
    }

    fn flags(name: &'static str, dims: Vec<usize>, data: Vec<bool>) -> Result<Fed, ReadError> {
        let tensor = Tensor::from_array((dims, data)).map_err(runtime)?;
        Ok((name.into(), tensor.into_dyn().into()))
    }

    /// The `f32` output `name` of a run.
    fn output(
        outputs: &ort::session::SessionOutputs<'_>,
        name: &str,
    ) -> Result<Vec<f32>, ReadError> {
        let value = outputs
            .get(name)
            .ok_or_else(|| runtime(format!("the model has no output {name:?}")))?;
        let (_, data) = value.try_extract_tensor::<f32>().map_err(runtime)?;
        Ok(data.to_vec())
    }

    impl Engine {
        /// Loads the folder `dir`.
        pub fn load(dir: &Path) -> Result<Engine, String> {
            if !installed(dir) {
                return Err(
                    "the OmniVoice folder is incomplete - copy it again from a Mac that has it"
                        .to_owned(),
                );
            }
            let started = std::time::Instant::now();
            let tokenizer = tokenizers::Tokenizer::from_file(dir.join("tokenizer.json"))
                .map_err(|error| format!("omnivoice tokenizer: {error}"))?;
            let engine = Engine {
                tokenizer,
                backbone: Mutex::new(session(&dir.join("omnivoice.onnx"))?),
                decoder: Mutex::new(session(&dir.join("decoder.onnx"))?),
            };
            log::info!(
                "omnivoice: loaded in {:.1}s",
                started.elapsed().as_secs_f32()
            );
            Ok(engine)
        }

        fn encode(&self, text: &str, special: bool) -> Result<Vec<i64>, ReadError> {
            let encoding = self
                .tokenizer
                .encode(text, special)
                .map_err(|error| ReadError::Other(format!("omnivoice tokenizer: {error}")))?;
            Ok(encoding.get_ids().iter().map(|&id| i64::from(id)).collect())
        }

        /// The token ids of the prompt's head: the style, then the voice's
        /// sentence and `text` between the text marks.
        pub fn prompt_ids(
            &self,
            preset: &Preset,
            text: &str,
        ) -> Result<(Vec<i64>, Vec<i64>), ReadError> {
            let style = self.encode(
                &format!(
                    "<|denoise|><|lang_start|>{}<|lang_end|><|instruct_start|>None<|instruct_end|>",
                    preset.language
                ),
                true,
            )?;
            let words = self.encode(
                &format!("<|text_start|>{}<|text_end|>", combine(preset.text, text)),
                false,
            )?;
            Ok((style, words))
        }

        /// One pass of the backbone over `codes` (`[8][len]`), every position
        /// seeing every other: the logits of the last `frames` positions,
        /// `[8][frames][1025]`.
        fn logits(
            &self,
            codes: &[i64],
            len: usize,
            audio_from: usize,
            frames: usize,
        ) -> Result<Vec<f32>, ReadError> {
            let mask: Vec<bool> = (0..len).map(|at| at >= audio_from).collect();
            let inputs = vec![
                ids("input_ids", vec![1, CODEBOOKS, len], codes.to_vec())?,
                flags("audio_mask", vec![1, len], mask)?,
                flags(
                    "attention_mask",
                    vec![1, 1, len, len],
                    vec![true; len * len],
                )?,
            ];
            let mut backbone = self
                .backbone
                .lock()
                .map_err(|_| ReadError::Other("omnivoice: the backbone is poisoned".into()))?;
            let outputs = backbone.run(inputs).map_err(runtime)?;
            let data = output(&outputs, "logits")?;
            let mut out = Vec::with_capacity(CODEBOOKS * frames * VOCAB);
            for book in 0..CODEBOOKS {
                let from = (book * len + (len - frames)) * VOCAB;
                out.extend_from_slice(&data[from..from + frames * VOCAB]);
            }
            Ok(out)
        }

        /// Writes the codes of `text` in `preset`'s voice: `[8][frames]`.
        fn write(
            &self,
            preset: &Preset,
            text: &str,
            speed: f32,
            rng: &mut Rng,
            cancel: &AtomicBool,
            step_done: &mut dyn FnMut(),
        ) -> Result<(Vec<i64>, usize), ReadError> {
            let (style, words) = self.prompt_ids(preset, text)?;
            let reference = preset.frames();
            let frames = target_frames(text, preset.text, reference, speed);
            let head = style.len() + words.len();
            let len = head + reference + frames;
            // The conditioned row: style, words, the voice's codes, the
            // masked answer, each codebook's row alike for the text.
            let mut cond = vec![MASK; CODEBOOKS * len];
            for book in 0..CODEBOOKS {
                let row = &mut cond[book * len..(book + 1) * len];
                row[..style.len()].copy_from_slice(&style);
                row[style.len()..head].copy_from_slice(&words);
                for (at, code) in preset.codes[book * reference..(book + 1) * reference]
                    .iter()
                    .enumerate()
                {
                    row[head + at] = i64::from(*code);
                }
            }
            let mut codes = vec![MASK; CODEBOOKS * frames];
            for take in schedule(frames, STEPS) {
                if cancel.load(Ordering::Relaxed) {
                    return Err(ReadError::Cancelled);
                }
                if take > 0 {
                    let guided = self.logits(&cond, len, head, frames)?;
                    let unguided = self.logits(&codes, frames, 0, frames)?;
                    let (predicted, scores) = predict(&guided, &unguided, frames);
                    unmask(&mut codes, &predicted, &scores, take, rng);
                    for book in 0..CODEBOOKS {
                        cond[book * len + len - frames..(book + 1) * len]
                            .copy_from_slice(&codes[book * frames..(book + 1) * frames]);
                    }
                }
                step_done();
            }
            Ok((codes, frames))
        }

        /// The codec's sound of `codes`, `[8][frames]`.
        fn decode(&self, codes: Vec<i64>, frames: usize) -> Result<Vec<f32>, ReadError> {
            let inputs = vec![ids("codes", vec![1, CODEBOOKS, frames], codes)?];
            let mut decoder = self
                .decoder
                .lock()
                .map_err(|_| ReadError::Other("omnivoice: the decoder is poisoned".into()))?;
            let outputs = decoder.run(inputs).map_err(runtime)?;
            output(&outputs, "audio")
        }

        /// Reads `text` in `preset`'s voice at `speed` (1 the voice's own),
        /// mono samples at [`SAMPLE_RATE`]: a piece at a time, each
        /// finished as the official code finishes a read. `progress` hears
        /// `0..=1` after every step; `cancel` stops at the next.
        pub fn speak(
            &self,
            text: &str,
            preset: &Preset,
            speed: f32,
            cancel: &AtomicBool,
            progress: &mut dyn FnMut(f32),
        ) -> Result<Vec<f32>, ReadError> {
            let pieces = chunks(text);
            if pieces.is_empty() {
                return Err("nothing to say: the text is empty".into());
            }
            let started = std::time::Instant::now();
            let seed = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0x9E37_79B9, |elapsed| elapsed.as_nanos() as u64);
            let mut rng = Rng::new(seed);
            let total = (pieces.len() * STEPS) as f32;
            let mut steps = 0usize;
            let mut samples = Vec::new();
            for piece in &pieces {
                let (codes, frames) =
                    self.write(preset, piece, speed, &mut rng, cancel, &mut || {
                        steps += 1;
                        progress(steps as f32 / total);
                    })?;
                let sound = self.decode(codes, frames)?;
                samples.extend(finish(&sound, preset.rms));
            }
            log::info!(
                "omnivoice: {} piece(s), {:.1}s of speech in {:.1}s",
                pieces.len(),
                samples.len() as f32 / SAMPLE_RATE as f32,
                started.elapsed().as_secs_f32()
            );
            Ok(samples)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: &str = "Энэ цүнх маш хөнгөн, бат бөх, үнэ нь ердөө тавин мянган төгрөг.";

    #[test]
    fn frames_are_reckoned_as_the_official_estimator_reckons_them() {
        // From omnivoice.utils.duration.RuleDurationEstimator, run on the
        // same text, reference and frame counts.
        assert!((total_weight(PRESET_TEXT) - 62.0).abs() < 1e-9);
        assert!((total_weight(ONE) - 52.7).abs() < 1e-9);
        assert_eq!(target_frames(ONE, PRESET_TEXT, 90, 1.0), 76);
        assert_eq!(target_frames("Тийм.", PRESET_TEXT, 90, 1.0), 25);
        assert_eq!(
            target_frames("Xin chào, giá chỉ 199k!", PRESET_TEXT, 84, 1.0),
            44
        );
        assert_eq!(
            target_frames(
                "Одоо захиалбал хүргэлт үнэгүй. Битгий хоцроорой!",
                PRESET_TEXT,
                84,
                1.3
            ),
            44
        );
    }

    #[test]
    fn the_schedule_unmasks_every_code_as_the_official_one_does() {
        assert_eq!(
            schedule(79, 16),
            vec![5, 5, 6, 7, 8, 9, 10, 12, 15, 19, 24, 32, 46, 70, 119, 245]
        );
        assert_eq!(
            schedule(5, 16),
            vec![1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 3, 3, 5, 8, 8]
        );
        for frames in [1, 7, 50, 300] {
            assert_eq!(
                schedule(frames, STEPS).iter().sum::<usize>(),
                frames * CODEBOOKS
            );
        }
    }

    #[test]
    fn the_texts_are_joined_on_one_space() {
        assert_eq!(
            combine(" Сайн. ", "Энэ\r\n  цүнх\t\tмаш."),
            "Сайн. Энэ цүнх маш."
        );
    }

    #[test]
    fn long_text_is_read_in_sentences_that_fit() {
        assert_eq!(
            chunks("Сайн байна уу? Энэ цүнх."),
            vec!["Сайн байна уу? Энэ цүнх."]
        );
        assert_eq!(chunks("Нэг.\nХоёр."), vec!["Нэг. Хоёр."]);
        let long = "Энэ цүнх маш хөнгөн, бат бөх. ".repeat(12);
        let pieces = chunks(&long);
        assert!(pieces.len() > 1);
        assert!(
            pieces
                .iter()
                .all(|piece| piece.chars().count() <= CHUNK_CHARS)
        );
        assert_eq!(pieces.join(" "), long.trim());
        let run_on = "үг ".repeat(100);
        assert!(
            chunks(&run_on)
                .iter()
                .all(|piece| piece.chars().count() <= CHUNK_CHARS)
        );
        assert!(chunks("  \n ").is_empty());
    }

    #[test]
    fn the_voices_are_whole_prompts() {
        for preset in PRESETS {
            assert_eq!(preset.codes.len() % CODEBOOKS, 0);
            assert!(preset.frames() > 50, "{}", preset.name);
            assert!(preset.codes.iter().all(|code| i64::from(*code) < MASK));
            assert_eq!(preset_by_name(preset.name).voice, preset.voice);
        }
        assert!(preset(3200).is_some() && preset(3201).is_some() && preset(3100).is_none());
    }

    fn preset_by_name(name: &str) -> &'static Preset {
        PRESETS.iter().find(|preset| preset.name == name).unwrap()
    }

    #[test]
    fn a_read_is_trimmed_levelled_faded_and_padded() {
        let rate = SAMPLE_RATE as usize;
        // Half a second of quiet, a second of tone, three of quiet, a
        // second of tone, half a second of quiet.
        let tone = |n: usize| (0..n).map(|i| (i as f32 * 0.05).sin() * 0.5);
        let mut sound: Vec<f32> = vec![0.0; rate / 2];
        sound.extend(tone(rate));
        sound.extend(vec![0.0; 3 * rate]);
        sound.extend(tone(rate));
        sound.extend(vec![0.0; rate / 2]);
        let out = finish(&sound, 0.05);
        // 0.1 pad + 0.1 kept + 1 tone + 1 kept of the gap + 1 tone + 0.1
        // kept + 0.1 pad.
        let seconds = out.len() as f32 / rate as f32;
        assert!((seconds - 3.4).abs() < 0.03, "{seconds}");
        assert_eq!(out[0], 0.0);
        assert_eq!(*out.last().unwrap(), 0.0);
        let peak = out.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!((peak - 0.25).abs() < 0.01, "{peak}");
        assert!(finish(&vec![0.0; rate], 0.05).iter().all(|s| *s == 0.0));
    }

    #[test]
    fn the_guided_choice_prefers_what_the_text_makes_likelier() {
        let frames = 1;
        let mut cond = vec![0.0f32; CODEBOOKS * VOCAB];
        let uncond = vec![0.0f32; CODEBOOKS * VOCAB];
        for book in 0..CODEBOOKS {
            cond[book * VOCAB + 7] = 3.0;
            cond[book * VOCAB + MASK as usize] = 9.0;
        }
        let (tokens, scores) = predict(&cond, &uncond, frames);
        assert!(
            tokens.iter().all(|t| *t == 7),
            "the mask is never chosen: {tokens:?}"
        );
        assert!(
            scores[0] > scores[CODEBOOKS - 1],
            "later layers wait: {scores:?}"
        );
        let mut codes = vec![MASK; CODEBOOKS];
        let mut rng = Rng::new(3);
        unmask(&mut codes, &tokens, &scores, 3, &mut rng);
        assert_eq!(codes.iter().filter(|c| **c == 7).count(), 3);
        unmask(&mut codes, &tokens, &scores, 5, &mut rng);
        assert!(codes.iter().all(|c| *c == 7));
    }

    /// The tokenizer gives the ids the official code feeds, and two lines
    /// read back as speech. Needs the folder:
    /// `CONCAT_TTS_OMNIVOICE_DIR=… cargo test -p concat-speech --features omnivoice -- --ignored omnivoice`.
    #[cfg(feature = "omnivoice")]
    #[test]
    #[ignore]
    fn omnivoice_reads_mongolian_from_the_folder() {
        let dir = std::env::var("CONCAT_TTS_OMNIVOICE_DIR").expect("CONCAT_TTS_OMNIVOICE_DIR");
        let dir = std::path::Path::new(&dir);
        assert!(check(dir).is_empty(), "{:?}", check(dir));
        let engine = Engine::load(dir).unwrap();
        let (style, words) = engine
            .prompt_ids(&PRESETS[0], "Энэ цүнх маш хөнгөн.")
            .unwrap();
        // transformers' tokenizer, on the same strings.
        assert_eq!(
            style,
            vec![151669, 151670, 21775, 151671, 151672, 4064, 151673]
        );
        assert_eq!(words[0], 151674);
        assert_eq!(*words.last().unwrap(), 151675);
        assert_eq!(words.len(), 59);
        let cancel = std::sync::atomic::AtomicBool::new(false);
        for preset in PRESETS {
            let mut last = 0.0;
            let samples = engine
                .speak(ONE, preset, 1.0, &cancel, &mut |done| last = done)
                .unwrap();
            let seconds = samples.len() as f32 / SAMPLE_RATE as f32;
            assert!(
                (2.5..6.0).contains(&seconds),
                "{} read {seconds}s",
                preset.name
            );
            assert_eq!(last, 1.0);
            let peak = samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
            assert!(peak > 0.05 && peak <= 1.0, "{peak}");
            if let Ok(out) = std::env::var("CONCAT_TTS_OMNIVOICE_OUT") {
                let path = std::path::Path::new(&out).join(format!("{}.wav", preset.name));
                std::fs::write(&path, crate::tts::wav_bytes(&samples, SAMPLE_RATE)).unwrap();
            }
        }
    }
}
