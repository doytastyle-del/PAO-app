// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! A clip's moves - how it comes on, how it goes off and what it does all
//! along - as the editor sees them: each set by name on its own, as one
//! step and over the clip's keys; refused where there is no such move or
//! no picture to move; shared among the pieces when the clip is cut, held
//! at its ends when it is trimmed, and left with the picture when its
//! sound is detached.

use concat_core::motion::{Cycle, Move};
use serde_json::json;

use crate::commands::{ClipPatch, MotionSlot, NewMedia, TrimEdge};
use crate::model::{ClipLoop, ClipMotion, ClipMove, KeyEase, KeyProperty, MediaKind};
use crate::{Command, CommandError, Editor};

/// A file of `kind` as an import describes it: `seconds` long, and a
/// 1080p picture unless it is a sound.
fn footage(path: &str, kind: MediaKind, seconds: Option<f64>) -> NewMedia {
    let moving = kind == MediaKind::Video;
    let picture = kind != MediaKind::Audio;
    NewMedia {
        path: path.to_owned(),
        name: path.rsplit('/').next().unwrap_or(path).to_owned(),
        duration: seconds,
        kind,
        width: picture.then_some(1920),
        height: picture.then_some(1080),
        frame_rate: moving.then_some(30.0),
        frame_rate_fraction: moving.then(|| "30/1".to_owned()),
        video_codec: moving.then(|| "h264".to_owned()),
        audio_codec: (kind != MediaKind::Image).then(|| "aac".to_owned()),
        has_audio: kind != MediaKind::Image,
        audio_tracks: Vec::new(),
        origin: None,
        color_space: Default::default(),
    }
}

/// An editor with a ten-second video on the first lane at zero: the
/// editor and the clip.
fn reel() -> (Editor, String) {
    let mut editor = Editor::new();
    let media = created(
        &mut editor,
        Command::AddMedia {
            item: footage("/footage/shop.mp4", MediaKind::Video, Some(10.0)),
        },
    );
    let lane = editor.project().active().tracks[0].id.clone();
    let clip = created(
        &mut editor,
        Command::AddClip {
            media_id: media,
            track_id: lane,
            start: 0.0,
            ripple: false,
        },
    );
    (editor, clip)
}

/// The id `command` mints.
fn created(editor: &mut Editor, command: Command) -> String {
    editor
        .apply(command)
        .expect("applies")
        .created_id
        .expect("an id")
}

/// Sets one move of `clip`: whether that changed anything, or why not.
fn animate(
    editor: &mut Editor,
    clip: &str,
    slot: MotionSlot,
    kind: Option<Option<&str>>,
    seconds: Option<f64>,
    amount: Option<f64>,
) -> Result<bool, CommandError> {
    editor
        .apply(Command::SetClipMotion {
            clip_id: clip.to_owned(),
            slot,
            kind: kind.map(|kind| kind.map(str::to_owned)),
            seconds,
            amount,
        })
        .map(|outcome| outcome.applied)
}

/// Puts the move called `name` on `slot` at the length the slot has, or
/// the default.
fn set(editor: &mut Editor, clip: &str, slot: MotionSlot, name: &str) {
    animate(editor, clip, slot, Some(Some(name)), None, None).expect("animates");
}

/// The clip's moves as the document holds them.
fn moves(editor: &Editor, clip: &str) -> Option<ClipMotion> {
    editor
        .project()
        .active()
        .clip(clip)
        .expect("the clip")
        .motion
        .clone()
}

/// An entrance or an exit as the document writes it.
fn moving(kind: &str, seconds: f64) -> Option<ClipMove> {
    Some(ClipMove {
        kind: kind.to_owned(),
        seconds,
    })
}

/// A loop as the document writes it.
fn looping(kind: &str, seconds: f64, amount: f64) -> Option<ClipLoop> {
    Some(ClipLoop {
        kind: kind.to_owned(),
        seconds,
        amount,
    })
}

