// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! A wide take made to fill a tall frame and follow the person in it: a
//! seller filmed in 16:9 posting in 9:16. The clip is enlarged until it
//! fills the frame's height, and keys on its offset across keep the person
//! in the middle as far as the clip reaches, its edges never showing. The
//! one way a reframe is worked out, for every caller - the window's clip
//! menu and an agent through the API - so the frame moves the same whoever
//! asked.
//!
//! [`shot`] says whether a clip can be reframed and how it will sit, and
//! [`Placement`] is the arithmetic of a picture moved across a frame.
//! [`look`] finds the person a few times a second of the clip with the
//! compiled-in selfie model, so nothing is downloaded, reading each answer
//! with [`person_centre`]. [`reframe_keys`] turns where the person was into
//! keys that glide rather than jitter, and [`reframe_command`] lands them,
//! with the scale, as one undo step.

use std::sync::atomic::{AtomicBool, Ordering};

use concat_core::Halt;
use concat_core::frame::Frame;
use concat_core::time::{FrameRate, Rational};
use concat_media::{DecodeOptions, Decoder, FrameSource};
use concat_project::Command;
use concat_project::model::ranges::{MAX_OFFSET, MAX_SCALE, MIN_SCALE};
use concat_project::model::{
    Clip, ClipKey, ClipKind, Crop, KEY_EPSILON, KeyEase, KeyProperty, Project,
};
use concat_project::speed;
use concat_vision::{Mask, Segmenter};

/// How many times a second of the clip the person is looked for: enough to
/// follow someone walking, and a minute of footage is three hundred looks
/// of a few milliseconds each.
pub const RATE: f64 = 5.0;

/// How far from the middle of the frame, in frame widths, the person may
/// drift before the frame moves after them: a sway, a gesture or the
/// model's flicker leaves it where it is.
pub const DEAD_ZONE: f64 = 0.06;

/// The seconds a move of the frame is eased over, either side of it: the
/// frame glides to a new place rather than jumping there.
pub const GLIDE: f64 = 0.35;

/// The seconds the model's answer is steadied over before anything else:
/// its flicker from one look to the next, not the person's movement.
const STEADY: f64 = 0.2;

/// How far, in frame widths, the straight lines between the keys may stray
/// from the glide they stand for: a few pixels of a tall frame.
const TOLERANCE: f64 = 0.004;

/// The most keys a second of clip is given. A glide that would need more
/// is drawn with fewer, a little less closely.
const KEYS_PER_SECOND: f64 = 2.0;

/// Two keys closer in value than this, in frame widths, hold the frame in
/// one place.
const SAME: f64 = 1e-4;

/// A region of a mask smaller than this share of the picture is not a
/// person: a speck the model was unsure of.
const SMALLEST: f64 = 0.004;

/// How much of a person, from the top, has its middle followed: the head
/// and shoulders, not an arm held out or a step taken.
const UPPER: f64 = 0.5;

/// A second region at least this share of the largest one's size is a
/// person too, and the one nearer the place last followed is kept, so two
/// people of a size do not swap from one look to the next.
const RIVAL: f64 = 0.6;

/// A picture placed in a frame, as far as moving it across goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// The picture's size, in pixels of its file, after its crop.
    pub picture: (f64, f64),
    /// The frame's size, in pixels.
    pub frame: (f64, f64),
    /// How many times its fitted width the picture is drawn: the clip's
    /// scale times its stretch across.
    pub scale: f64,
}

impl Placement {
    /// How wide the picture is drawn, in frame widths: fitted whole inside
    /// the frame, as every picture is before it is scaled, then scaled.
    /// Nothing for sizes that are not sizes.
    pub fn width(&self) -> f64 {
        let ((pw, ph), (fw, fh)) = (self.picture, self.frame);
        if ![pw, ph, fw, fh, self.scale]
            .iter()
            .all(|size| size.is_finite() && *size > 0.0)
        {
            return 0.0;
        }
        let fit = (fw / pw).min(fh / ph);
        pw * fit * self.scale / fw
    }

    /// How far the picture may move off the middle either way, in frame
    /// widths, and still cover the frame from side to side: nothing for a
    /// picture no wider than the frame.
    pub fn reach(&self) -> f64 {
        ((self.width() - 1.0) / 2.0).clamp(0.0, MAX_OFFSET)
    }

    /// The offset across that puts the point `centre` of the way across the
    /// picture (`0` its left edge, `1` its right) in the middle of the
    /// frame, or as near the middle as the reach allows.
    pub fn offset_for(&self, centre: f64) -> f64 {
        let reach = self.reach();
        (-(centre - 0.5) * self.width()).clamp(-reach, reach)
    }
}

/// Why a clip cannot be reframed. The window and the API each say it in
/// their own words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// There is no such clip on the active timeline.
    Missing,
    /// The clip is not a video.
    NotVideo,
    /// Nobody knows how large its picture is.
    Unsized,
    /// Its picture is no wider than the frame once it fills the frame's
    /// height, so there is nowhere to move it.
    Narrow,
    /// It is turned, or its scale, its height in the frame or its stretch
    /// rides on keys: a reframe moves a picture that keeps its size.
    Animated,
}

/// A clip to reframe, as it stands: the footage to look at, and how it
/// will sit once it is reframed.
#[derive(Clone, Debug, PartialEq)]
pub struct Shot {
    /// The clip.
    pub clip: Clip,
    /// Its file.
    pub path: String,
    /// The file's picture size, in pixels.
    pub size: (u32, u32),
    /// The scale it will have: the one that fills the frame's height, or
    /// its own when that is more.
    pub scale: f64,
    /// The offset down it will have: its own, or the nearest to it that
    /// keeps its height over the whole frame.
    pub offset_y: f64,
    /// How it will sit across the frame, at that scale.
    pub placement: Placement,
}

