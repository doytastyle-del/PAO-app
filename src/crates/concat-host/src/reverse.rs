// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah

//! Reverse: the span a clip covers of a media file, written backwards,
//! once.
//!
//! Playing a file backwards live means seeking to every frame in turn,
//! and each seek is a decode from the keyframe before it: choppy at best,
//! and wrong where a seek lands short of its frame. So a reverse is not
//! played, it is written. The span the clip covers is read forwards once,
//! turned round, and put in the project's cache as a file of its own,
//! picture and sound, which the clip then shows like any other file. The
//! import is never touched; the bin keeps it.
//!
//! Turning a span round without holding it whole - a minute of 4K is
//! tens of gigabytes of pixels - takes two passes. The first reads the
//! span forwards in runs of a few hundred megabytes, writes each run
//! backwards into a segment of its own, and moves on. The second reads
//! the segments last to first into the copy. Every frame is decoded and
//! encoded twice, the segments near-losslessly, and nothing is sought but
//! the span's start. The sound goes through the mixer's own graph with
//! `areverse`, which holds the span's samples - a few hundred megabytes
//! an hour - and is muxed in beside the picture.
//!
//! One job at a time through a [`SingleFlight`], like every long job the
//! host runs. The copy is named after the file's path, size and
//! modification time and the span it covers, so a file replaced on disk
//! gets a fresh one and the same span asked for twice gets the one
//! already there.

use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use concat_core::{Frame, FrameRate, Halt, Rational};
use concat_media::audio::{AudioClip, mix_to_file_until, mux_until};
use concat_media::{
    DecodeOptions, Decoder, EncodeOptions, Encoder, FrameSink, FrameSource, RateMode, VideoCodec,
};

use crate::jobs::SingleFlight;

/// What one reverse covers.
#[derive(Clone, Debug)]
pub struct ReverseRequest {
    /// The media file to read.
    pub media_path: String,
    /// A sound clip: no picture to turn, only the samples.
    pub audio_only: bool,
    /// Seconds into the file where the span begins.
    pub start: f64,
    /// Seconds of the file the span covers.
    pub duration: f64,
    /// Where the copy goes; see [`target_for`].
    pub target: PathBuf,
}

/// The reverse service: the one-job slot.
pub struct Reversers {
    gate: Arc<SingleFlight>,
}

/// Pixels a run of frames may hold before it is written out as a segment:
/// a hundred-odd frames of 1080p, a couple of dozen of 4K.
const RUN_BYTES: usize = 384 << 20;

/// Where the reversed copy of `media`'s span lives under `project`: in
/// the cache, named by the file's path, size and modification time and
/// the span in milliseconds. None for a file that cannot be stat'ed,
/// which cannot be read either.
pub fn target_for(
    project: &Path,
    media: &str,
    start: f64,
    duration: f64,
    audio_only: bool,
) -> Option<PathBuf> {
    let meta = std::fs::metadata(media).ok()?;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    media.hash(&mut hasher);
    meta.len().hash(&mut hasher);
    if let Ok(modified) = meta.modified()
        && let Ok(since) = modified.duration_since(std::time::UNIX_EPOCH)
    {
        since.as_secs().hash(&mut hasher);
    }
    let extension = if audio_only { "m4a" } else { "mp4" };
    Some(project.join("cache").join(format!(
        "reverse-{:016x}-{}-{}.{extension}",
        hasher.finish(),
        (start * 1000.0).round() as u64,
        (duration * 1000.0).round() as u64
    )))
}

impl Default for Reversers {
    fn default() -> Self {
        Self::new()
    }
}

impl Reversers {
    /// A service with its slot free.
    pub fn new() -> Reversers {
        Reversers {
            gate: Arc::new(SingleFlight::new()),
        }
    }

    /// Whether a reverse is running.
    pub fn is_busy(&self) -> bool {
        self.gate.is_busy()
    }

    /// Asks the running reverse to stop after the frame in hand, whoever
    /// started it. A caller sharing the slot with another stops its own
    /// by the flag it began it on ([`Reversers::reverse_stopped_by`])
    /// instead.
    pub fn cancel(&self) {
        self.gate.cancel();
    }