#[test]
fn each_move_is_set_by_name_on_a_slot_of_its_own() {
    let (mut editor, clip) = reel();
    let fade = Some(Some("fade"));
    animate(&mut editor, &clip, MotionSlot::In, fade, Some(0.7), None).expect("animates");
    let slide = Some(Some("slide-left"));
    animate(&mut editor, &clip, MotionSlot::Out, slide, Some(0.8), None).expect("animates");
    set(&mut editor, &clip, MotionSlot::Loop, "pulse");
    assert_eq!(
        moves(&editor, &clip),
        Some(ClipMotion {
            enter: moving("fade", 0.7),
            exit: moving("slide-left", 0.8),
            cycle: looping("pulse", 1.0, 1.0),
        })
    );

    // Another entrance takes the first one's place and its length, its
    // name read as the engine spells it; the exit and the loop stay.
    set(&mut editor, &clip, MotionSlot::In, " Zoom-In ");
    let motion = moves(&editor, &clip).expect("moves");
    assert_eq!(motion.enter, moving("zoom-in", 0.7));
    assert_eq!(motion.exit, moving("slide-left", 0.8));
    assert_eq!(motion.cycle, looping("pulse", 1.0, 1.0));
}

#[test]
fn leaving_the_name_out_retimes_the_move_there_is() {
    let (mut editor, clip) = reel();
    set(&mut editor, &clip, MotionSlot::In, "pop");
    set(&mut editor, &clip, MotionSlot::Loop, "wiggle");
    assert_eq!(
        animate(&mut editor, &clip, MotionSlot::In, None, Some(1.2), None),
        Ok(true)
    );
    assert_eq!(
        animate(&mut editor, &clip, MotionSlot::Loop, None, None, Some(1.5)),
        Ok(true)
    );
    let motion = moves(&editor, &clip).expect("moves");
    assert_eq!(motion.enter, moving("pop", 1.2));
    assert_eq!(motion.cycle, looping("wiggle", 1.0, 1.5));

    // An empty slot has nothing to retime.
    assert_eq!(
        animate(&mut editor, &clip, MotionSlot::Out, None, Some(2.0), None),
        Ok(false)
    );
    assert_eq!(moves(&editor, &clip).expect("moves").exit, None);
}

#[test]
fn a_null_name_takes_a_move_off_and_the_last_takes_the_motion_with_it() {
    let (mut editor, clip) = reel();
    set(&mut editor, &clip, MotionSlot::In, "fade");
    set(&mut editor, &clip, MotionSlot::Loop, "float");
    assert_eq!(
        animate(&mut editor, &clip, MotionSlot::In, Some(None), None, None),
        Ok(true)
    );
    assert_eq!(
        moves(&editor, &clip),
        Some(ClipMotion {
            cycle: looping("float", 1.0, 1.0),
            ..ClipMotion::default()
        })
    );
    assert_eq!(
        animate(&mut editor, &clip, MotionSlot::Out, Some(None), None, None),
        Ok(false),
        "there was no exit to take off"
    );
    assert_eq!(
        animate(&mut editor, &clip, MotionSlot::Loop, Some(None), None, None),
        Ok(true)
    );
    assert_eq!(moves(&editor, &clip), None);
}

#[test]
fn each_move_set_is_one_undo_step() {
    let (mut editor, clip) = reel();
    let plain = editor.project().clone();
    set(&mut editor, &clip, MotionSlot::In, "slide-up");
    let entering = editor.project().clone();
    set(&mut editor, &clip, MotionSlot::Out, "slide-down");
    assert!(editor.undo());
    assert_eq!(*editor.project(), entering);
    assert!(editor.undo());
    assert_eq!(*editor.project(), plain);
    assert!(editor.redo());
    assert!(editor.redo());
    let motion = moves(&editor, &clip).expect("moves");
    assert_eq!(motion.enter, moving("slide-up", 0.5));
    assert_eq!(motion.exit, moving("slide-down", 0.5));
}

