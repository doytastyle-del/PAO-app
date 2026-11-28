// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! A sound clip ducked under the speech over it: music that dips while
//! someone speaks and comes back up between, as keys on its level. The one
//! way a duck is worked out, for every caller - the window's clip menu and
//! an agent through the API - so it sounds the same whoever asked for it.
//!
//! [`voices`] says what to listen to: the stretch of every other clip with
//! sound that plays with the one being ducked. The hearing is the voice
//! detector's, a layer up (`concat_speech::silence::speech_of_voices`), and
//! [`Voice::on_timeline`] puts what it heard back where it plays.
//! [`duck_keys`] turns that speech into keys on the clip's level, and
//! [`duck_command`] lands them in place of the level's keys it had, as one
//! undo step.

use concat_project::Command;
use concat_project::model::{Clip, ClipKey, ClipKind, KEY_EPSILON, KeyEase, KeyProperty, Project};
use concat_project::speed;

/// The level a clip dips to under speech, a gain like its volume: about
/// -12 dB, low enough for the words to carry over the music and high enough
/// for the music to go on being heard under them.
pub const LEVEL: f64 = 0.25;

/// How long before each stretch of speech the dip starts, in seconds: the
/// music is down by the first word.
pub const ATTACK: f64 = 0.15;

/// How long the music takes to come back up after a stretch of speech, in
/// seconds: slow enough that it does not pump between two sentences.
pub const RELEASE: f64 = 0.4;

/// A stretch of a clip shorter than this, in seconds, is not listened to:
/// too little sound for the detector to tell speech in.
const SHORTEST: f64 = 0.05;

/// How far and how fast a duck dips.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dip {
    /// The level under speech, a gain like the clip's volume (1 plays it as
    /// recorded). Never above the clip's own volume.
    pub level: f64,
    /// Seconds the dip starts before each stretch of speech.
    pub attack: f64,
    /// Seconds the level takes to come back up after one.
    pub release: f64,
}

impl Default for Dip {
    fn default() -> Dip {
        Dip {
            level: LEVEL,
            attack: ATTACK,
            release: RELEASE,
        }
    }
}

impl Dip {
    /// Whether this dip takes a clip playing at `own`, its volume, any
    /// lower: one already at or under the level has nothing to duck.
    pub fn lowers(&self, own: f64) -> bool {
        own.is_finite() && own > self.level.max(0.0)
    }
}

/// The keys on a clip's level that duck it under `speech`, stretches of
/// timeline seconds in any order: from `own` - the clip's own volume - down
/// to the dip's level over its attack before each stretch, held there to
/// the stretch's end, and back up over its release after. Stretches too
/// close for the level to come back up between them are one dip.
///
/// `clip` is the clip's start and length on the timeline, and each key's
/// `at` a fraction of that length; a dip running over either end of the
/// clip is cut there at the level it has reached. Two keys a hair apart are
/// one to the editor ([`KEY_EPSILON`] of the clip), so on a long clip no
/// ramp or dip is shorter than that. Nothing is ever louder than `own`, a
/// level at or above it dips nothing, and no speech over the clip is no
/// keys.
pub fn duck_keys(speech: &[(f64, f64)], clip: (f64, f64), own: f64, dip: Dip) -> Vec<ClipKey> {
    let (start, length) = clip;
    let end = start + length;
    let numbers = [start, length, own, dip.level, dip.attack, dip.release];
    if !numbers.iter().all(|number| number.is_finite()) || length <= 0.0 || !dip.lowers(own) {
        return Vec::new();
    }
    let low = dip.level.max(0.0);
    // The nearest two keys may be and still be two, with a little to spare.
    let width = KEY_EPSILON * length * 1.05;
    let attack = dip.attack.max(width);
    let release = dip.release.max(width);
    let mut stretches: Vec<(f64, f64)> = speech
        .iter()
        .filter(|(from, to)| from.is_finite() && to.is_finite() && to > from)
        .map(|&(from, to)| (from, to.max(from + width)))
        .collect();
    stretches.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut dips: Vec<(f64, f64)> = Vec::with_capacity(stretches.len());
    for (from, to) in stretches {
        match dips.last_mut() {
            // Back up and down again in less than a key's width: one dip.
            Some(last) if from - attack - (last.1 + release) < width => last.1 = last.1.max(to),
            _ => dips.push((from, to)),
        }
    }
    // The corners of the level's line, in timeline seconds, of every dip
    // that reaches into the clip.
    let corners: Vec<(f64, f64)> = dips
        .into_iter()
        .filter(|&(from, to)| to + release > start && from - attack < end)
        .flat_map(|(from, to)| {
            [
                (from - attack, own),
                (from, low),
                (to, low),
                (to + release, own),
            ]
        })
        .collect();
    let mut keys: Vec<(f64, f64)> = corners
        .iter()
        .copied()
        .filter(|&(time, _)| (start..=end).contains(&time))
        .collect();
    // A dip under way as the clip starts or ends is cut there at the level
    // it has reached, unless a corner within a key's width of that end
    // stands for it.
    let head = level_on(&corners, start, own);
    if head < own && keys.first().is_none_or(|&(time, _)| time - start >= width) {
        keys.insert(0, (start, head));
    }
    let tail = level_on(&corners, end, own);
    if tail < own && keys.last().is_none_or(|&(time, _)| end - time >= width) {
        keys.push((end, tail));
    }
    keys.into_iter()
        .map(|(time, value)| ClipKey {
            property: KeyProperty::Volume,
            at: ((time - start) / length).clamp(0.0, 1.0),
            value: value.clamp(0.0, own),
            ease: KeyEase::LINEAR,
        })
        .collect()
}

