// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! Where a clip's sound is speech, for cutting the silences out of a take
//! spoken to camera, and for ducking music under the voices over it.
//!
//! The speech is Silero's, the same detector the captions are timed by
//! (`transcribe::speech_spans`), heard over the stretch of the file the
//! clip shows. [`keep_spans`] turns what it heard into what to keep: the
//! speech with a little air either side, the pauses too short to notice
//! left in. The cut itself is the project's `keepSpans` edit, which takes
//! these spans as they come. [`speech_of_voices`] hears every clip playing
//! with one being ducked and says where on the timeline they speak, for
//! `concat_host::duck` to dip the clip under.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use concat_core::Halt;
use concat_host::AppDirs;
use concat_host::duck::Voice;
use concat_media::{AudioDecoder, AudioOptions, SampleFormat};

use crate::transcribe::{SAMPLE_RATE, cpu_backend, speech_spans};

/// A pause shorter than this is part of the speech: cut, the words would
/// run into each other.
pub const MIN_SILENCE: f64 = 0.4;

/// Air kept before and after each stretch of speech, so a word's first
/// and last sounds are not clipped where Silero's edges are tight.
pub const PAD: f64 = 0.1;

/// A stretch kept shorter than this is a click or a breath, not speech.
const SHORTEST: f64 = 0.1;

/// The stretch of a file to listen to: what one clip shows of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Listen {
    /// The file.
    pub path: PathBuf,
    /// Which of its audio streams, when it has several.
    pub audio_stream: Option<u32>,
    /// Where the clip's stretch starts in the file, in seconds.
    pub source_start: f64,
    /// How long the stretch is, in seconds of the file.
    pub window: f64,
}

/// The stretches of `listen` that are speech, in seconds of the file.
/// Empty when it is silence throughout, or has no sound. An error when the
/// detector cannot run, rather than an answer that would cut the take.
pub fn speech_spans_of(
    dirs: &AppDirs,
    listen: &Listen,
    cancel: &AtomicBool,
) -> Result<Vec<(f64, f64)>, Halt> {
    // Before anything of ggml's runs: a backend it cannot find is an
    // abort, not an error (see `cpu_backend`).
    cpu_backend()?;
    let mut decoder = AudioDecoder::open(
        &listen.path,
        &AudioOptions {
            start: Some(listen.source_start),
            duration: Some(listen.window),
            filters: Vec::new(),
            rate: SAMPLE_RATE,
            channels: 1,
            format: SampleFormat::F32,
            stream: listen.audio_stream.map(|index| index as usize),
            stretch: None,
        },
    )
    .map_err(|error| error.to_string())?;
    let samples = decoder.collect_f32().map_err(|error| error.to_string())?;
    if cancel.load(Ordering::Relaxed) {
        return Err(Halt::Cancelled);
    }
    if samples.is_empty() {
        return Ok(Vec::new());
    }
    // Two hardware threads left to the window and playback, as captions
    // leave them.
    let threads = std::thread::available_parallelism()
        .map(|count| count.get().saturating_sub(2).clamp(1, 8))
        .unwrap_or(4);
    let heard = speech_spans(dirs, &samples, threads)
        .ok_or_else(|| Halt::from("the voice detector could not run"))?;
    Ok(heard
        .into_iter()
        .map(|(start, end)| (listen.source_start + start, listen.source_start + end))
        .collect())
}

/// Where `voices` - the clips heard with one being ducked - speak, in
/// timeline seconds: the stretch of each one's file heard as
/// [`speech_spans_of`] hears it, and put back where it plays. An error when
/// any of them cannot be heard, rather than dips that miss a voice.
pub fn speech_of_voices(
    dirs: &AppDirs,
    voices: &[Voice],
    cancel: &AtomicBool,
) -> Result<Vec<(f64, f64)>, Halt> {
    let mut speech = Vec::new();
    for voice in voices {
        let listen = Listen {
            path: PathBuf::from(&voice.path),
            audio_stream: voice.audio_stream,
            source_start: voice.source_start,
            window: voice.window,
        };
        speech.extend(voice.on_timeline(&speech_spans_of(dirs, &listen, cancel)?));
    }
    Ok(speech)
}

