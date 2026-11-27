// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! Cutting a clip down to stretches of its source - the speech of a take
//! spoken to camera - as the editor sees it: where the pieces land, what
//! they carry, what a ripple and linkage do to the rest, and what is
//! refused.

use crate::commands::{ClipPatch, NewMedia};
use crate::model::MediaKind;
use crate::{Command, CommandError, Editor};

const CLOSE: f64 = 1e-9;

fn recording(path: &str, seconds: f64) -> NewMedia {
    NewMedia {
        path: path.to_owned(),
        name: path.rsplit('/').next().unwrap_or(path).to_owned(),
        duration: Some(seconds),
        kind: MediaKind::Video,
        width: Some(1920),
        height: Some(1080),
        frame_rate: Some(30.0),
        frame_rate_fraction: Some("30/1".to_owned()),
        video_codec: Some("h264".to_owned()),
        audio_codec: Some("aac".to_owned()),
        has_audio: true,
        audio_tracks: Vec::new(),
        origin: None,
        color_space: Default::default(),
    }
}

/// An editor with a ten-second take on the first lane at zero: the
/// editor, the take's media, its lane, and the clip.
fn take() -> (Editor, String, String, String) {
    let mut editor = Editor::new();
    let media = editor
        .apply(Command::AddMedia {
            item: recording("/footage/talk.mp4", 10.0),
        })
        .expect("adds")
        .created_id
        .expect("id");
    let lane = editor.project().active().tracks[0].id.clone();
    let clip = add(&mut editor, &media, &lane, 0.0);
    (editor, media, lane, clip)
}

fn add(editor: &mut Editor, media: &str, lane: &str, start: f64) -> String {
    editor
        .apply(Command::AddClip {
            media_id: media.to_owned(),
            track_id: lane.to_owned(),
            start,
            ripple: false,
        })
        .expect("adds")
        .created_id
        .expect("id")
}

fn keep(editor: &mut Editor, clip: &str, spans: &[(f64, f64)], ripple: bool) {
    editor
        .apply(Command::KeepSpans {
            clip_id: clip.to_owned(),
            spans: spans.to_vec(),
            ripple,
        })
        .expect("keeps");
}

/// (start, duration, source start) of every clip on `lane`, in order.
fn on(editor: &Editor, lane: &str) -> Vec<(f64, f64, f64)> {
    let mut clips: Vec<_> = editor
        .project()
        .active()
        .clips
        .iter()
        .filter(|clip| clip.track_id == lane)
        .map(|clip| (clip.start, clip.duration, clip.source_start))
        .collect();
    clips.sort_by(|a, b| a.0.total_cmp(&b.0));
    clips
}

fn assert_near(got: &[(f64, f64, f64)], want: &[(f64, f64, f64)]) {
    assert_eq!(got.len(), want.len(), "{got:?} against {want:?}");
    for (got, want) in got.iter().zip(want) {
        assert!(
            (got.0 - want.0).abs() < CLOSE
                && (got.1 - want.1).abs() < CLOSE
                && (got.2 - want.2).abs() < CLOSE,
            "{got:?} against {want:?}"
        );
    }
}

#[test]
fn rippled_pieces_close_up_from_the_clips_start() {
    let (mut editor, _, lane, clip) = take();
    keep(&mut editor, &clip, &[(1.0, 3.0), (5.0, 9.0)], true);
    assert_near(&on(&editor, &lane), &[(0.0, 2.0, 1.0), (2.0, 4.0, 5.0)]);
    let clips = &editor.project().active().clips;
    assert_eq!(clips[0].id, clip, "the first piece keeps the clip's id");
}

#[test]
fn without_a_ripple_each_piece_stays_where_it_played() {
    let (mut editor, _, lane, clip) = take();
    keep(&mut editor, &clip, &[(1.0, 3.0), (5.0, 9.0)], false);
    assert_near(&on(&editor, &lane), &[(1.0, 2.0, 1.0), (5.0, 4.0, 5.0)]);
}

#[test]
fn a_ripple_pulls_the_clips_behind_up_by_what_went() {
    let (mut editor, media, lane, clip) = take();
    let behind = add(&mut editor, &media, &lane, 10.0);
    keep(&mut editor, &clip, &[(1.0, 3.0), (5.0, 9.0)], true);
    let next = editor
        .project()
        .active()
        .clip(&behind)
        .expect("still there");
    assert!((next.start - 6.0).abs() < CLOSE, "{}", next.start);
}

#[test]
fn a_faster_clip_keeps_shorter_pieces() {
    let (mut editor, _, lane, clip) = take();
    editor
        .apply(Command::SetClipSpeed {
            clip_id: clip.clone(),
            speed: 2.0,
            ripple: false,
        })
        .expect("speeds up");
    keep(&mut editor, &clip, &[(1.0, 3.0), (5.0, 9.0)], true);
    assert_near(&on(&editor, &lane), &[(0.0, 1.0, 1.0), (1.0, 2.0, 5.0)]);
}

#[test]
fn every_piece_carries_the_clips_look_and_sound() {
    let (mut editor, _, _, clip) = take();
    editor
        .apply(Command::UpdateClip {
            clip_id: clip.clone(),
            patch: ClipPatch {
                volume: Some(0.42),
                name: Some("Talk".to_owned()),
                ..ClipPatch::default()
            },
        })
        .expect("patches");
    let whole = editor.project().active().clip(&clip).expect("clip").clone();
    keep(&mut editor, &clip, &[(1.0, 3.0), (5.0, 9.0)], true);
    let clips = &editor.project().active().clips;
    assert_eq!(clips.len(), 2);
    for piece in clips.iter() {
        assert_eq!(piece.volume, whole.volume);
        assert_eq!(piece.name, whole.name);
        assert_eq!(piece.media_id, whole.media_id);
        assert_eq!(piece.filters, whole.filters);
    }
    assert_ne!(clips[0].id, clips[1].id);
}