/// The keys that duck `clip` under `speech`, minding a level it already
/// rides: where its volume has keys of its own - a fade, a ride, an earlier
/// duck - the dip is laid over them, the lower of the two at every moment,
/// so the ride stays wherever the speech does not take it lower. A clip with
/// no volume keys ducks from its volume, as [`duck_keys`] does. None when
/// the dip lowers nothing: no speech over the clip, or a level already at or
/// under the dip's wherever the speech is.
pub fn duck_clip(speech: &[(f64, f64)], clip: &Clip, dip: Dip) -> Vec<ClipKey> {
    if !clip.is_keyed(KeyProperty::Volume) {
        return duck_keys(speech, (clip.start, clip.duration), clip.volume, dip);
    }
    // The ride, its eases cut into the straight pieces the export plays
    // them as, so every stretch between two points below is straight.
    let ride = clip.track_on(KeyProperty::Volume).resample(12);
    let ride_keys = ride.keys();
    let top = loudest(clip);
    // The dip as a ceiling: at `top` away from speech, down over each
    // attack, at the level under the words, back up over each release.
    let ceiling = duck_keys(speech, (clip.start, clip.duration), top, dip);
    if ceiling.is_empty() {
        return Vec::new();
    }
    let ride_at = |at: f64| ride.value_at(at, clip.volume);
    let ceiling_at = |at: f64| line_at(&ceiling, at, top);
    let mut times: Vec<f64> = ride_keys
        .iter()
        .map(|key| key.at)
        .chain(ceiling.iter().map(|key| key.at))
        .chain([0.0, 1.0])
        .filter(|at| (0.0..=1.0).contains(at))
        .collect();
    times.sort_by(f64::total_cmp);
    times.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    // Where the ride and the ceiling cross between two points, the lower of
    // the two turns a corner too.
    let mut points: Vec<f64> = Vec::with_capacity(times.len() * 2);
    for pair in times.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        points.push(a);
        let (gap_a, gap_b) = (ride_at(a) - ceiling_at(a), ride_at(b) - ceiling_at(b));
        if gap_a * gap_b < 0.0 {
            points.push(a + (b - a) * gap_a / (gap_a - gap_b));
        }
    }
    points.extend(times.last());
    let lowered = points.iter().any(|&at| ceiling_at(at) < ride_at(at) - 1e-6);
    if !lowered {
        return Vec::new();
    }
    // The lower line, without the points that only continue a straight
    // stretch, and none nearer the last kept than the editor keeps apart.
    let width = KEY_EPSILON * 1.05;
    let line: Vec<(f64, f64)> = points
        .iter()
        .map(|&at| (at, ride_at(at).min(ceiling_at(at)).max(0.0)))
        .collect();
    let mut kept: Vec<(f64, f64)> = Vec::with_capacity(line.len());
    for (index, &(at, value)) in line.iter().enumerate() {
        let straight = match (kept.last(), line.get(index + 1)) {
            (Some(&(t0, v0)), Some(&(t1, v1))) if t1 > t0 => {
                (v0 + (v1 - v0) * (at - t0) / (t1 - t0) - value).abs() < 1e-6
            }
            _ => false,
        };
        let crowded = kept.last().is_some_and(|&(t0, _)| at - t0 < width) && index + 1 < line.len();
        if !straight && !crowded {
            kept.push((at, value));
        }
    }
    kept.into_iter()
        .map(|(at, value)| ClipKey {
            property: KeyProperty::Volume,
            at,
            value,
            ease: KeyEase::LINEAR,
        })
        .collect()
}