#[test]
fn moves_leave_the_keys_set_by_hand_alone() {
    let (mut editor, clip) = reel();
    // Keys inside the half second an entrance and an exit take, and
    // between them.
    for (property, at, value) in [
        (KeyProperty::Opacity, 0.0, 0.2),
        (KeyProperty::Opacity, 0.02, 1.0),
        (KeyProperty::Scale, 0.5, 1.4),
        (KeyProperty::Scale, 0.99, 1.0),
    ] {
        editor
            .apply(Command::SetClipKey {
                clip_id: clip.clone(),
                property,
                at,
                value,
                ease: KeyEase::IN_OUT,
            })
            .expect("keys");
    }
    let keys = editor
        .project()
        .active()
        .clip(&clip)
        .expect("clip")
        .keys
        .clone();
    set(&mut editor, &clip, MotionSlot::In, "fade");
    set(&mut editor, &clip, MotionSlot::Out, "zoom-out");
    set(&mut editor, &clip, MotionSlot::Loop, "pulse");
    animate(&mut editor, &clip, MotionSlot::In, Some(None), None, None).expect("takes off");
    assert_eq!(
        editor.project().active().clip(&clip).expect("clip").keys,
        keys
    );
}

#[test]
fn a_name_the_slot_has_no_move_by_is_refused_with_the_names_it_has() {
    let (mut editor, clip) = reel();
    set(&mut editor, &clip, MotionSlot::In, "fade");
    let before = editor.project().clone();
    let wiggle = Some(Some("wiggle"));
    let Err(CommandError::CannotAnimate { reason }) =
        animate(&mut editor, &clip, MotionSlot::In, wiggle, None, None)
    else {
        panic!("a loop's name is no entrance's");
    };
    assert!(
        reason.contains("\"wiggle\"") && reason.contains("slide-left") && reason.contains("squash"),
        "{reason}"
    );
    let bounce = Some(Some("bounce"));
    let Err(CommandError::CannotAnimate { reason }) =
        animate(&mut editor, &clip, MotionSlot::Loop, bounce, None, None)
    else {
        panic!("no loop is called bounce");
    };
    assert!(
        reason.contains("pulse") && reason.contains("breathe"),
        "{reason}"
    );
    assert_eq!(*editor.project(), before, "nothing changed");
}

#[test]
fn only_a_clip_with_a_picture_of_its_own_is_animated() {
    let (mut editor, _) = reel();
    let title = created(
        &mut editor,
        Command::AddTextClip {
            track_id: None,
            above: true,
            start: 0.0,
            style: None,
            duration: Some(3.0),
            offset_y: None,
        },
    );
    let shape = created(
        &mut editor,
        Command::AddShapeClip {
            track_id: None,
            above: true,
            start: 0.0,
            style: None,
            duration: Some(3.0),
            name: "Square".to_owned(),
        },
    );
    for clip in [&title, &shape] {
        set(&mut editor, clip, MotionSlot::In, "pop");
        assert_eq!(
            moves(&editor, clip).expect("moves").enter,
            moving("pop", 0.5)
        );
    }

    let voice = created(
        &mut editor,
        Command::AddMedia {
            item: footage("/footage/voice.m4a", MediaKind::Audio, Some(5.0)),
        },
    );
    let sound = created(
        &mut editor,
        Command::AddClipAtFirstFree {
            media_id: voice,
            start: 0.0,
        },
    );
    let layer = created(
        &mut editor,
        Command::AddLayerClip {
            track_id: None,
            start: 0.0,
            duration: Some(2.0),
            effect_id: "concat.warm".to_owned(),
            name: "Warm".to_owned(),
            sound: false,
        },
    );
    let pop = Some(Some("pop"));
    for clip in [&sound, &layer] {
        assert!(
            matches!(
                animate(&mut editor, clip, MotionSlot::In, pop, None, None),
                Err(CommandError::CannotAnimate { .. })
            ),
            "{clip}"
        );
        assert_eq!(moves(&editor, clip), None);
    }
    assert_eq!(
        animate(&mut editor, "c999", MotionSlot::In, pop, None, None),
        Ok(false),
        "an unknown clip is skipped, as a key on one is"
    );
}