#[test]
fn one_undo_puts_the_whole_clip_back() {
    let (mut editor, media, lane, clip) = take();
    add(&mut editor, &media, &lane, 10.0);
    let before = editor.project().clone();
    keep(&mut editor, &clip, &[(1.0, 3.0), (5.0, 9.0)], true);
    assert_ne!(*editor.project(), before);
    editor.undo();
    assert_eq!(*editor.project(), before);
}

#[test]
fn touching_spans_make_one_piece_and_slivers_are_dropped() {
    let (mut editor, _, lane, clip) = take();
    keep(
        &mut editor,
        &clip,
        &[(1.0, 2.0), (2.0, 3.0), (6.0, 6.001), (7.0, 8.0)],
        true,
    );
    assert_near(&on(&editor, &lane), &[(0.0, 2.0, 1.0), (2.0, 1.0, 7.0)]);
}

#[test]
fn nothing_to_keep_or_everything_kept_changes_nothing() {
    let (mut editor, _, _, clip) = take();
    let before = editor.project().clone();
    for spans in [vec![], vec![(0.0, 10.0)], vec![(0.0, 4.0), (4.0, 10.0)]] {
        let outcome = editor
            .apply(Command::KeepSpans {
                clip_id: clip.clone(),
                spans,
                ripple: true,
            })
            .expect("a no-op, not an error");
        assert!(!outcome.applied);
        assert_eq!(*editor.project(), before);
    }
}

#[test]
fn an_unknown_clip_changes_nothing() {
    let (mut editor, _, _, _) = take();
    let before = editor.project().clone();
    let outcome = editor
        .apply(Command::KeepSpans {
            clip_id: "no-such-clip".to_owned(),
            spans: vec![(1.0, 2.0)],
            ripple: true,
        })
        .expect("a no-op, not an error");
    assert!(!outcome.applied);
    assert_eq!(*editor.project(), before);
}

#[test]
fn a_stretch_outside_the_clip_is_refused() {
    let (mut editor, _, _, clip) = take();
    let before = editor.project().clone();
    for spans in [vec![(8.0, 12.0)], vec![(-1.0, 2.0)], vec![(3.0, 2.0)]] {
        let refused = editor.apply(Command::KeepSpans {
            clip_id: clip.clone(),
            spans,
            ripple: true,
        });
        assert!(
            matches!(refused, Err(CommandError::CannotKeepSpans { .. })),
            "{refused:?}"
        );
        assert_eq!(*editor.project(), before);
    }
}

#[test]
fn other_lanes_stay_put_without_linkage_and_follow_with_it() {
    let (mut editor, media, lane, clip) = take();
    editor
        .apply(Command::AddTrack { bottom: false })
        .expect("adds a lane");
    let other_lane = editor
        .project()
        .active()
        .tracks
        .iter()
        .find(|track| track.id != lane)
        .expect("a second lane")
        .id
        .clone();
    let over = add(&mut editor, &media, &other_lane, 9.5);
    let timeline_id = editor.project().active().id.clone();

    editor
        .apply(Command::SetTimelineLinkage {
            timeline_id: timeline_id.clone(),
            on: false,
        })
        .expect("linkage off");
    keep(&mut editor, &clip, &[(1.0, 3.0), (5.0, 9.0)], true);
    let stayed = editor.project().active().clip(&over).expect("there");
    assert!((stayed.start - 9.5).abs() < CLOSE, "{}", stayed.start);
    editor.undo();

    editor
        .apply(Command::SetTimelineLinkage {
            timeline_id,
            on: true,
        })
        .expect("linkage on");
    let main_is_the_takes = editor.project().active().background_lane() == Some(lane.as_str());
    keep(&mut editor, &clip, &[(1.0, 3.0), (5.0, 9.0)], true);
    let moved = editor.project().active().clip(&over).expect("there");
    if main_is_the_takes {
        // Four seconds went before 9.5: one at the head, two between, and
        // the half-second from nine that it started inside counts up to it.
        assert!((moved.start - 6.0).abs() < CLOSE, "{}", moved.start);
    } else {
        assert!((moved.start - 9.5).abs() < CLOSE, "{}", moved.start);
    }
}

#[test]
fn a_clip_whose_sound_is_detached_is_refused() {
    let (mut editor, _, _, clip) = take();
    editor
        .apply(Command::DetachAudio {
            clip_id: clip.clone(),
        })
        .expect("detaches");
    let refused = editor.apply(Command::KeepSpans {
        clip_id: clip,
        spans: vec![(1.0, 3.0)],
        ripple: true,
    });
    assert!(
        matches!(refused, Err(CommandError::CannotKeepSpans { .. })),
        "{refused:?}"
    );
}

#[test]
fn keep_spans_reads_from_json_as_an_api_caller_sends_it() {
    let command: Command = serde_json::from_value(serde_json::json!({
        "op": "keepSpans",
        "clipId": "c1",
        "spans": [[1.0, 3.0], [5.0, 9.0]],
        "ripple": true,
    }))
    .expect("parses");
    assert!(matches!(command, Command::KeepSpans { ripple: true, .. }));
}