/// The loudest `clip` plays: its volume, or the highest of the keys its
/// volume rides on. What a dip has to be under to lower it at all.
pub fn loudest(clip: &Clip) -> f64 {
    clip.track_on(KeyProperty::Volume)
        .keys()
        .iter()
        .map(|key| key.value)
        .fold(clip.volume, f64::max)
}

/// How many dips the keys of [`duck_clip`] make on `clip`: those its
/// ceiling made under the speech.
pub fn dips_on(speech: &[(f64, f64)], clip: &Clip, dip: Dip) -> usize {
    let top = loudest(clip);
    dips(
        &duck_keys(speech, (clip.start, clip.duration), top, dip),
        top,
    )
}

/// The level `keys` (in `at` order) give at `at`: the first key's before
/// it, the last's after it, and straight between neighbours; `rest` with no
/// keys.
fn line_at(keys: &[ClipKey], at: f64, rest: f64) -> f64 {
    let (Some(first), Some(last)) = (keys.first(), keys.last()) else {
        return rest;
    };
    if at <= first.at {
        return first.value;
    }
    if at >= last.at {
        return last.value;
    }
    for pair in keys.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if at <= b.at {
            if b.at <= a.at {
                return b.value;
            }
            return a.value + (b.value - a.value) * (at - a.at) / (b.at - a.at);
        }
    }
    last.value
}

/// The level the line through `corners`, in time order, is at at `time`:
/// `own` before the first corner and after the last, and straight between
/// neighbours.
fn level_on(corners: &[(f64, f64)], time: f64, own: f64) -> f64 {
    match corners.first() {
        Some(&(first, _)) if time > first => {}
        _ => return own,
    }
    for pair in corners.windows(2) {
        let ((from, was), (to, will)) = (pair[0], pair[1]);
        if time <= to {
            if to <= from {
                return will;
            }
            return was + (will - was) * (time - from) / (to - from);
        }
    }
    own
}

/// How many times `keys` take the level below `own`: what a person is told
/// a duck did.
pub fn dips(keys: &[ClipKey], own: f64) -> usize {
    let mut count = 0;
    let mut down = false;
    for key in keys {
        let below = key.value < own;
        if below && !down {
            count += 1;
        }
        down = below;
    }
    count
}

/// The edit that puts `keys`, from [`duck_keys`], on clip `clip_id`'s level
/// in place of whatever keys the level had, as one undo step.
pub fn duck_command(clip_id: &str, keys: &[ClipKey]) -> Command {
    let clear = Command::ClearClipKeys {
        clip_id: clip_id.to_owned(),
        property: KeyProperty::Volume,
    };
    let set = keys.iter().map(|key| Command::SetClipKey {
        clip_id: clip_id.to_owned(),
        property: KeyProperty::Volume,
        at: key.at,
        value: key.value,
        ease: key.ease,
    });
    Command::Batch {
        commands: std::iter::once(clear).chain(set).collect(),
    }
}

/// A clip with sound that plays with the clip being ducked: the stretch of
/// its file that plays meanwhile, to listen to for speech, and the clip as
/// it was, to put what is heard back where it plays.
#[derive(Clone, Debug, PartialEq)]
pub struct Voice {
    /// The file.
    pub path: String,
    /// Which of the file's audio streams the clip plays.
    pub audio_stream: Option<u32>,
    /// Where the stretch starts in the file, in seconds.
    pub source_start: f64,
    /// How long the stretch is, in seconds of the file.
    pub window: f64,
    /// The clip.
    clip: Clip,
}

impl Voice {
    /// `heard` - stretches of the file in its own seconds, as the voice
    /// detector gives them - where they play on the timeline, cut to the
    /// stretch listened to.
    pub fn on_timeline(&self, heard: &[(f64, f64)]) -> Vec<(f64, f64)> {
        let clip = &self.clip;
        let place = |second: f64| clip.start + offset_of(clip, second - clip.source_start);
        heard
            .iter()
            .map(|&(from, to)| {
                (
                    from.max(self.source_start),
                    to.min(self.source_start + self.window),
                )
            })
            .filter(|(from, to)| to > from)
            .map(|(from, to)| (place(from), place(to)))
            .collect()
    }
}