impl Shot {
    /// Whether the clip is enlarged to fill the frame's height: what a
    /// person is told, since it changes more than the moves.
    pub fn enlarges(&self) -> bool {
        self.scale > self.clip.scale + 1e-9
    }

    /// Whether `other` shows the same footage the same way: the stretch of
    /// the same file at the same pace, through the same crop and mirror. A
    /// person found in this one's frames is where they were in the other's.
    pub fn same_footage(&self, other: &Shot) -> bool {
        let (a, b) = (&self.clip, &other.clip);
        let close = |x: f64, y: f64| (x - y).abs() < 1e-9;
        self.path == other.path
            && a.id == b.id
            && a.media_id == b.media_id
            && close(a.source_start, b.source_start)
            && close(a.duration, b.duration)
            && close(a.speed, b.speed)
            && a.speed_curve == b.speed_curve
            && a.crop.unwrap_or_default().tidy() == b.crop.unwrap_or_default().tidy()
            && a.flip_h == b.flip_h
    }
}

/// Whether clip `clip_id` of the active timeline can be reframed, and how
/// it will sit if it is.
pub fn shot(project: &Project, clip_id: &str) -> Result<Shot, Refusal> {
    let timeline = project.active();
    let clip = timeline.clip(clip_id).ok_or(Refusal::Missing)?;
    if clip.kind != ClipKind::Video {
        return Err(Refusal::NotVideo);
    }
    let media = project
        .media_by_id(&clip.media_id)
        .ok_or(Refusal::Unsized)?;
    let (Some(width), Some(height)) = (media.width, media.height) else {
        return Err(Refusal::Unsized);
    };
    let crop = clip.crop.unwrap_or_default().tidy();
    let picture = (
        f64::from(width) * (1.0 - crop.left - crop.right),
        f64::from(height) * (1.0 - crop.top - crop.bottom),
    );
    let frame = (
        f64::from(timeline.video.width),
        f64::from(timeline.video.height),
    );
    let sizes = [picture.0, picture.1, frame.0, frame.1, clip.stretch_y];
    if !sizes.iter().all(|size| size.is_finite() && *size > 0.0) {
        return Err(Refusal::Unsized);
    }
    // The picture's height at scale one, fitted, in frame heights, and the
    // scale at which it covers the frame's: rounded up to a millionth, so
    // no hairline of the frame shows under it, and never past a hair over
    // an exact fill.
    let fit = (frame.0 / picture.0).min(frame.1 / picture.1);
    let tall = picture.1 * fit * clip.stretch_y / frame.1;
    let fill = ((1e6 / tall) - 1e-6).ceil() / 1e6;
    let scale = clip.scale.max(fill).clamp(MIN_SCALE, MAX_SCALE);
    let placement = Placement {
        picture,
        frame,
        scale: scale * clip.stretch_x,
    };
    if placement.reach() < 1e-6 {
        return Err(Refusal::Narrow);
    }
    let animated = clip.rotation.abs() > 1e-6
        || [
            KeyProperty::Scale,
            KeyProperty::OffsetY,
            KeyProperty::Rotation,
            KeyProperty::StretchX,
            KeyProperty::StretchY,
        ]
        .into_iter()
        .any(|property| clip.is_keyed(property));
    if animated {
        return Err(Refusal::Animated);
    }
    // How far it may sit off the middle down or up and still cover the
    // frame's height: nothing for an exact fill, its rounding up included.
    let reach_down = match (tall * scale - 1.0) / 2.0 {
        reach if reach > 1e-6 => reach,
        _ => 0.0,
    };
    Ok(Shot {
        clip: clip.clone(),
        path: media.path.clone(),
        size: (width, height),
        scale,
        offset_y: clip.offset_y.clamp(-reach_down, reach_down),
        placement,
    })
}

