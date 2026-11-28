// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! A reframe end to end: a wide take made here, placed on a tall timeline,
//! its frames read through the real decoder at the pace the clip plays,
//! the person followed, and the edit landed as one undo step.
//!
//! The take is a figure walking across a dark room, encoded with H.264 as
//! a phone would. A drawn figure is not a person to the selfie model, so
//! the person is found here by brightness in its place
//! ([`concat_host::reframe::look_with`]); everything else - the clip's
//! pace, the decode, the times, the keys, the scale and the command - is
//! what the window and the API run. The model's own look at the take is
//! the last test, which says what it found.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use concat_core::frame::Frame;
use concat_core::time::FrameRate;
use concat_host::media;
use concat_host::reframe::{self, DEAD_ZONE, RATE};
use concat_media::{EncodeOptions, Encoder, FrameSink, RateMode, VideoCodec};
use concat_project::model::{KeyProperty, VideoSettings};
use concat_project::{Command, Editor};
use concat_vision::Segmenter;

const WIDTH: u32 = 384;
const HEIGHT: u32 = 216;
const FPS: u32 = 30;
const SECONDS: f64 = 4.0;

/// Where the figure stands at `time` seconds into the take, as a fraction
/// of its width: still on the left for a second, a walk to the right over
/// two, still again.
fn walk(time: f64) -> f64 {
    0.25 + 0.5 * (time - 1.0).clamp(0.0, 2.0) / 2.0
}