/// How far into `clip`, in timeline seconds, it has played `consumed`
/// seconds of its file: [`speed::source_consumed`] the other way round,
/// found by halving, a speed curve's map having no inverse of its own.
pub(crate) fn offset_of(clip: &Clip, consumed: f64) -> f64 {
    let (mut low, mut high) = (0.0, clip.duration);
    for _ in 0..50 {
        let middle = 0.5 * (low + high);
        if speed::source_consumed(clip, middle) < consumed {
            low = middle;
        } else {
            high = middle;
        }
    }
    0.5 * (low + high)
}

/// The clips heard with clip `clip_id` of the active timeline, or within
/// `reach` seconds of it either side (`(before, after)`: the release and
/// the attack, which carry a dip past its speech): every other video or
/// sound clip whose sound reaches the mix, with the stretch of its file
/// that plays then. Empty for a clip that is not there, and for one
/// nothing plays with.
pub fn voices(project: &Project, clip_id: &str, reach: (f64, f64)) -> Vec<Voice> {
    let timeline = project.active();
    let Some(ducked) = timeline.clip(clip_id) else {
        return Vec::new();
    };
    let from = ducked.start - reach.0.max(0.0);
    let to = ducked.start + ducked.duration + reach.1.max(0.0);
    timeline
        .clips
        .iter()
        .filter(|clip| clip.id != ducked.id && heard(project, clip))
        .filter_map(|clip| {
            let media = project.media_by_id(&clip.media_id)?;
            let first = clip.start.max(from);
            let last = (clip.start + clip.duration).min(to);
            if last - first < SHORTEST {
                return None;
            }
            let opening = speed::source_consumed(clip, first - clip.start);
            let closing = speed::source_consumed(clip, last - clip.start);
            Some(Voice {
                path: media.path.clone(),
                audio_stream: clip.audio_stream,
                source_start: clip.source_start + opening,
                window: closing - opening,
                clip: Clip::clone(clip),
            })
        })
        .collect()
}

/// Whether `clip`'s own sound reaches the mix: a sound clip, or a video
/// whose file has sound, that is not muted, not on a muted lane, not at
/// nothing, and does not have its voice taken out.
fn heard(project: &Project, clip: &Clip) -> bool {
    let sounding = match clip.kind {
        ClipKind::Audio => true,
        ClipKind::Video => project
            .media_by_id(&clip.media_id)
            .is_some_and(|media| media.has_audio),
        _ => false,
    };
    let lane_muted = project
        .active()
        .track(&clip.track_id)
        .is_some_and(|track| track.muted);
    sounding
        && !lane_muted
        && clip.muted != Some(true)
        && (clip.volume > 0.0 || clip.is_keyed(KeyProperty::Volume))
        && clip.voice.is_none_or(|mix| mix.voice > 0.0)
}

#[cfg(test)]
mod tests {
    use concat_project::Editor;
    use concat_project::commands::{ClipPatch, NewMedia, TrackFlag};
    use concat_project::model::{MediaKind, SpeedPoint, VoiceMix};

    use super::*;

    const CLOSE: f64 = 1e-9;

    /// `keys` as (seconds into a clip `length` long, value) pairs, for
    /// reading.
    fn timed(keys: &[ClipKey], length: f64) -> Vec<(f64, f64)> {
        keys.iter()
            .map(|key| (key.at * length, key.value))
            .collect()
    }

    fn near(got: &[(f64, f64)], want: &[(f64, f64)]) -> bool {
        got.len() == want.len()
            && got
                .iter()
                .zip(want)
                .all(|(a, b)| (a.0 - b.0).abs() < CLOSE && (a.1 - b.1).abs() < CLOSE)
    }

    #[test]
    fn a_stretch_of_speech_dips_the_level_with_a_ramp_either_side() {
        let keys = duck_keys(&[(5.0, 8.0)], (0.0, 20.0), 1.0, Dip::default());
        let want = [(4.85, 1.0), (5.0, 0.25), (8.0, 0.25), (8.4, 1.0)];
        assert!(near(&timed(&keys, 20.0), &want), "{keys:?}");
        assert!(keys.iter().all(|key| key.property == KeyProperty::Volume));
        assert_eq!(dips(&keys, 1.0), 1);
    }