/// What to keep of `window` (`[start, end]`, file seconds) given the
/// `speech` heard in it: each stretch of speech with `pad` seconds either
/// side, cut to the window; stretches whose pause between is shorter than
/// `min_silence` joined, the pause left in; anything kept shorter than a
/// tenth of a second dropped. When nothing is speech the whole window is
/// kept: a take with no voice is not cut away to nothing.
pub fn keep_spans(
    speech: &[(f64, f64)],
    window: (f64, f64),
    min_silence: f64,
    pad: f64,
) -> Vec<(f64, f64)> {
    let (from, to) = window;
    let mut padded: Vec<(f64, f64)> = speech
        .iter()
        .filter(|(start, end)| end > start)
        .map(|&(start, end)| ((start - pad).max(from), (end + pad).min(to)))
        .filter(|(start, end)| end > start)
        .collect();
    padded.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut kept: Vec<(f64, f64)> = Vec::with_capacity(padded.len());
    for (start, end) in padded {
        match kept.last_mut() {
            Some(last) if start - last.1 < min_silence => last.1 = last.1.max(end),
            _ => kept.push((start, end)),
        }
    }
    kept.retain(|(start, end)| end - start >= SHORTEST);
    if kept.is_empty() {
        return vec![window];
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLOSE: f64 = 1e-9;

    fn near(got: &[(f64, f64)], want: &[(f64, f64)]) -> bool {
        got.len() == want.len()
            && got
                .iter()
                .zip(want)
                .all(|(a, b)| (a.0 - b.0).abs() < CLOSE && (a.1 - b.1).abs() < CLOSE)
    }

    #[test]
    fn a_short_pause_stays_in_and_a_long_one_goes() {
        let speech = [(1.0, 2.0), (2.3, 3.0), (5.0, 6.0)];
        let kept = keep_spans(&speech, (0.0, 10.0), 0.4, 0.0);
        assert!(near(&kept, &[(1.0, 3.0), (5.0, 6.0)]), "{kept:?}");
    }

    #[test]
    fn padding_is_kept_either_side_and_cut_to_the_window() {
        let speech = [(0.05, 1.0), (4.0, 9.95)];
        let kept = keep_spans(&speech, (0.0, 10.0), 0.4, 0.1);
        assert!(near(&kept, &[(0.0, 1.1), (3.9, 10.0)]), "{kept:?}");
    }

    #[test]
    fn padding_that_closes_a_pause_joins_the_stretches() {
        // 0.5 s apart, but 0.3 s once each side has its 0.1 s of air.
        let speech = [(1.0, 2.0), (2.5, 3.0)];
        let kept = keep_spans(&speech, (0.0, 10.0), 0.4, 0.1);
        assert!(near(&kept, &[(0.9, 3.1)]), "{kept:?}");
    }

    #[test]
    fn a_click_is_not_kept() {
        let speech = [(1.0, 1.05), (4.0, 6.0)];
        let kept = keep_spans(&speech, (0.0, 10.0), 0.4, 0.0);
        assert!(near(&kept, &[(4.0, 6.0)]), "{kept:?}");
    }

    #[test]
    fn no_speech_keeps_the_whole_take() {
        assert_eq!(keep_spans(&[], (2.0, 12.0), 0.4, 0.1), [(2.0, 12.0)]);
        // Only a click: still nothing worth cutting the take down to.
        assert_eq!(
            keep_spans(&[(5.0, 5.02)], (2.0, 12.0), 0.4, 0.0),
            [(2.0, 12.0)]
        );
    }

    #[test]
    fn the_window_need_not_start_at_zero() {
        let speech = [(11.0, 12.0), (15.0, 16.0)];
        let kept = keep_spans(&speech, (10.0, 20.0), 0.4, 0.1);
        assert!(near(&kept, &[(10.9, 12.1), (14.9, 16.1)]), "{kept:?}");
    }

    /// A sound file of digital silence, `seconds` long, at 16 kHz mono.
    fn silent_wav(path: &std::path::Path, seconds: u32) {
        let rate = SAMPLE_RATE;
        let samples = rate * seconds;
        let mut bytes = Vec::with_capacity(44 + samples as usize * 2);
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + samples * 2).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&rate.to_le_bytes());
        bytes.extend_from_slice(&(rate * 2).to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&(samples * 2).to_le_bytes());
        bytes.resize(44 + samples as usize * 2, 0);
        std::fs::write(path, bytes).expect("writes the wav");
    }

    #[test]
    fn silence_throughout_is_no_speech() {
        let scratch =
            std::env::temp_dir().join(format!("concat-silence-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&scratch);
        std::fs::create_dir_all(&scratch).expect("scratch");
        let wav = scratch.join("silence.wav");
        silent_wav(&wav, 10);
        let dirs = AppDirs::under(&scratch);
        let listen = Listen {
            path: wav,
            audio_stream: None,
            source_start: 0.0,
            window: 10.0,
        };
        let heard = speech_spans_of(&dirs, &listen, &AtomicBool::new(false)).expect("listens");
        assert!(heard.is_empty(), "{heard:?}");
        let _ = std::fs::remove_dir_all(&scratch);
    }

    /// Speech made by macOS's own voice, with two seconds of silence laid
    /// in the middle: the silence is outside every stretch heard. Ignored:
    /// it needs `say`, which only a Mac has, and nothing from it is kept.
    #[test]
    #[ignore = "needs macOS `say`"]
    fn the_silence_in_the_middle_of_a_take_is_heard_as_silence() {
        let scratch =
            std::env::temp_dir().join(format!("concat-silence-say-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&scratch);
        std::fs::create_dir_all(&scratch).expect("scratch");
        let say = |text: &str, name: &str| {
            let path = scratch.join(name);
            let status = std::process::Command::new("say")
                .args(["-o"])
                .arg(&path)
                .args(["--data-format=LEI16@16000", text])
                .status()
                .expect("runs say");
            assert!(status.success());
            path
        };
        let first = say("This is the first half of the take.", "a.wav");
        let second = say("And this is the second half of it.", "b.wav");
        let gap = scratch.join("gap.wav");
        silent_wav(&gap, 2);
        let take = scratch.join("take.wav");
        let status = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y"])
            .arg("-i")
            .arg(&first)
            .arg("-i")
            .arg(&gap)
            .arg("-i")
            .arg(&second)
            .args(["-filter_complex", "[0:a][1:a][2:a]concat=n=3:v=0:a=1"])
            .arg(&take)
            .status()
            .expect("runs ffmpeg");
        assert!(status.success());
        let first_len = {
            let bytes = std::fs::metadata(&first).expect("a.wav").len();
            (bytes.saturating_sub(44)) as f64 / f64::from(SAMPLE_RATE * 2)
        };
        let dirs = AppDirs::under(&scratch);
        let listen = Listen {
            path: take,
            audio_stream: None,
            source_start: 0.0,
            window: first_len + 2.0 + 4.0,
        };
        let heard = speech_spans_of(&dirs, &listen, &AtomicBool::new(false)).expect("listens");
        assert!(!heard.is_empty());
        // The laid-in silence, give or take 0.3 s of the detector's edges.
        let (quiet_from, quiet_to) = (first_len + 0.3, first_len + 1.7);
        for &(start, end) in &heard {
            assert!(
                end <= quiet_from || start >= quiet_to,
                "{start}..{end} runs into the silence at {quiet_from}..{quiet_to}: {heard:?}"
            );
        }
        let _ = std::fs::remove_dir_all(&scratch);
    }
}