    /// Writes the copy `request` asks for, or finds it already written.
    /// Blocks until done, so run it on its own thread; `progress` is
    /// called with a fraction as it goes. Returns where the copy is.
    pub fn reverse(
        &self,
        request: &ReverseRequest,
        progress: &mut dyn FnMut(f32),
    ) -> Result<PathBuf, Halt> {
        self.reverse_stopped_by(request, progress, Arc::new(AtomicBool::new(false)))
    }

    /// [`Reversers::reverse`], stopped by `stop` as well: a flag the caller
    /// made for this run alone and keeps - an API's job's own, which
    /// stopping that job raises, waiting its turn or running - so two
    /// callers sharing the slot, a window and the API's server, each stop
    /// only what they started. [`Reversers::cancel`] raises it too while
    /// the run holds the slot. One raised before the run holds the slot
    /// ends it there, with nothing written and nobody else's run refused
    /// on its account.
    pub fn reverse_stopped_by(
        &self,
        request: &ReverseRequest,
        progress: &mut dyn FnMut(f32),
        stop: Arc<AtomicBool>,
    ) -> Result<PathBuf, Halt> {
        if stop.load(Ordering::Relaxed) {
            return Err(Halt::Cancelled);
        }
        if request.target.is_file() {
            return Ok(request.target.clone());
        }
        if !request.start.is_finite() || !request.duration.is_finite() || request.duration <= 0.0 {
            return Err("nothing to reverse".into());
        }
        let job = self.gate.begin_with("reverse", stop)?;
        // Raised between the look above and the claim.
        if job.cancelled() {
            return Err(Halt::Cancelled);
        }
        if let Some(folder) = request.target.parent() {
            std::fs::create_dir_all(folder)
                .map_err(|error| format!("{}: {error}", folder.display()))?;
        }
        progress(0.0);
        if request.audio_only {
            sound(request, &job)?;
        } else {
            footage(request, &job, progress)?;
        }
        Ok(request.target.clone())
    }
}

/// The span as the mixer sees it, with `chain` on it.
fn span_clip(request: &ReverseRequest, chain: &str) -> AudioClip {
    AudioClip {
        path: PathBuf::from(&request.media_path),
        stream: None,
        start: 0.0,
        duration: request.duration,
        source_start: request.start,
        speed: 1.0,
        tempo: Vec::new(),
        preserve_pitch: true,
        volume: 1.0,
        volume_curve: concat_core::animate::Track::new(Vec::new()),
        fade_in: 0.0,
        fade_out: 0.0,
        filter_chain: chain.to_owned(),
    }
}

/// A partial file moved into place, or cleared away with the error.
fn land(partial: &Path, target: &Path, written: Result<(), Halt>) -> Result<(), Halt> {
    match written {
        Ok(()) => std::fs::rename(partial, target)
            .map_err(|error| format!("{}: {error}", target.display()).into()),
        Err(error) => {
            let _ = std::fs::remove_file(partial);
            Err(error)
        }
    }
}

/// The span's sound, backwards, into `partial`: the mixer's graph with
/// `areverse` on it, stopped by `job`'s flag. `areverse` holds the whole
/// span before it gives a sample back; the mixer asks the flag as it reads
/// the span in as well as as it writes, and takes away what it had of
/// `partial` once stopped.
fn reversed_sound(
    request: &ReverseRequest,
    job: &crate::jobs::Job,
    partial: &Path,
) -> Result<(), Halt> {
    mix_to_file_until(
        &[span_clip(request, "areverse")],
        &[],
        request.duration,
        partial,
        &|| job.cancelled(),
    )
    .map_err(Halt::from)
}

/// The span's sound, backwards, as a file of its own.
fn sound(request: &ReverseRequest, job: &crate::jobs::Job) -> Result<(), Halt> {
    let partial = request.target.with_extension("part.m4a");
    let written = reversed_sound(request, job, &partial);
    land(&partial, &request.target, written)
}