/// The take: a figure - a head over a coloured body - standing at `walk`
/// in a dim room.
fn shoot(path: &Path) {
    let options = EncodeOptions {
        codec: VideoCodec::H264,
        preset: "ultrafast".to_owned(),
        crf: 18,
        rate_mode: RateMode::Vbr,
        bitrate_kbps: 0,
        ten_bit: false,
        color_range: concat_media::ColorRange::Limited,
        hardware: false,
        threads: 0,
        software_only: false,
    };
    let mut encoder = Encoder::create(path, WIDTH, HEIGHT, FrameRate::THIRTY, &options)
        .expect("the linked FFmpeg encodes");
    let frames = (SECONDS * f64::from(FPS)) as u32;
    for index in 0..frames {
        let middle = walk(f64::from(index) / f64::from(FPS)) * f64::from(WIDTH);
        let mut frame = Frame::black(WIDTH, HEIGHT);
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let (px, py) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
                let head = ((px - middle).powi(2) + (py - 50.0).powi(2)).sqrt() < 22.0;
                let body = py > 76.0 && (px - middle).abs() < 34.0 - (py - 76.0) * 0.05;
                let colour = if head {
                    [224, 172, 140, 255]
                } else if body {
                    [200, 60, 70, 255]
                } else {
                    [28, 30, 36, 255]
                };
                frame.set_pixel(x, y, colour);
            }
        }
        encoder.write_frame(&frame).expect("writes a frame");
    }
    encoder.finish().expect("finishes the take");
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir =
            std::env::temp_dir().join(format!("concat-reframe-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("makes the scratch folder");
        Scratch(dir)
    }

    /// The take, shot into this folder.
    fn take(&self) -> String {
        let take = self.0.join("walk.mp4");
        shoot(&take);
        take.to_string_lossy().into_owned()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The take placed on a 9:16 timeline: the editor and the clip's id.
fn on_a_tall_timeline(take: &str) -> (Editor, String) {
    let mut editor = Editor::new();
    editor
        .apply(Command::SetTimelineVideo {
            timeline_id: "TL1".to_owned(),
            video: VideoSettings {
                width: 1080,
                height: 1920,
                ..VideoSettings::default()
            },
        })
        .expect("a tall frame");
    let summary = media::probe(take).expect("probes");
    let media_id = editor
        .apply(Command::AddMedia {
            item: summary.to_new_media(),
        })
        .expect("imports")
        .created_id
        .expect("a media id");
    let clip = editor
        .apply(Command::AddClipAtFirstFree {
            media_id,
            start: 0.0,
        })
        .expect("placed")
        .created_id
        .expect("a clip id");
    (editor, clip)
}

/// The figure's middle across `frame`: the mean column of its bright
/// pixels, or None when it is not there.
fn bright_middle(frame: &Frame) -> Result<Option<f64>, String> {
    let (mut sum, mut count) = (0.0, 0.0);
    for y in 0..frame.height() {
        for x in 0..frame.width() {
            let [r, g, b, _] = frame.pixel(x, y).expect("inside");
            if u32::from(r) + u32::from(g) + u32::from(b) > 300 {
                sum += f64::from(x) + 0.5;
                count += 1.0;
            }
        }
    }
    Ok((count > 0.0).then(|| sum / count / f64::from(frame.width())))
}

#[test]
fn a_figure_walking_across_a_wide_take_is_followed_in_a_tall_frame() {
    let scratch = Scratch::new("walk");
    let take = scratch.take();
    let (mut editor, clip) = on_a_tall_timeline(&take);
    let before = editor.project().clone();
    let shot = reframe::shot(editor.project(), &clip).expect("a wide take to follow");
    assert!(
        shot.enlarges(),
        "a 16:9 take is enlarged to fill a 9:16 frame"
    );

    let mut told = Vec::new();
    let looks = reframe::look_with(
        &shot,
        (96, 54),
        &AtomicBool::new(false),
        &mut |done| told.push(done),
        &mut bright_middle,
    )
    .expect("looks through the take");
    // RATE looks a second of the clip, each where the figure stood then.
    assert!(
        looks.len() as f64 >= SECONDS * RATE,
        "{} looks",
        looks.len()
    );
    for &(time, found) in &looks {
        let found = found.expect("the figure is always there");
        assert!(
            (found - walk(time)).abs() < 0.02,
            "at {time} s: found {found}, stood at {}",
            walk(time)
        );
    }
    assert!(
        told.windows(2).all(|pair| pair[1] >= pair[0]) && told.last() > Some(&0.9),
        "{told:?}"
    );

    let keys = reframe::reframe_keys(&looks, shot.clip.duration, shot.placement);
    assert!(keys.len() >= 2, "the frame follows the walk: {keys:?}");
    editor
        .apply(reframe::reframe_command(&shot, &keys))
        .expect("reframed");
    let placed = editor.project().active().clip(&clip).expect("there");
    assert_eq!(placed.scale, shot.scale);
    // The picture covers the frame from side to side throughout, and the
    // figure shows near the middle: within the dead zone while it stands
    // still and mid-walk, and a little further as it sets off and stops at
    // a brisk walk - the frame eases into a move and out of it rather than
    // jumping, so it sets off a moment early and settles a moment late.
    let width = shot.placement.width();
    let reach = shot.placement.reach();
    for step in 0..=40 {
        let time = SECONDS * f64::from(step) / 40.0;
        let offset = placed.value_at(KeyProperty::OffsetX, time / placed.duration);
        assert!(offset.abs() <= reach + 1e-9, "an edge shows at {time} s");
        let off_middle = offset + (walk(time) - 0.5) * width;
        assert!(
            off_middle.abs() < 0.2,
            "{off_middle} frame widths off the middle at {time} s"
        );
        let settled = time <= 0.4 || (1.6..=2.4).contains(&time) || time >= 3.6;
        assert!(
            !settled || off_middle.abs() < DEAD_ZONE + 0.02,
            "{off_middle} frame widths off the middle at {time} s, standing or mid-walk"
        );
    }
    assert!(editor.undo(), "one undo step");
    assert_eq!(editor.project(), &before);
}

#[test]
fn a_take_played_twice_as_fast_is_looked_at_as_it_plays() {
    let scratch = Scratch::new("fast");
    let take = scratch.take();
    let (mut editor, clip) = on_a_tall_timeline(&take);
    editor
        .apply(Command::SetClipSpeed {
            clip_id: clip.clone(),
            speed: 2.0,
            ripple: false,
        })
        .expect("sped up");
    let shot = reframe::shot(editor.project(), &clip).expect("a shot");
    assert!((shot.clip.duration - SECONDS / 2.0).abs() < 0.05);
    let looks = reframe::look_with(
        &shot,
        (96, 54),
        &AtomicBool::new(false),
        &mut |_| {},
        &mut bright_middle,
    )
    .expect("looks through the take");
    // Still RATE looks a second of the clip as it plays, and the figure at
    // each is where it stood twice as far into the file.
    assert!(
        looks.len() as f64 >= shot.clip.duration * RATE,
        "{}",
        looks.len()
    );
    for &(time, found) in &looks {
        let found = found.expect("there");
        assert!(
            (found - walk(2.0 * time)).abs() < 0.02,
            "at {time} s of the clip: {found}"
        );
    }
}

#[test]
fn looking_stops_when_told_and_a_missing_file_is_a_failure() {
    let scratch = Scratch::new("stop");
    let take = scratch.take();
    let (editor, clip) = on_a_tall_timeline(&take);
    let shot = reframe::shot(editor.project(), &clip).expect("a shot");
    let stop = AtomicBool::new(true);
    let stopped = reframe::look_with(&shot, (96, 54), &stop, &mut |_| {}, &mut bright_middle);
    assert_eq!(stopped, Err(concat_core::Halt::Cancelled));
    let mut gone = shot.clone();
    gone.path = scratch.0.join("gone.mp4").to_string_lossy().into_owned();
    let failed = reframe::look_with(
        &gone,
        (96, 54),
        &AtomicBool::new(false),
        &mut |_| {},
        &mut bright_middle,
    )
    .expect_err("nothing to decode");
    assert!(!failed.is_cancelled(), "{failed}");
}

/// The compiled-in selfie model over the same take: one look per sample,
/// whatever it makes of a drawn figure. What it found is said rather than
/// held to, since a figure is not the person it was trained on; where it
/// does find someone, they are where the figure stood.
#[test]
fn the_selfie_model_looks_through_the_take() {
    let scratch = Scratch::new("model");
    let take = scratch.take();
    let (editor, clip) = on_a_tall_timeline(&take);
    let shot = reframe::shot(editor.project(), &clip).expect("a shot");
    let segmenter = Segmenter::selfie().expect("the compiled-in model loads");
    let looks = reframe::look(&segmenter, &shot, &AtomicBool::new(false), &mut |_| {})
        .expect("looks through the take");
    assert!(looks.len() as f64 >= SECONDS * RATE);
    let found: Vec<(f64, f64)> = looks
        .iter()
        .filter_map(|&(time, centre)| centre.map(|centre| (time, centre)))
        .collect();
    eprintln!(
        "the selfie model found someone in {} of {} looks at a drawn figure",
        found.len(),
        looks.len()
    );
    for (time, centre) in found {
        assert!(
            (centre - walk(time)).abs() < 0.1,
            "at {time} s it found someone at {centre}, the figure stood at {}",
            walk(time)
        );
    }
}