    #[test]
    fn keys_are_fractions_of_a_clip_that_need_not_start_at_zero() {
        let keys = duck_keys(&[(15.0, 18.0)], (10.0, 20.0), 1.0, Dip::default());
        let ats: Vec<f64> = keys.iter().map(|key| key.at).collect();
        let want = [4.85 / 20.0, 5.0 / 20.0, 8.0 / 20.0, 8.4 / 20.0];
        assert!(
            ats.iter()
                .zip(want)
                .all(|(got, want)| (got - want).abs() < CLOSE),
            "{ats:?}"
        );
    }

    #[test]
    fn stretches_too_close_to_come_back_up_between_are_one_dip() {
        // 0.4 s apart: shorter than the 0.15 s down and the 0.4 s up.
        let keys = duck_keys(&[(6.4, 8.0), (5.0, 6.0)], (0.0, 20.0), 1.0, Dip::default());
        let want = [(4.85, 1.0), (5.0, 0.25), (8.0, 0.25), (8.4, 1.0)];
        assert!(near(&timed(&keys, 20.0), &want), "{keys:?}");
        assert_eq!(dips(&keys, 1.0), 1);
        // A second apart: room to come back up, so two dips.
        let keys = duck_keys(&[(5.0, 6.0), (7.0, 8.0)], (0.0, 20.0), 1.0, Dip::default());
        let want = [
            (4.85, 1.0),
            (5.0, 0.25),
            (6.0, 0.25),
            (6.4, 1.0),
            (6.85, 1.0),
            (7.0, 0.25),
            (8.0, 0.25),
            (8.4, 1.0),
        ];
        assert!(near(&timed(&keys, 20.0), &want), "{keys:?}");
        assert_eq!(dips(&keys, 1.0), 2);
    }

    #[test]
    fn the_level_never_rises_above_the_clips_own() {
        let quiet = duck_keys(&[(5.0, 8.0)], (0.0, 20.0), 0.5, Dip::default());
        let want = [(4.85, 0.5), (5.0, 0.25), (8.0, 0.25), (8.4, 0.5)];
        assert!(near(&timed(&quiet, 20.0), &want), "{quiet:?}");
        // A clip already quieter than the dip is not dipped at all, and
        // neither is one asked to dip to more than it plays at.
        assert!(duck_keys(&[(5.0, 8.0)], (0.0, 20.0), 0.2, Dip::default()).is_empty());
        let louder = Dip {
            level: 1.5,
            ..Dip::default()
        };
        assert!(duck_keys(&[(5.0, 8.0)], (0.0, 20.0), 1.0, louder).is_empty());
        assert!(Dip::default().lowers(0.5));
        assert!(!Dip::default().lowers(LEVEL) && !Dip::default().lowers(0.0));
        assert!(!louder.lowers(1.0));
        let edges = duck_keys(
            &[(-1.0, 0.5), (19.0, 30.0)],
            (0.0, 20.0),
            0.8,
            Dip::default(),
        );
        assert!(edges.iter().all(|key| key.value <= 0.8), "{edges:?}");
    }

    #[test]
    fn no_speech_over_the_clip_is_no_keys() {
        assert!(duck_keys(&[], (0.0, 20.0), 1.0, Dip::default()).is_empty());
        // Far enough either side that neither ramp reaches the clip.
        let away = [(1.0, 9.0), (30.2, 40.0)];
        assert!(duck_keys(&away, (10.0, 20.0), 1.0, Dip::default()).is_empty());
        assert!(duck_keys(&[(8.0, 5.0)], (0.0, 20.0), 1.0, Dip::default()).is_empty());
        assert_eq!(dips(&[], 1.0), 0);
    }