#[test]
fn lengths_and_amounts_are_held_to_their_ranges() {
    let (mut editor, clip) = reel();
    let fade = Some(Some("fade"));
    animate(&mut editor, &clip, MotionSlot::In, fade, Some(99.0), None).expect("animates");
    let pulse = Some(Some("pulse"));
    animate(
        &mut editor,
        &clip,
        MotionSlot::Loop,
        pulse,
        Some(0.01),
        Some(7.0),
    )
    .expect("animates");
    let motion = moves(&editor, &clip).expect("moves");
    assert_eq!(motion.enter, moving("fade", 10.0));
    assert_eq!(motion.cycle, looping("pulse", 0.1, 2.0));
    assert_eq!(
        animate(
            &mut editor,
            &clip,
            MotionSlot::Out,
            fade,
            Some(f64::NAN),
            None
        ),
        Err(CommandError::NotANumber)
    );
}

#[test]
fn every_move_the_engine_plays_can_be_set_by_name() {
    let (mut editor, clip) = reel();
    for kind in Move::ALL {
        set(&mut editor, &clip, MotionSlot::In, kind.name());
        set(&mut editor, &clip, MotionSlot::Out, kind.name());
        let engine = moves(&editor, &clip)
            .and_then(|motion| motion.engine())
            .expect("plays");
        assert_eq!(engine.enter.map(|moving| moving.kind), Some(kind));
        assert_eq!(engine.exit.map(|moving| moving.kind), Some(kind));
    }
    for kind in Cycle::ALL {
        set(&mut editor, &clip, MotionSlot::Loop, kind.name());
        let engine = moves(&editor, &clip)
            .and_then(|motion| motion.engine())
            .expect("plays");
        assert_eq!(engine.cycle.map(|looping| looping.kind), Some(kind));
    }
}

#[test]
fn set_clip_motion_reads_from_json_as_an_api_caller_sends_it() {
    let read = |wire| serde_json::from_value::<Command>(wire).expect("parses");
    let Command::SetClipMotion {
        slot,
        kind,
        seconds,
        ..
    } = read(json!({
        "op": "setClipMotion", "clipId": "c1", "slot": "in", "kind": "pop", "seconds": 0.4
    }))
    else {
        panic!("setClipMotion");
    };
    assert_eq!(slot, MotionSlot::In);
    assert_eq!(kind, Some(Some("pop".to_owned())));
    assert_eq!(seconds, Some(0.4));

    let null = read(json!({ "op": "setClipMotion", "clipId": "c1", "slot": "loop", "kind": null }));
    let Command::SetClipMotion { slot, kind, .. } = &null else {
        panic!("setClipMotion");
    };
    assert_eq!(
        (*slot, kind),
        (MotionSlot::Loop, &Some(None)),
        "null takes it off"
    );

    let absent =
        read(json!({ "op": "setClipMotion", "clipId": "c1", "slot": "out", "seconds": 1.0 }));
    let Command::SetClipMotion { kind, .. } = &absent else {
        panic!("setClipMotion");
    };
    assert_eq!(*kind, None, "absent keeps the exit there is");

    for command in [null, absent] {
        let written = serde_json::to_value(&command).expect("writes");
        assert_eq!(read(written), command, "back as it was");
    }
}