/// The span's picture, backwards, with its sound beside it when the file
/// has any. Written under partial names and moved into place only when
/// whole, so a copy that is there is a copy that is complete.
fn footage(
    request: &ReverseRequest,
    job: &crate::jobs::Job,
    progress: &mut dyn FnMut(f32),
) -> Result<(), Halt> {
    let info = concat_media::probe(&request.media_path).map_err(|error| error.to_string())?;
    let video = info
        .video
        .as_ref()
        .ok_or_else(|| "no video stream".to_owned())?;
    let rate = video.frame_rate;
    // About how many frames the span holds, for the readout and for a
    // container that keeps no clock.
    let expected = (request.duration * rate.fps().as_f64()).max(1.0);
    // Even sides, which the encoder wants: a stray pixel at the right or
    // bottom is cropped rather than the whole copy refused.
    let width = video.width & !1;
    let height = video.height & !1;
    if width == 0 || height == 0 {
        return Err("the picture is too small to reverse".into());
    }
    let end = request.start + request.duration;
    let partial_video = request.target.with_extension("part.mp4");

    // Pass one: the span forwards, in runs, each run written backwards as
    // a segment of its own.
    let start = Rational::approximate(request.start).unwrap_or(Rational::ZERO);
    let options = DecodeOptions::default()
        .in_software()
        .threaded(2)
        .starting_at(start);
    let mut decoder =
        Decoder::open(&request.media_path, &options).map_err(|error| error.to_string())?;
    let frame_bytes = width as usize * height as usize * concat_core::frame::BYTES_PER_PIXEL;
    let run = (RUN_BYTES / frame_bytes.max(1)).clamp(2, 240);
    let mut segments: Vec<PathBuf> = Vec::new();
    let mut held: Vec<Frame> = Vec::with_capacity(run);
    let mut count = 0u64;
    let passes = (|| -> Result<(), Halt> {
        loop {
            if job.cancelled() {
                return Err(Halt::Cancelled);
            }
            let Some(frame) = decoder.next_frame().map_err(|error| error.to_string())? else {
                break;
            };
            // The span's end by the frame's own clock where the container
            // keeps one, and by count where it does not.
            let past = match decoder.position() {
                Some(at) => at.as_f64() >= end,
                None => count as f64 >= expected,
            };
            if past {
                break;
            }
            held.push(crate::enhance::crop(&frame, width, height));
            count += 1;
            if held.len() >= run {
                write_segment(request, &mut segments, &mut held, rate)?;
            }
            progress((0.5 * count as f64 / expected).min(0.5) as f32);
        }
        if !held.is_empty() {
            write_segment(request, &mut segments, &mut held, rate)?;
        }
        if segments.is_empty() {
            return Err("the span holds no frames".into());
        }

        // Pass two: the segments last to first, into the copy.
        let mut encoder = Encoder::create(&partial_video, width, height, rate, &copy_options())
            .map_err(|error| error.to_string())?;
        let mut written = 0u64;
        let encoded = (|| -> Result<(), Halt> {
            for segment in segments.iter().rev() {
                let mut reader =
                    Decoder::open(segment, &DecodeOptions::default().in_software().threaded(2))
                        .map_err(|error| error.to_string())?;
                while let Some(frame) = reader.next_frame().map_err(|error| error.to_string())? {
                    if job.cancelled() {
                        return Err(Halt::Cancelled);
                    }
                    encoder
                        .write_frame(&frame)
                        .map_err(|error| error.to_string())?;
                    written += 1;
                    progress((0.5 + 0.5 * written as f64 / count.max(1) as f64).min(0.99) as f32);
                }
            }
            encoder.finish().map_err(|error| error.to_string())?;
            Ok(())
        })();
        if let Err(error) = encoded {
            let _ = std::fs::remove_file(&partial_video);
            return Err(error);
        }
        Ok(())
    })();
    for segment in &segments {
        let _ = std::fs::remove_file(segment);
    }
    passes?;

    // The sound, when the file has any, backwards beside the picture.
    if info.audio.is_none() {
        land(&partial_video, &request.target, Ok(()))?;
        return Ok(());
    }
    let partial_audio = request.target.with_extension("part.m4a");
    let partial_muxed = request.target.with_extension("muxed.part.mp4");
    let muxed = reversed_sound(request, job, &partial_audio).and_then(|()| {
        mux_until(&partial_video, &partial_audio, &partial_muxed, &|| {
            job.cancelled()
        })
        .map_err(Halt::from)
    });
    let _ = std::fs::remove_file(&partial_video);
    let _ = std::fs::remove_file(&partial_audio);
    land(&partial_muxed, &request.target, muxed)?;
    Ok(())
}