    #[test]
    fn a_dip_over_either_end_of_the_clip_is_cut_there_at_the_level_reached() {
        // The clip starts while someone is speaking, and ends a third of
        // the way down for someone about to speak again.
        let keys = duck_keys(
            &[(5.0, 12.0), (20.1, 25.0)],
            (10.0, 10.0),
            1.0,
            Dip::default(),
        );
        let want = [
            (0.0, 0.25),
            (2.0, 0.25),
            (2.4, 1.0),
            (9.95, 1.0),
            (10.0, 0.75),
        ];
        assert!(near(&timed(&keys, 10.0), &want), "{keys:?}");
        assert_eq!(dips(&keys, 1.0), 2, "the second has begun by the end");
        // Halfway down the attack as the clip starts: a key there at the
        // level the ramp has reached.
        let keys = duck_keys(&[(10.075, 12.0)], (10.0, 10.0), 1.0, Dip::default());
        let want = [(0.0, 0.625), (0.075, 0.25), (2.0, 0.25), (2.4, 1.0)];
        assert!(near(&timed(&keys, 10.0), &want), "{keys:?}");
        assert_eq!(dips(&keys, 1.0), 1);
        // Speech over the whole clip holds it down from end to end.
        let keys = duck_keys(&[(0.0, 100.0)], (10.0, 10.0), 1.0, Dip::default());
        assert!(
            near(&timed(&keys, 10.0), &[(0.0, 0.25), (10.0, 0.25)]),
            "{keys:?}"
        );
    }

    #[test]
    fn the_ramp_runs_on_into_a_clip_that_starts_after_the_speech_ends() {
        // The speech ends a tenth of a second before the clip starts: the
        // clip opens a quarter of the way back up.
        let keys = duck_keys(&[(5.0, 9.9)], (10.0, 10.0), 1.0, Dip::default());
        let want = [(0.0, 0.25 + 0.75 * 0.25), (0.3, 1.0)];
        assert!(near(&timed(&keys, 10.0), &want), "{keys:?}");
    }

    #[test]
    fn keys_on_a_long_clip_stay_far_enough_apart_to_be_kept() {
        // Five minutes: two thousandths of it is 0.6 s, longer than the
        // attack, the release and the word itself.
        let length = 300.0;
        let keys = duck_keys(
            &[(100.0, 100.2), (101.0, 101.3)],
            (0.0, length),
            1.0,
            Dip::default(),
        );
        for pair in keys.windows(2) {
            assert!(pair[1].at - pair[0].at > KEY_EPSILON, "{keys:?}");
        }
        let mut editor = Editor::new();
        let music = place(&mut editor, sound("/music.mp3", length), "T4", 0.0);
        editor
            .apply(duck_command(&music, &keys))
            .expect("the dips land");
        let clip = editor.project().active().clip(&music).expect("there");
        assert_eq!(clip.keys_on(KeyProperty::Volume).count(), keys.len());
    }

    /// A clip whose volume already rides - a fade in - keeps its ride
    /// where the speech does not take it lower, and dips under the words.
    #[test]
    fn a_dip_is_laid_over_the_ride_a_clip_already_has() {
        let mut clip = Clip::blank("c1", "t1", ClipKind::Audio, "song", 0.0, 10.0);
        clip.volume = 1.0;
        for (at, value) in [(0.0, 0.0), (0.2, 1.0)] {
            clip.set_key(KeyProperty::Volume, at, value, KeyEase::LINEAR);
        }
        let keys = duck_clip(&[(5.0, 7.0)], &clip, Dip::default());
        let line = timed(&keys, 10.0);
        let at = |time: f64| -> f64 {
            let next = line
                .iter()
                .position(|&(t, _)| t >= time)
                .unwrap_or(line.len() - 1);
            if next == 0 {
                return line[0].1;
            }
            let ((t0, v0), (t1, v1)) = (line[next - 1], line[next]);
            if t1 <= t0 {
                v1
            } else {
                v0 + (v1 - v0) * (time - t0) / (t1 - t0)
            }
        };
        assert!(at(0.0).abs() < 1e-6, "the fade starts silent: {line:?}");
        assert!((at(2.0) - 1.0).abs() < 1e-6, "and is up by 2 s: {line:?}");
        assert!((at(6.0) - LEVEL).abs() < 1e-6, "under the words: {line:?}");
        assert!((at(9.0) - 1.0).abs() < 1e-6, "back up after: {line:?}");
        assert_eq!(dips_on(&[(5.0, 7.0)], &clip, Dip::default()), 1);
    }