#[test]
fn a_split_leaves_the_entrance_with_the_head_and_the_exit_with_the_tail() {
    let (mut editor, clip) = reel();
    set(&mut editor, &clip, MotionSlot::In, "pop");
    set(&mut editor, &clip, MotionSlot::Out, "fade");
    set(&mut editor, &clip, MotionSlot::Loop, "float");
    let tail = created(
        &mut editor,
        Command::SplitClips {
            clip_ids: vec![clip.clone()],
            time: 4.0,
        },
    );
    let float = looping("float", 1.0, 1.0);
    assert_eq!(
        moves(&editor, &clip),
        Some(ClipMotion {
            enter: moving("pop", 0.5),
            exit: None,
            cycle: float.clone(),
        })
    );
    assert_eq!(
        moves(&editor, &tail),
        Some(ClipMotion {
            enter: None,
            exit: moving("fade", 0.5),
            cycle: float.clone(),
        })
    );

    editor
        .apply(Command::MergeClips {
            clip_ids: vec![clip.clone(), tail],
        })
        .expect("merges");
    assert_eq!(
        moves(&editor, &clip),
        Some(ClipMotion {
            enter: moving("pop", 0.5),
            exit: moving("fade", 0.5),
            cycle: float,
        }),
        "the whole comes on and goes off again"
    );
}

#[test]
fn a_piece_left_with_no_move_has_no_motion() {
    let (mut editor, clip) = reel();
    set(&mut editor, &clip, MotionSlot::In, "zoom-in");
    let tail = created(
        &mut editor,
        Command::SplitClips {
            clip_ids: vec![clip.clone()],
            time: 4.0,
        },
    );
    assert_eq!(moves(&editor, &tail), None);
    assert_eq!(
        moves(&editor, &clip).expect("moves").enter,
        moving("zoom-in", 0.5)
    );
}

#[test]
fn a_freeze_frame_holds_still_between_a_head_that_comes_on_and_a_tail_that_goes_off() {
    let (mut editor, clip) = reel();
    set(&mut editor, &clip, MotionSlot::In, "slide-right");
    set(&mut editor, &clip, MotionSlot::Out, "zoom-out");
    set(&mut editor, &clip, MotionSlot::Loop, "sway");
    let still = created(
        &mut editor,
        Command::FreezeFrame {
            clip_id: clip.clone(),
            time: 4.0,
            duration: Some(1.0),
            still: Some(footage("/footage/still.jpg", MediaKind::Image, None)),
        },
    );
    let tail = editor
        .project()
        .active()
        .clips
        .iter()
        .find(|piece| piece.id != clip && piece.id != still)
        .expect("the tail")
        .id
        .clone();
    let sway = looping("sway", 1.0, 1.0);
    assert_eq!(
        moves(&editor, &clip),
        Some(ClipMotion {
            enter: moving("slide-right", 0.5),
            exit: None,
            cycle: sway.clone(),
        })
    );
    assert_eq!(moves(&editor, &still), None);
    assert_eq!(
        moves(&editor, &tail),
        Some(ClipMotion {
            enter: None,
            exit: moving("zoom-out", 0.5),
            cycle: sway,
        })
    );
}

#[test]
fn cutting_the_silences_out_brings_the_clip_on_once_and_takes_it_off_once() {
    let (mut editor, clip) = reel();
    set(&mut editor, &clip, MotionSlot::In, "rise");
    set(&mut editor, &clip, MotionSlot::Out, "drop");
    set(&mut editor, &clip, MotionSlot::Loop, "heartbeat");
    editor
        .apply(Command::KeepSpans {
            clip_id: clip,
            spans: vec![(0.5, 2.0), (3.0, 5.0), (6.0, 9.5)],
            ripple: true,
        })
        .expect("keeps");
    let mut pieces: Vec<(f64, Option<ClipMotion>)> = editor
        .project()
        .active()
        .clips
        .iter()
        .map(|piece| (piece.start, piece.motion.clone()))
        .collect();
    pieces.sort_by(|a, b| a.0.total_cmp(&b.0));
    let beat = looping("heartbeat", 1.0, 1.0);
    let motions: Vec<Option<ClipMotion>> = pieces.into_iter().map(|(_, motion)| motion).collect();
    assert_eq!(
        motions,
        vec![
            Some(ClipMotion {
                enter: moving("rise", 0.5),
                exit: None,
                cycle: beat.clone(),
            }),
            Some(ClipMotion {
                enter: None,
                exit: None,
                cycle: beat.clone(),
            }),
            Some(ClipMotion {
                enter: None,
                exit: moving("drop", 0.5),
                cycle: beat,
            }),
        ]
    );
}