/// The run in `held`, backwards, as the next segment; the run is emptied
/// either way.
fn write_segment(
    request: &ReverseRequest,
    segments: &mut Vec<PathBuf>,
    held: &mut Vec<Frame>,
    rate: FrameRate,
) -> Result<(), String> {
    let path = request
        .target
        .with_extension(format!("seg{:04}.part.mp4", segments.len()));
    let Some(first) = held.first() else {
        return Ok(());
    };
    let (width, height) = (first.width(), first.height());
    let written = Encoder::create(&path, width, height, rate, &segment_options())
        .and_then(|mut encoder| {
            for frame in held.iter().rev() {
                encoder.write_frame(frame)?;
            }
            encoder.finish()
        })
        .map_err(|error| error.to_string());
    held.clear();
    match written {
        Ok(()) => {
            segments.push(path);
            Ok(())
        }
        Err(error) => {
            let _ = std::fs::remove_file(&path);
            Err(error)
        }
    }
}

/// A segment lives minutes and is read once: the working codec at a
/// quality nothing is lost through.
fn segment_options() -> EncodeOptions {
    EncodeOptions {
        codec: VideoCodec::WORKING,
        preset: "ultrafast".to_owned(),
        crf: 8,
        rate_mode: RateMode::Vbr,
        bitrate_kbps: 0,
        ten_bit: false,
        color_range: concat_media::ColorRange::Limited,
        hardware: false,
        threads: 2,
        software_only: false,
    }
}