    /// A ride already under the dip's level wherever the speech is lowers
    /// nothing; a clip with no ride ducks from its volume as before.
    #[test]
    fn a_ride_already_quiet_under_the_speech_lowers_nothing() {
        let mut quiet = Clip::blank("c1", "t1", ClipKind::Audio, "song", 0.0, 10.0);
        for (at, value) in [(0.0, 1.0), (0.3, 0.1), (0.9, 0.1), (1.0, 1.0)] {
            quiet.set_key(KeyProperty::Volume, at, value, KeyEase::LINEAR);
        }
        assert!(duck_clip(&[(5.0, 7.0)], &quiet, Dip::default()).is_empty());

        let plain = Clip::blank("c2", "t1", ClipKind::Audio, "song", 0.0, 10.0);
        assert_eq!(
            duck_clip(&[(5.0, 7.0)], &plain, Dip::default()),
            duck_keys(&[(5.0, 7.0)], (0.0, 10.0), plain.volume, Dip::default())
        );
        assert_eq!(loudest(&quiet), 1.0);
    }

    #[test]
    fn a_duck_replaces_the_level_keys_in_one_undo_step() {
        let mut editor = Editor::new();
        let music = place(&mut editor, sound("/music.mp3", 20.0), "T4", 0.0);
        editor
            .apply(Command::SetClipKey {
                clip_id: music.clone(),
                property: KeyProperty::Volume,
                at: 0.5,
                value: 0.7,
                ease: KeyEase::LINEAR,
            })
            .expect("a key of the person's");
        let keys = duck_keys(&[(5.0, 8.0)], (0.0, 20.0), 1.0, Dip::default());
        editor
            .apply(duck_command(&music, &keys))
            .expect("the dips land");
        let level = |editor: &Editor| -> Vec<(f64, f64)> {
            let clip = editor.project().active().clip(&music).expect("there");
            clip.keys_on(KeyProperty::Volume)
                .map(|key| (key.at, key.value))
                .collect()
        };
        let landed: Vec<(f64, f64)> = keys.iter().map(|key| (key.at, key.value)).collect();
        assert!(near(&level(&editor), &landed));
        assert!(editor.undo(), "one undo step");
        assert!(near(&level(&editor), &[(0.5, 0.7)]));
    }

    /// A sound file `length` seconds long, as the bin holds one.
    fn sound(path: &str, length: f64) -> NewMedia {
        NewMedia {
            path: path.to_owned(),
            name: path.trim_start_matches('/').to_owned(),
            duration: Some(length),
            kind: MediaKind::Audio,
            width: None,
            height: None,
            frame_rate: None,
            frame_rate_fraction: None,
            video_codec: None,
            audio_codec: Some("aac".to_owned()),
            has_audio: true,
            audio_tracks: Vec::new(),
            origin: None,
            color_space: Default::default(),
        }
    }

    /// A video `length` seconds long, with sound or without.
    fn video(path: &str, length: f64, has_audio: bool) -> NewMedia {
        NewMedia {
            kind: MediaKind::Video,
            width: Some(1080),
            height: Some(1920),
            video_codec: Some("h264".to_owned()),
            audio_codec: has_audio.then(|| "aac".to_owned()),
            has_audio,
            ..sound(path, length)
        }
    }

    /// `item` imported and placed on lane `track` at `start`: the clip's id.
    fn place(editor: &mut Editor, item: NewMedia, track: &str, start: f64) -> String {
        let media_id = editor
            .apply(Command::AddMedia { item })
            .expect("imported")
            .created_id
            .expect("a media id");
        editor
            .apply(Command::AddClip {
                media_id,
                track_id: track.to_owned(),
                start,
                ripple: false,
            })
            .expect("placed")
            .created_id
            .expect("a clip id")
    }