#[test]
fn a_trimmed_clip_still_comes_on_at_its_new_start_and_goes_off_at_its_new_end() {
    let (mut editor, clip) = reel();
    set(&mut editor, &clip, MotionSlot::In, "fade");
    set(&mut editor, &clip, MotionSlot::Out, "fade");
    for (edge, delta) in [(TrimEdge::Start, 2.0), (TrimEdge::End, -3.0)] {
        editor
            .apply(Command::TrimClip {
                clip_id: clip.clone(),
                edge,
                delta,
                ripple: false,
            })
            .expect("trims");
    }
    let trimmed = editor.project().active().clip(&clip).expect("the clip");
    let length = trimmed.duration;
    assert!((length - 5.0).abs() < 1e-9, "{length}");
    // Moves are held from the clip's ends, so unlike keys at the cut-away
    // ends they are still there, at the ends the trim left.
    let motion = trimmed
        .motion
        .as_ref()
        .and_then(ClipMotion::engine)
        .expect("plays");
    assert_eq!(
        motion.pose_at(0.0, length).opacity,
        0.0,
        "fades on from nothing"
    );
    assert_eq!(
        motion.pose_at(length / 2.0, length).opacity,
        1.0,
        "whole between"
    );
    assert_eq!(
        motion.pose_at(length, length).opacity,
        0.0,
        "fades off to nothing"
    );
}

/// A sound detached by an earlier version kept its picture's moves, which
/// `timeline_read` lists: null takes them off, as a patch of its `motion`
/// would, while a move is still neither set on it nor retimed.
#[test]
fn a_move_a_sound_was_left_with_is_taken_off() {
    let (mut editor, _) = reel();
    let voice = created(
        &mut editor,
        Command::AddMedia {
            item: footage("/footage/voice.m4a", MediaKind::Audio, Some(5.0)),
        },
    );
    let sound = created(
        &mut editor,
        Command::AddClipAtFirstFree {
            media_id: voice,
            start: 0.0,
        },
    );
    editor
        .apply(Command::UpdateClip {
            clip_id: sound.clone(),
            patch: ClipPatch {
                motion: Some(Some(ClipMotion {
                    enter: moving("pop", 0.5),
                    cycle: looping("float", 1.0, 1.0),
                    ..ClipMotion::default()
                })),
                ..ClipPatch::default()
            },
        })
        .expect("patches");
    let pop = Some(Some("pop"));
    assert!(
        matches!(
            animate(&mut editor, &sound, MotionSlot::In, pop, None, None),
            Err(CommandError::CannotAnimate { .. })
        ),
        "a move is not set on a sound"
    );
    assert!(
        matches!(
            animate(&mut editor, &sound, MotionSlot::In, None, Some(1.0), None),
            Err(CommandError::CannotAnimate { .. })
        ),
        "nor retimed there"
    );
    assert_eq!(
        animate(&mut editor, &sound, MotionSlot::In, Some(None), None, None),
        Ok(true)
    );
    assert_eq!(
        animate(&mut editor, &sound, MotionSlot::Out, Some(None), None, None),
        Ok(false),
        "there was no exit to take off"
    );
    assert_eq!(
        animate(
            &mut editor,
            &sound,
            MotionSlot::Loop,
            Some(None),
            None,
            None
        ),
        Ok(true)
    );
    assert_eq!(moves(&editor, &sound), None);
}

#[test]
fn a_detached_sound_leaves_the_moves_with_the_picture() {
    let (mut editor, clip) = reel();
    set(&mut editor, &clip, MotionSlot::In, "pop");
    let sound = created(
        &mut editor,
        Command::DetachAudio {
            clip_id: clip.clone(),
        },
    );
    assert_eq!(moves(&editor, &sound), None);
    assert_eq!(
        moves(&editor, &clip).expect("moves").enter,
        moving("pop", 0.5)
    );
}