/// The copy the timeline reads for as long as the project lives:
/// near-transparent quality, as the enhanced copy is written, on the
/// machine's own encoder as an export is - several times x264's speed at
/// the same picture.
fn copy_options() -> EncodeOptions {
    EncodeOptions {
        codec: VideoCodec::H264,
        preset: "medium".to_owned(),
        crf: 16,
        rate_mode: RateMode::Vbr,
        bitrate_kbps: 0,
        ten_bit: false,
        color_range: concat_media::ColorRange::Limited,
        hardware: true,
        threads: 2,
        software_only: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_copy_is_named_after_the_file_and_the_span() {
        let dir = std::env::temp_dir().join(format!("concat-reverse-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let media = dir.join("clip.mp4");
        std::fs::write(&media, b"not really").expect("write");
        let media = media.to_string_lossy().into_owned();
        let project = dir.join("project");
        let span = target_for(&project, &media, 1.5, 4.0, false).expect("named");
        assert!(span.starts_with(project.join("cache")));
        assert!(
            span.to_string_lossy().ends_with("-1500-4000.mp4"),
            "{span:?}"
        );
        assert_eq!(
            target_for(&project, &media, 1.5, 4.0, false),
            Some(span.clone())
        );
        assert_ne!(
            target_for(&project, &media, 2.0, 4.0, false),
            Some(span.clone())
        );
        let sound = target_for(&project, &media, 1.5, 4.0, true).expect("named");
        assert!(sound.to_string_lossy().ends_with(".m4a"), "{sound:?}");
        assert_eq!(
            target_for(
                &project,
                &dir.join("gone.mp4").to_string_lossy(),
                0.0,
                1.0,
                false
            ),
            None
        );
        // A file with different bytes is a different copy.
        std::fs::write(&media, b"not really, but longer").expect("write");
        assert_ne!(target_for(&project, &media, 1.5, 4.0, false), Some(span));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_run_is_sized_to_the_frame() {
        let hd = RUN_BYTES / (1920 * 1080 * 4);
        let uhd = RUN_BYTES / (3840 * 2160 * 4);
        assert!(hd > uhd && uhd >= 2, "{hd} {uhd}");
        assert_eq!((RUN_BYTES / (7680 * 4320 * 4)).clamp(2, 240), 3);
    }

    /// A second of grey picture, 64 by 32 at thirty frames a second, as an
    /// MP4 at `path`.
    fn grey_second(path: &Path) {
        let mut encoder =
            Encoder::create(path, 64, 32, FrameRate::THIRTY, &EncodeOptions::default())
                .expect("encodes");
        for _ in 0..30 {
            let mut frame = Frame::black(64, 32);
            frame.fill([120, 120, 120, 255]);
            encoder.write_frame(&frame).expect("writes");
        }
        encoder.finish().expect("finishes");
    }

    /// A second of silence, 16 kHz mono, as a WAV at `path`.
    fn silent_second(path: &Path) {
        let data: u32 = 16_000 * 2;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        for field in [16u32.to_le_bytes(), [1, 0, 1, 0], 16_000u32.to_le_bytes()] {
            bytes.extend_from_slice(&field);
        }
        bytes.extend_from_slice(&32_000u32.to_le_bytes());
        bytes.extend_from_slice(&[2, 0, 16, 0]);
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data.to_le_bytes());
        bytes.resize(44 + data as usize, 0);
        std::fs::write(path, bytes).expect("writes the wav");
    }

    /// A reverse whose flag was raised before it began writes nothing and
    /// says it was cancelled, not refused, even while another's run holds
    /// the slot - which it leaves running.
    #[test]
    fn a_reverse_stopped_before_it_begins_takes_nothing() {
        let dir = tempfile::tempdir().expect("scratch");
        let request = ReverseRequest {
            media_path: dir.path().join("take.mp4").to_string_lossy().into_owned(),
            audio_only: false,
            start: 0.0,
            duration: 1.0,
            target: dir.path().join("cache").join("reverse.mp4"),
        };
        let reversers = Reversers::new();
        let stop = Arc::new(AtomicBool::new(true));
        let stopped = reversers.reverse_stopped_by(
            &request,
            &mut |_| panic!("nothing is written"),
            Arc::clone(&stop),
        );
        assert_eq!(stopped, Err(Halt::Cancelled));
        assert!(!reversers.is_busy(), "the slot was never taken");
        assert!(!dir.path().join("cache").exists(), "nothing was written");

        let theirs = reversers.gate.begin("reverse").expect("the slot is free");
        let stopped = reversers.reverse_stopped_by(&request, &mut |_| {}, stop);
        assert_eq!(stopped, Err(Halt::Cancelled), "cancelled, not refused");
        assert!(!theirs.cancelled(), "the other run goes on");
    }

    /// A span stopped once it holds the slot - here, as it says it has
    /// begun - ends as cancelled, picture or sound, and leaves nothing in
    /// the cache: no copy, no segment, no partial. The slot is free again
    /// for whoever shares it.
    #[test]
    fn a_span_stopped_as_it_begins_leaves_nothing_behind() {
        let dir = tempfile::tempdir().expect("scratch");
        let picture = dir.path().join("take.mp4");
        grey_second(&picture);
        let sound = dir.path().join("take.wav");
        silent_second(&sound);
        let cache = dir.path().join("cache");
        let reversers = Reversers::new();
        for (media, audio_only, copy) in [
            (&picture, false, "reverse.mp4"),
            (&sound, true, "reverse.m4a"),
        ] {
            let request = ReverseRequest {
                media_path: media.to_string_lossy().into_owned(),
                audio_only,
                start: 0.0,
                duration: 1.0,
                target: cache.join(copy),
            };
            let stop = Arc::new(AtomicBool::new(false));
            let raise = Arc::clone(&stop);
            let stopped = reversers.reverse_stopped_by(
                &request,
                &mut |_| raise.store(true, Ordering::Relaxed),
                stop,
            );
            assert_eq!(stopped, Err(Halt::Cancelled), "{copy}");
            assert!(!reversers.is_busy(), "{copy}: the slot is free again");
            let left: Vec<_> = std::fs::read_dir(&cache)
                .expect("the cache")
                .flatten()
                .map(|entry| entry.file_name())
                .collect();
            assert!(left.is_empty(), "{copy}: {left:?}");
        }
    }
}