    #[test]
    fn the_voices_are_every_clip_heard_with_the_ducked_one() {
        let mut editor = Editor::new();
        let music = place(&mut editor, sound("/music.mp3", 20.0), "T4", 10.0);
        // Heard with it: a voice-over starting before it, a take with its
        // sound, and a voice-over that ends just before it, near enough
        // for its release to carry into the music.
        place(&mut editor, sound("/over.wav", 8.0), "T3", 6.0);
        place(&mut editor, video("/take.mp4", 30.0, true), "T1", 20.0);
        place(&mut editor, sound("/before.wav", 4.0), "T2", 5.8);
        // Not heard: a silent video, a muted take, a take with its voice
        // taken out, a sound on a muted lane, and one that starts after.
        place(&mut editor, video("/silent.mp4", 30.0, false), "T2", 12.0);
        let muted = place(&mut editor, video("/muted.mp4", 5.0, true), "T3", 15.0);
        place(&mut editor, sound("/later.wav", 5.0), "T3", 31.0);
        let lanes: Vec<String> = (0..2)
            .map(|_| {
                editor
                    .apply(Command::AddTrack { bottom: false })
                    .expect("a lane")
                    .created_id
                    .expect("its id")
            })
            .collect();
        let gone = place(&mut editor, video("/gone.mp4", 30.0, true), &lanes[0], 10.0);
        place(&mut editor, sound("/hushed.wav", 30.0), &lanes[1], 0.0);
        for step in [
            Command::UpdateClip {
                clip_id: muted,
                patch: ClipPatch {
                    muted: Some(true),
                    ..Default::default()
                },
            },
            Command::SetClipVoice {
                clip_id: gone,
                voice: Some(VoiceMix::REMOVE_VOICE),
            },
            Command::SetTrackFlag {
                track_id: lanes[1].clone(),
                flag: TrackFlag::Muted,
                value: true,
            },
        ] {
            editor.apply(step).expect("applied");
        }

        let reach = (RELEASE, ATTACK);
        let mut heard = voices(editor.project(), &music, reach);
        heard.sort_by(|a, b| a.path.cmp(&b.path));
        let files: Vec<&str> = heard.iter().map(|voice| voice.path.as_str()).collect();
        assert_eq!(files, ["/before.wav", "/over.wav", "/take.mp4"]);
        // Each with the stretch of its file that plays with the music, its
        // release before and its attack after included.
        let stretches: Vec<(f64, f64)> = heard
            .iter()
            .map(|voice| (voice.source_start, voice.window))
            .collect();
        let want = [
            (3.8, 0.2),
            (4.0 - RELEASE, 4.0 + RELEASE),
            (0.0, 10.0 + ATTACK),
        ];
        assert!(near(&stretches, &want), "{stretches:?}");
        assert!(voices(editor.project(), "no-such-clip", reach).is_empty());
    }

    #[test]
    fn heard_speech_lands_where_it_plays_at_the_clips_pace() {
        let mut editor = Editor::new();
        let music = place(&mut editor, sound("/music.mp3", 60.0), "T4", 0.0);
        let take = place(&mut editor, video("/take.mp4", 60.0, true), "T1", 4.0);
        editor
            .apply(Command::TrimClip {
                clip_id: take.clone(),
                edge: concat_project::commands::TrimEdge::Start,
                delta: 2.0,
                ripple: false,
            })
            .expect("trimmed");
        editor
            .apply(Command::SetClipSpeed {
                clip_id: take,
                speed: 2.0,
                ripple: false,
            })
            .expect("sped up");
        // From 6 s on the timeline, the file from 2 s at twice its pace.
        let heard = voices(editor.project(), &music, (RELEASE, ATTACK));
        let voice = &heard[0];
        assert!(near(&[(voice.source_start, voice.window)], &[(2.0, 58.0)]));
        let spans = voice.on_timeline(&[(1.0, 3.0), (10.0, 14.0), (59.0, 70.0)]);
        // Cut to the stretch listened to: what was heard before the clip's
        // in-point and after its end is not where it plays.
        assert!(
            near(&spans, &[(6.0, 6.5), (10.0, 12.0), (34.5, 35.0)]),
            "{spans:?}"
        );
    }

    #[test]
    fn heard_speech_lands_where_a_speed_curve_plays_it() {
        let mut editor = Editor::new();
        let music = place(&mut editor, sound("/music.mp3", 60.0), "T4", 0.0);
        let take = place(&mut editor, video("/take.mp4", 60.0, true), "T1", 4.0);
        let ramp = [(0.0, 1.0), (1.0, 3.0)].map(|(at, speed)| SpeedPoint {
            at,
            speed,
            slope: None,
        });
        editor
            .apply(Command::SetClipSpeedCurve {
                clip_id: take.clone(),
                curve: Some(ramp.to_vec()),
                ripple: false,
            })
            .expect("ramped");
        let heard = voices(editor.project(), &music, (RELEASE, ATTACK));
        let spans = heard[0].on_timeline(&[(15.0, 40.0)]);
        let clip = editor.project().active().clip(&take).expect("there");
        for (time, second) in [(spans[0].0, 15.0), (spans[0].1, 40.0)] {
            let played = speed::source_consumed(clip, time - clip.start);
            assert!((played - second).abs() < CLOSE, "{time} s plays {played} s");
        }
    }
}