/// Where the person is through `shot`'s clip, found by `segmenter` - the
/// compiled-in selfie model, which nothing has to be downloaded for - and
/// read by [`person_centre`]; see [`look_with`] for the answer's shape.
/// Blocks for the whole clip, so run it on a thread of its own.
pub fn look(
    segmenter: &Segmenter,
    shot: &Shot,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<Vec<(f64, Option<f64>)>, Halt> {
    let crop = shot.clip.crop.unwrap_or_default();
    let flip = shot.clip.flip_h;
    let size = segmenter.input_size(shot.size.0, shot.size.1);
    segmenter.begin();
    let mut near: Option<f64> = None;
    look_with(shot, size, cancel, progress, &mut |frame| {
        let mask = segmenter.mask(frame)?;
        let centre = person_centre(&mask, crop, flip, near);
        near = centre.or(near);
        Ok(centre)
    })
}

/// Where the person is through `shot`'s clip: [`RATE`] looks a second of
/// the clip whatever its speed, each the seconds into the clip paired with
/// what `find` says of the frame there - the person's centre as a fraction
/// of the picture's width as it is drawn, through its crop and its mirror,
/// or None for no one. The frames come decoded at `size`. Blocks for the
/// whole clip; `progress` is told `0..=1` as it goes, and `cancel` stops it
/// at the next frame.
pub fn look_with(
    shot: &Shot,
    size: (u32, u32),
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
    find: &mut dyn FnMut(&Frame) -> Result<Option<f64>, String>,
) -> Result<Vec<(f64, Option<f64>)>, Halt> {
    let clip = &shot.clip;
    // The stretch of the file the clip shows, and a pace through it, in
    // frames a second of the file, that gives RATE looks a second of the
    // clip as it plays: fewer of a file played fast, more of one played
    // slow, up to as many as a file has.
    let span = speed::source_consumed(clip, clip.duration);
    if !(span.is_finite() && span > 0.0 && clip.duration > 0.0) {
        return Err(format!("clip {} shows nothing of its file to look at", clip.id).into());
    }
    let pace = (RATE * clip.duration / span).clamp(0.25, 30.0);
    let pace = Rational::new((pace * 1000.0).round() as i64, 1000);
    let count = (span * pace.as_f64()).floor() as u64 + 1;
    let options = DecodeOptions::default()
        .starting_at(Rational::new(
            (clip.source_start * 1000.0).round() as i64,
            1000,
        ))
        .scaled_to(size.0.max(1), size.1.max(1))
        .at_rate(FrameRate::new(pace))
        .limited_to(count)
        // A frame or two from the instant, and a little blocky, is the
        // same person in the same place.
        .at_a_glance();
    let mut decoder = Decoder::open(&shot.path, &options).map_err(|error| error.to_string())?;
    let mut looks = Vec::with_capacity(count.min(100_000) as usize);
    progress(0.0);
    for index in 0..count {
        if cancel.load(Ordering::Relaxed) {
            return Err(Halt::Cancelled);
        }
        let Some(frame) = decoder.next_frame().map_err(|error| error.to_string())? else {
            // The file ran out before its stated length: what was seen is
            // what there is.
            break;
        };
        let at =
            crate::duck::offset_of(clip, index as f64 / pace.as_f64()).clamp(0.0, clip.duration);
        looks.push((at, find(&frame)?));
        progress((index + 1) as f32 / count as f32);
    }
    if looks.is_empty() {
        return Err(format!("{}: no picture to look at", shot.path).into());
    }
    Ok(looks)
}

/// One region of a mask the model is sure of.
struct Region {
    /// Its pixels.
    area: usize,
    /// Its top row and its bottom one.
    top: usize,
    bottom: usize,
}

/// Where the person is across `mask` - a model's answer for a whole frame
/// of the file - as a fraction of the picture's width as it is drawn:
/// within `crop`, and mirrored when `flip` is set.
///
/// The person is the largest region the model is sure of, or, of those
/// near its size, the one nearest `near`, the place last followed in the
/// same fractions. Their middle is the middle of their upper part, weighted
/// by how sure the model is of each pixel. None when there is no one, or
/// nothing larger than a speck.
pub fn person_centre(mask: &Mask, crop: Crop, flip: bool, near: Option<f64>) -> Option<f64> {
    let (width, height) = (mask.width() as usize, mask.height() as usize);
    let crop = crop.tidy();
    let edge = |fraction: f64, size: usize| ((fraction * size as f64).round() as usize).min(size);
    let (x0, x1) = (edge(crop.left, width), edge(1.0 - crop.right, width));
    let (y0, y1) = (edge(crop.top, height), edge(1.0 - crop.bottom, height));
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let bytes = mask.bytes();
    let sure = |x: usize, y: usize| bytes[y * width + x] >= 128;

    // The regions of sure pixels inside the crop, four-connected.
    const NONE: u32 = u32::MAX;
    let mut label = vec![NONE; width * height];
    let mut regions: Vec<Region> = Vec::new();
    let mut stack: Vec<(usize, usize)> = Vec::new();
    for y in y0..y1 {
        for x in x0..x1 {
            if !sure(x, y) || label[y * width + x] != NONE {
                continue;
            }
            let id = regions.len() as u32;
            let mut region = Region {
                area: 0,
                top: y,
                bottom: y,
            };
            label[y * width + x] = id;
            stack.push((x, y));
            while let Some((cx, cy)) = stack.pop() {
                region.area += 1;
                region.top = region.top.min(cy);
                region.bottom = region.bottom.max(cy);
                let neighbours = [
                    cx.checked_sub(1).filter(|&nx| nx >= x0).map(|nx| (nx, cy)),
                    Some(cx + 1).filter(|&nx| nx < x1).map(|nx| (nx, cy)),
                    cy.checked_sub(1).filter(|&ny| ny >= y0).map(|ny| (cx, ny)),
                    Some(cy + 1).filter(|&ny| ny < y1).map(|ny| (cx, ny)),
                ];
                for (nx, ny) in neighbours.into_iter().flatten() {
                    if sure(nx, ny) && label[ny * width + nx] == NONE {
                        label[ny * width + nx] = id;
                        stack.push((nx, ny));
                    }
                }
            }
            regions.push(region);
        }
    }

    // Each region's upper part, weighted: the sum of x by sureness, and of
    // sureness, over its rows above the cut.
    let mut sums = vec![(0.0f64, 0.0f64); regions.len()];
    for y in y0..y1 {
        for x in x0..x1 {
            let id = label[y * width + x];
            if id == NONE {
                continue;
            }
            let region = &regions[id as usize];
            let cut = region.top as f64 + UPPER * (region.bottom - region.top + 1) as f64;
            if y as f64 >= cut {
                continue;
            }
            let weight = f64::from(bytes[y * width + x]);
            let sum = &mut sums[id as usize];
            sum.0 += weight * (x as f64 + 0.5);
            sum.1 += weight;
        }
    }
    // A region's middle as a fraction of the picture as it is drawn.
    let kept = 1.0 - crop.left - crop.right;
    let across = |sum: (f64, f64)| {
        let source = sum.0 / sum.1 / width as f64;
        let within = ((source - crop.left) / kept).clamp(0.0, 1.0);
        if flip { 1.0 - within } else { within }
    };

    let least = SMALLEST * ((x1 - x0) * (y1 - y0)) as f64;
    let people: Vec<(usize, f64)> = regions
        .iter()
        .zip(&sums)
        .filter(|(region, sum)| region.area as f64 >= least && sum.1 > 0.0)
        .map(|(region, &sum)| (region.area, across(sum)))
        .collect();
    let largest = people.iter().map(|&(area, _)| area).max()?;
    match near {
        Some(near) => people
            .iter()
            .filter(|&&(area, _)| area as f64 >= RIVAL * largest as f64)
            .min_by(|a, b| (a.1 - near).abs().total_cmp(&(b.1 - near).abs()))
            .map(|&(_, centre)| centre),
        None => people
            .iter()
            .find(|&&(area, _)| area == largest)
            .map(|&(_, centre)| centre),
    }
}

/// The keys on a clip's offset across that keep the person in the middle
/// of the frame, as far as the clip reaches.
///
/// `looks` is where the person was: seconds into the clip, each with the
/// person's centre as a fraction of the picture's width as it is drawn
/// (`0` its left edge, `1` its right), or None where no one was found -
/// [`look`]'s answer, in any order. `length` is the clip's on the timeline,
/// and each key's `at` a fraction of it. `placement` is how the clip sits
/// once it is reframed: its picture, the frame and its scale.
///
/// The frame holds the place last followed through looks with no one in
/// them, and takes the first place found before anyone is. It never moves
/// the picture so far that one of its edges shows. A person who sways
/// within [`DEAD_ZONE`] of the middle is left where they are, and each move
/// is eased over about [`GLIDE`] either side, so the frame glides rather
/// than jitters. The glide is drawn with as few straight lines as stay
/// within a few pixels of it, keys no nearer each other than
/// [`KEY_EPSILON`] of the clip and no more than a couple a second; a frame
/// that never has to move is one key. No keys when there is no one to
/// follow, or no room to follow them in: a clip no wider than the frame.
pub fn reframe_keys(
    looks: &[(f64, Option<f64>)],
    length: f64,
    placement: Placement,
) -> Vec<ClipKey> {
    let reach = placement.reach();
    if !(length.is_finite() && length > 0.0) || reach <= 0.0 {
        return Vec::new();
    }
    let mut looks: Vec<(f64, Option<f64>)> = looks
        .iter()
        .filter(|(time, centre)| time.is_finite() && centre.is_none_or(f64::is_finite))
        .map(|&(time, centre)| {
            (
                time.clamp(0.0, length),
                centre.map(|centre| centre.clamp(0.0, 1.0)),
            )
        })
        .collect();
    looks.sort_by(|a, b| a.0.total_cmp(&b.0));
    let Some(mut held) = looks.iter().find_map(|(_, centre)| *centre) else {
        return Vec::new();
    };
    // Where the picture would sit to put the person in the middle, look by
    // look, however far off that is; two looks at one instant are the
    // later one.
    let width = placement.width();
    let mut path: Vec<(f64, f64)> = Vec::with_capacity(looks.len());
    for (time, centre) in looks {
        held = centre.unwrap_or(held);
        let offset = -(held - 0.5) * width;
        match path.last_mut() {
            Some(last) if time - last.0 < 1e-9 => last.1 = offset,
            _ => path.push((time, offset)),
        }
    }
    soften(&mut path, STEADY);
    hold(&mut path, DEAD_ZONE);
    // No further than the picture reaches, so an edge never shows. Held
    // first and kept in reach after, a person near an edge has the picture
    // right at it rather than a sway short.
    for point in &mut path {
        point.1 = point.1.clamp(-reach, reach);
    }
    soften(&mut path, GLIDE);

    let most = ((length * KEYS_PER_SECOND).ceil() as usize).max(2);
    let mut tolerance = TOLERANCE;
    let mut corners = simplify(&path, tolerance);
    while corners.len() > most && tolerance < 2.0 * reach {
        tolerance *= 1.5;
        corners = simplify(&path, tolerance);
    }
    // No two keys nearer than the editor keeps apart, with a little to
    // spare. The last corner is where the glide ends, so it takes the place
    // of a key too near before it rather than giving way.
    let width = KEY_EPSILON * 1.05;
    let mut keys: Vec<(f64, f64)> = Vec::with_capacity(corners.len());
    for (index, &(time, offset)) in corners.iter().enumerate() {
        let at = time / length;
        let kept = keys.len();
        match keys.last_mut() {
            Some(last) if at - last.0 < width => {
                if index + 1 == corners.len() && kept > 1 {
                    *last = (at, offset);
                }
            }
            _ => keys.push((at, offset)),
        }
    }
    // A key that repeats its neighbour at either end says nothing: the
    // value holds before the first key and after the last.
    while keys.len() > 1 && (keys[keys.len() - 1].1 - keys[keys.len() - 2].1).abs() < SAME {
        keys.pop();
    }
    while keys.len() > 1 && (keys[0].1 - keys[1].1).abs() < SAME {
        keys.remove(0);
    }
    keys.into_iter()
        .map(|(at, value)| ClipKey {
            property: KeyProperty::OffsetX,
            at: at.clamp(0.0, 1.0),
            value: value.clamp(-reach, reach),
            ease: KeyEase::LINEAR,
        })
        .collect()
}

/// `path`, in time order, softened by a time constant of `seconds`: once
/// forward and once back, so the softening leads no more than it lags.
/// Each value becomes an average of its neighbours', so a path inside a
/// range stays inside it.
fn soften(path: &mut [(f64, f64)], seconds: f64) {
    if path.len() < 2 || seconds.is_nan() || seconds <= 0.0 {
        return;
    }
    let keep = |from: f64, to: f64| (-(to - from).abs() / seconds).exp();
    for index in 1..path.len() {
        let kept = keep(path[index - 1].0, path[index].0);
        path[index].1 = kept * path[index - 1].1 + (1.0 - kept) * path[index].1;
    }
    for index in (0..path.len() - 1).rev() {
        let kept = keep(path[index].0, path[index + 1].0);
        path[index].1 = kept * path[index + 1].1 + (1.0 - kept) * path[index].1;
    }
}

/// `path`, in time order, held still while it stays within `zone` of where
/// it is held and moved only by as much as it strays past that. Worked out
/// forward and back and the two averaged, so the frame neither trails a
/// person who moves nor runs ahead of one about to. Each value lies between
/// values of the path, so a path inside a range stays inside it.
fn hold(path: &mut [(f64, f64)], zone: f64) {
    fn trail(values: impl Iterator<Item = f64>, zone: f64) -> Vec<f64> {
        let mut held: Option<f64> = None;
        values
            .map(|value| {
                let at = match held {
                    Some(at) if value > at + zone => value - zone,
                    Some(at) if value < at - zone => value + zone,
                    Some(at) => at,
                    None => value,
                };
                held = Some(at);
                at
            })
            .collect()
    }
    let forward = trail(path.iter().map(|point| point.1), zone);
    let mut back = trail(path.iter().rev().map(|point| point.1), zone);
    back.reverse();
    for (point, (ahead, behind)) in path.iter_mut().zip(forward.into_iter().zip(back)) {
        point.1 = (ahead + behind) / 2.0;
    }
}

/// Points of `path`, in time order, enough that the straight lines between
/// them stray no further than `tolerance` from any point of it; the first
/// and the last are always among them.
fn simplify(path: &[(f64, f64)], tolerance: f64) -> Vec<(f64, f64)> {
    if path.len() <= 2 {
        return path.to_vec();
    }
    let mut keep = vec![false; path.len()];
    keep[0] = true;
    keep[path.len() - 1] = true;
    let mut spans = vec![(0, path.len() - 1)];
    while let Some((first, last)) = spans.pop() {
        let (a, b) = (path[first], path[last]);
        let mut worst = (0.0, first);
        for (index, point) in path.iter().enumerate().take(last).skip(first + 1) {
            let line = if b.0 > a.0 {
                a.1 + (b.1 - a.1) * (point.0 - a.0) / (b.0 - a.0)
            } else {
                a.1
            };
            let off = (point.1 - line).abs();
            if off > worst.0 {
                worst = (off, index);
            }
        }
        if worst.0 > tolerance {
            keep[worst.1] = true;
            spans.push((first, worst.1));
            spans.push((worst.1, last));
        }
    }
    path.iter()
        .zip(keep)
        .filter_map(|(point, kept)| kept.then_some(*point))
        .collect()
}

/// The edit that reframes `shot`'s clip with `keys`, from
/// [`reframe_keys`], as one undo step: the clip enlarged to the shot's
/// scale when it has to be and held where its height covers the frame, and
/// `keys` on its offset across in place of whatever keys that had.
pub fn reframe_command(shot: &Shot, keys: &[ClipKey]) -> Command {
    let clip_id = &shot.clip.id;
    let mut commands = Vec::with_capacity(keys.len() + 2);
    let scale = shot.enlarges().then_some(shot.scale);
    let offset_y = ((shot.offset_y - shot.clip.offset_y).abs() > 1e-12).then_some(shot.offset_y);
    if scale.is_some() || offset_y.is_some() {
        commands.push(Command::SetClipTransform {
            clip_id: clip_id.clone(),
            scale,
            offset_x: None,
            offset_y,
            rotation: None,
            stretch_x: None,
            stretch_y: None,
        });
    }
    commands.push(Command::ClearClipKeys {
        clip_id: clip_id.clone(),
        property: KeyProperty::OffsetX,
    });
    commands.extend(keys.iter().map(|key| Command::SetClipKey {
        clip_id: clip_id.clone(),
        property: KeyProperty::OffsetX,
        at: key.at,
        value: key.value,
        ease: key.ease,
    }));
    Command::Batch { commands }
}

#[cfg(test)]
mod tests {
    use concat_project::Editor;
    use concat_project::commands::{ClipPatch, NewMedia};
    use concat_project::model::{MediaKind, VideoSettings};

    use super::*;

    /// A 16:9 take in a 9:16 frame, enlarged to fill its height: drawn
    /// 3.16 frame widths across, so it reaches 1.08 either way.
    fn tall() -> Placement {
        Placement {
            picture: (1920.0, 1080.0),
            frame: (1080.0, 1920.0),
            scale: 1920.0 / 607.5,
        }
    }

    /// Where the person is, `RATE` times a second through `length` seconds.
    fn looks(length: f64, centre: impl Fn(f64) -> Option<f64>) -> Vec<(f64, Option<f64>)> {
        let count = (length * RATE) as usize;
        (0..=count)
            .map(|index| {
                let time = index as f64 / RATE;
                (time, centre(time))
            })
            .collect()
    }

    /// A flicker of `size` either way, the same every run.
    fn flicker(time: f64, size: f64) -> f64 {
        size * ((time * 7.3).sin() * 0.6 + (time * 19.1).cos() * 0.4)
    }

    /// The offset `keys` hold at `at`: the first's before it, the last's
    /// after it, and straight between neighbours.
    fn value_at(keys: &[ClipKey], at: f64) -> f64 {
        let (first, last) = (keys.first().expect("keys"), keys.last().expect("keys"));
        if at <= first.at {
            return first.value;
        }
        if at >= last.at {
            return last.value;
        }
        let next = keys.iter().position(|key| key.at >= at).expect("inside");
        let (a, b) = (&keys[next - 1], &keys[next]);
        a.value + (b.value - a.value) * (at - a.at) / (b.at - a.at)
    }

    /// How far from the middle of the frame, in frame widths, the person
    /// at `centre` of the picture shows when the picture sits at `offset`.
    fn off_middle(placement: Placement, offset: f64, centre: f64) -> f64 {
        offset + (centre - 0.5) * placement.width()
    }

    fn spaced(keys: &[ClipKey]) -> bool {
        keys.windows(2)
            .all(|pair| pair[1].at - pair[0].at >= KEY_EPSILON)
    }

    #[test]
    fn a_wide_take_in_a_tall_frame_reaches_either_way() {
        let placement = tall();
        assert!((placement.width() - 256.0 / 81.0).abs() < 1e-9);
        assert!((placement.reach() - (256.0 / 81.0 - 1.0) / 2.0).abs() < 1e-9);
        assert_eq!(placement.offset_for(0.5), 0.0);
        // Someone a quarter of the way across: the picture moves right by a
        // quarter of its width.
        assert!((placement.offset_for(0.25) - 0.25 * placement.width()).abs() < 1e-9);
        // At the very edge, only as far as the picture still covers.
        assert_eq!(placement.offset_for(0.0), placement.reach());
        assert_eq!(placement.offset_for(1.0), -placement.reach());
        // A tall take in its own tall frame covers it exactly: no reach.
        let narrow = Placement {
            picture: (1080.0, 1920.0),
            scale: 1.0,
            ..tall()
        };
        assert_eq!(narrow.width(), 1.0);
        assert_eq!(narrow.reach(), 0.0);
        assert_eq!(narrow.offset_for(0.1), 0.0);
        // Zoomed in, it has some.
        let zoomed = Placement {
            scale: 2.0,
            ..narrow
        };
        assert!((zoomed.reach() - 0.5).abs() < 1e-12);
    }

    #[test]
    fn a_person_standing_still_is_one_key_that_puts_them_in_the_middle() {
        let placement = tall();
        let keys = reframe_keys(
            &looks(10.0, |time| Some(0.3 + flicker(time, 0.006))),
            10.0,
            placement,
        );
        assert_eq!(keys.len(), 1, "the frame never moves: {keys:?}");
        assert_eq!(keys[0].property, KeyProperty::OffsetX);
        assert!(
            off_middle(placement, keys[0].value, 0.3).abs() < 0.02,
            "{keys:?}"
        );
    }

    #[test]
    fn a_walking_person_is_followed_with_a_glide() {
        let placement = tall();
        // Still at 0.35 for two seconds, a walk to 0.65 over six, still again.
        let centre = |time: f64| 0.35 + 0.3 * ((time - 2.0) / 6.0).clamp(0.0, 1.0);
        let keys = reframe_keys(
            &looks(10.0, |time| Some(centre(time) + flicker(time, 0.004))),
            10.0,
            placement,
        );
        assert!(keys.len() >= 2 && keys.len() <= 20, "{keys:?}");
        assert!(spaced(&keys), "{keys:?}");
        // The frame moves one way only, the way the person walks.
        for pair in keys.windows(2) {
            assert!(pair[1].value <= pair[0].value + 1e-9, "{keys:?}");
        }
        for step in 0..=50 {
            let time = f64::from(step) / 5.0;
            let off = off_middle(placement, value_at(&keys, time / 10.0), centre(time));
            assert!(
                off.abs() < 2.0 * DEAD_ZONE,
                "{off} off the middle at {time} s"
            );
            if (3.0..=7.0).contains(&time) {
                assert!(off.abs() < DEAD_ZONE + 0.02, "{off} mid-walk, at {time} s");
            }
        }
    }

    #[test]
    fn the_frame_holds_while_the_person_is_lost_and_finds_them_again() {
        let placement = tall();
        let keys = reframe_keys(
            &looks(10.0, |time| match time {
                time if time < 3.0 => Some(0.3),
                time if time < 7.0 => None,
                _ => Some(0.7),
            }),
            10.0,
            placement,
        );
        // Still through the gap, until a second or so before the person is
        // seen again, when the frame sets off to meet them.
        let held = value_at(&keys, 0.38);
        for step in 38..=50 {
            let at = f64::from(step) / 100.0;
            assert!((value_at(&keys, at) - held).abs() < 0.01, "moved at {at}");
        }
        assert!(
            off_middle(placement, held, 0.3).abs() < DEAD_ZONE,
            "{keys:?}"
        );
        let found = value_at(&keys, 0.9);
        assert!(
            off_middle(placement, found, 0.7).abs() < DEAD_ZONE,
            "{keys:?}"
        );

        // Nobody at first: the frame starts where the person is first seen.
        let late = reframe_keys(
            &looks(6.0, |time| (time >= 2.0).then_some(0.6)),
            6.0,
            placement,
        );
        assert_eq!(late.len(), 1, "{late:?}");
        assert!(off_middle(placement, late[0].value, 0.6).abs() < 1e-6);
    }

    #[test]
    fn the_picture_never_moves_so_far_that_an_edge_shows() {
        let placement = tall();
        let reach = placement.reach();
        let left = reframe_keys(&looks(4.0, |_| Some(0.02)), 4.0, placement);
        assert_eq!(left.len(), 1);
        assert!((left[0].value - reach).abs() < 1e-9, "{left:?}");
        let right = reframe_keys(&looks(4.0, |_| Some(0.98)), 4.0, placement);
        assert_eq!(right.len(), 1);
        assert!((right[0].value + reach).abs() < 1e-9, "{right:?}");
        // Edge to edge: held at one side, then the other, never past either.
        let across = reframe_keys(&looks(8.0, |time| Some(time / 8.0)), 8.0, placement);
        assert!(
            across.iter().all(|key| key.value.abs() <= reach + 1e-12),
            "{across:?}"
        );
        assert!((across[0].value - reach).abs() < 0.01, "{across:?}");
        assert!(
            (across[across.len() - 1].value + reach).abs() < 0.01,
            "{across:?}"
        );
    }

    #[test]
    fn a_clip_no_wider_than_the_frame_has_nothing_to_follow() {
        let people = looks(4.0, |time| Some(0.2 + time / 10.0));
        for placement in [
            Placement {
                picture: (1080.0, 1920.0),
                frame: (1080.0, 1920.0),
                scale: 1.0,
            },
            Placement {
                picture: (1920.0, 1080.0),
                frame: (1920.0, 1080.0),
                scale: 1.0,
            },
            Placement {
                scale: 1.0,
                ..tall()
            },
        ] {
            assert!(reframe_keys(&people, 4.0, placement).is_empty());
        }
    }

    #[test]
    fn no_one_found_is_no_keys() {
        assert!(reframe_keys(&looks(4.0, |_| None), 4.0, tall()).is_empty());
        assert!(reframe_keys(&[], 4.0, tall()).is_empty());
        assert!(reframe_keys(&[(1.0, Some(0.5))], 0.0, tall()).is_empty());
    }

    #[test]
    fn keys_on_a_long_clip_are_few_and_far_enough_apart_to_be_kept() {
        let placement = tall();
        let length = 600.0;
        // Ten minutes of pacing to and fro, never still for long.
        let keys = reframe_keys(
            &looks(length, |time| Some(0.5 + 0.3 * (time / 3.0).sin())),
            length,
            placement,
        );
        assert!(keys.len() > 10, "the frame follows: {}", keys.len());
        assert!(keys.len() <= (length * KEYS_PER_SECOND) as usize);
        assert!(spaced(&keys));
        assert!(keys.iter().all(|key| (0.0..=1.0).contains(&key.at)));
        // Every key lands as a key of its own.
        let mut editor = Editor::new();
        let clip = place_take(&mut editor, (1920, 1080), length);
        tall_frame(&mut editor);
        let shot = shot(editor.project(), &clip).expect("a shot");
        editor
            .apply(reframe_command(&shot, &keys))
            .expect("the keys land");
        let landed = editor.project().active().clip(&clip).expect("there");
        assert_eq!(landed.keys_on(KeyProperty::OffsetX).count(), keys.len());
    }

    /// A blob of sureness: a head over a body, standing at `x` across a
    /// `width` by `height` mask, `tall` of its height high.
    fn person(mask: &mut Mask, x: f64, tall: f64) {
        let (width, height) = (mask.width() as f64, mask.height() as f64);
        let top = height * (1.0 - tall);
        let head = tall * height * 0.12;
        let shoulders = tall * height * 0.12;
        for row in 0..mask.height() {
            for column in 0..mask.width() {
                let (px, py) = (f64::from(column) + 0.5, f64::from(row) + 0.5);
                let in_head = ((px - x * width).powi(2) + (py - top - head).powi(2)).sqrt() < head;
                let in_body = py > top + 2.0 * head && (px - x * width).abs() < shoulders;
                if in_head || in_body {
                    let at = row as usize * mask.width() as usize + column as usize;
                    mask.bytes_mut()[at] = 230;
                }
            }
        }
    }

    #[test]
    fn a_mask_is_read_as_the_middle_of_the_persons_upper_part() {
        let mut mask = Mask::filled(256, 256, 0);
        person(&mut mask, 0.3, 0.8);
        let centre = person_centre(&mask, Crop::default(), false, None).expect("someone");
        assert!((centre - 0.3).abs() < 0.01, "{centre}");
        // Through a crop of a fifth off the left: a fraction of what is left.
        let cropped = Crop {
            left: 0.2,
            ..Crop::default()
        };
        let within = person_centre(&mask, cropped, false, None).expect("someone");
        assert!((within - 0.1 / 0.8).abs() < 0.01, "{within}");
        // Mirrored: from the other side.
        let flipped = person_centre(&mask, Crop::default(), true, None).expect("someone");
        assert!((flipped - 0.7).abs() < 0.01, "{flipped}");
        // An arm held out low to one side moves nothing: the middle is the
        // head and shoulders'.
        let mut reaching = mask.clone();
        for row in 220..230 {
            for column in 77..140 {
                reaching.bytes_mut()[row * 256 + column] = 230;
            }
        }
        let still = person_centre(&reaching, Crop::default(), false, None).expect("someone");
        assert!((still - 0.3).abs() < 0.01, "{still}");
    }

    #[test]
    fn of_two_people_the_larger_is_followed_or_the_one_followed_already() {
        let mut mask = Mask::filled(256, 256, 0);
        person(&mut mask, 0.7, 0.8);
        person(&mut mask, 0.25, 0.7);
        let first = person_centre(&mask, Crop::default(), false, None).expect("someone");
        assert!((first - 0.7).abs() < 0.01, "{first}");
        let kept = person_centre(&mask, Crop::default(), false, Some(0.2)).expect("someone");
        assert!((kept - 0.25).abs() < 0.01, "{kept}");
        // A small figure far off is nobody to switch to.
        let mut far = Mask::filled(256, 256, 0);
        person(&mut far, 0.7, 0.8);
        person(&mut far, 0.2, 0.3);
        let still = person_centre(&far, Crop::default(), false, Some(0.2)).expect("someone");
        assert!((still - 0.7).abs() < 0.01, "{still}");
        // Specks and an empty answer are no one.
        let mut specks = Mask::filled(256, 256, 0);
        for at in [1_000, 20_000, 40_000] {
            specks.bytes_mut()[at] = 255;
        }
        assert_eq!(person_centre(&specks, Crop::default(), false, None), None);
        assert_eq!(
            person_centre(&Mask::filled(256, 256, 40), Crop::default(), false, None),
            None
        );
    }

    /// A video `size` and `length` seconds long, imported and placed: the
    /// clip's id.
    fn place_take(editor: &mut Editor, size: (u32, u32), length: f64) -> String {
        let item = NewMedia {
            path: "/takes/shop.mp4".to_owned(),
            name: "shop.mp4".to_owned(),
            duration: Some(length),
            kind: MediaKind::Video,
            width: Some(size.0),
            height: Some(size.1),
            frame_rate: Some(30.0),
            frame_rate_fraction: None,
            video_codec: Some("h264".to_owned()),
            audio_codec: None,
            has_audio: false,
            audio_tracks: Vec::new(),
            origin: None,
            color_space: Default::default(),
        };
        let media_id = editor
            .apply(Command::AddMedia { item })
            .expect("imported")
            .created_id
            .expect("a media id");
        editor
            .apply(Command::AddClip {
                media_id,
                track_id: "T1".to_owned(),
                start: 0.0,
                ripple: false,
            })
            .expect("placed")
            .created_id
            .expect("a clip id")
    }

    /// The active timeline made 9:16.
    fn tall_frame(editor: &mut Editor) {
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
    }

    #[test]
    fn a_wide_take_in_a_tall_frame_is_a_shot_to_fill_and_follow() {
        let mut editor = Editor::new();
        let take = place_take(&mut editor, (1920, 1080), 10.0);
        // In its own 16:9 frame there is nowhere to move it.
        assert_eq!(shot(editor.project(), &take), Err(Refusal::Narrow));
        tall_frame(&mut editor);
        let wide = shot(editor.project(), &take).expect("a shot");
        assert!(wide.enlarges());
        assert!((wide.scale - 3.160494).abs() < 1e-9, "{}", wide.scale);
        assert!((wide.placement.reach() - tall().reach()).abs() < 1e-5);
        assert_eq!(wide.path, "/takes/shop.mp4");
        assert_eq!(wide.size, (1920, 1080));
        // Moved down, it is brought back to cover the frame's height.
        editor
            .apply(Command::SetClipTransform {
                clip_id: take.clone(),
                scale: None,
                offset_x: Some(0.3),
                offset_y: Some(0.2),
                rotation: None,
                stretch_x: None,
                stretch_y: None,
            })
            .expect("moved");
        assert_eq!(shot(editor.project(), &take).expect("a shot").offset_y, 0.0);
        // Already larger than a fill: kept. At four times its fitted size it
        // is 1.27 frames tall, so its 0.2 down comes back to the 0.13 that
        // still covers the frame's top.
        editor
            .apply(Command::SetClipTransform {
                clip_id: take.clone(),
                scale: Some(4.0),
                offset_x: None,
                offset_y: None,
                rotation: None,
                stretch_x: None,
                stretch_y: None,
            })
            .expect("enlarged");
        let large = shot(editor.project(), &take).expect("a shot");
        assert!(!large.enlarges());
        assert_eq!(large.scale, 4.0);
        let reach_down = (4.0 * 607.5 / 1920.0 - 1.0) / 2.0;
        assert!(
            (large.offset_y - reach_down).abs() < 1e-12,
            "{}",
            large.offset_y
        );
        // Turned, or its scale keyed: refused.
        let mut turned = editor.project().clone();
        turned.active_mut().clip_mut(&take).expect("there").rotation = 90.0;
        assert_eq!(shot(&turned, &take), Err(Refusal::Animated));
        editor
            .apply(Command::SetClipKey {
                clip_id: take.clone(),
                property: KeyProperty::Scale,
                at: 0.5,
                value: 5.0,
                ease: KeyEase::LINEAR,
            })
            .expect("keyed");
        assert_eq!(shot(editor.project(), &take), Err(Refusal::Animated));
        assert_eq!(shot(editor.project(), "c99"), Err(Refusal::Missing));
    }

    #[test]
    fn a_shot_knows_its_footage_from_the_rest_of_the_clip() {
        let mut editor = Editor::new();
        let take = place_take(&mut editor, (1920, 1080), 10.0);
        tall_frame(&mut editor);
        let asked = shot(editor.project(), &take).expect("a shot");
        editor
            .apply(Command::UpdateClip {
                clip_id: take.clone(),
                patch: ClipPatch {
                    volume: Some(0.5),
                    ..Default::default()
                },
            })
            .expect("quieter");
        assert!(asked.same_footage(&shot(editor.project(), &take).expect("a shot")));
        editor
            .apply(Command::UpdateClip {
                clip_id: take.clone(),
                patch: ClipPatch {
                    flip_h: Some(true),
                    ..Default::default()
                },
            })
            .expect("mirrored");
        assert!(!asked.same_footage(&shot(editor.project(), &take).expect("a shot")));
    }

    #[test]
    fn a_reframe_replaces_the_offset_keys_and_enlarges_in_one_undo_step() {
        let mut editor = Editor::new();
        let take = place_take(&mut editor, (1920, 1080), 10.0);
        tall_frame(&mut editor);
        editor
            .apply(Command::SetClipKey {
                clip_id: take.clone(),
                property: KeyProperty::OffsetX,
                at: 0.5,
                value: 0.2,
                ease: KeyEase::LINEAR,
            })
            .expect("a key of the person's");
        let before = editor.project().clone();
        let shot = shot(editor.project(), &take).expect("a shot");
        let keys = reframe_keys(
            &looks(10.0, |time| Some(0.3 + 0.04 * time)),
            10.0,
            shot.placement,
        );
        assert!(keys.len() > 1, "{keys:?}");
        editor
            .apply(reframe_command(&shot, &keys))
            .expect("reframed");
        let clip = editor.project().active().clip(&take).expect("there");
        assert_eq!(clip.scale, shot.scale);
        let landed: Vec<(f64, f64)> = clip
            .keys_on(KeyProperty::OffsetX)
            .map(|key| (key.at, key.value))
            .collect();
        let wanted: Vec<(f64, f64)> = keys.iter().map(|key| (key.at, key.value)).collect();
        assert_eq!(landed, wanted);
        assert!(editor.undo(), "one undo step");
        assert_eq!(editor.project(), &before);
    }
}
