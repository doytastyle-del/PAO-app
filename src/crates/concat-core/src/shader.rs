// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! A shader pass, as the compositor runs it.
//!
//! An effect on the GPU is a fragment shader over a layer's pixels: the
//! layer goes in as a texture, the pass draws it out again changed, and the
//! result is what gets composited. This is the whole description of one
//! such pass, resolved from a package and a clip's settings by the effect
//! catalogue and carried to the renderer as data - the renderer compiles
//! and caches the pipeline by `key`, and pours `params` into the shader's
//! uniform buffer as it is, because the catalogue already laid the bytes
//! out the way the shader's `Params` struct wants them.
//!
//! A package may draw in several passes - a blur across and then down, a
//! glow at a quarter of the layer's pixels - and then the pass carries its
//! [`Stage`]s: the passes before the last, each drawing a picture of its own
//! that the ones after it read. They share the module, the uniforms and the
//! intensity; only the last mixes by it.
//!
//! The parameters are uniforms, never strings: a knob with keys is worth
//! something different each frame, and the catalogue resolves it to the
//! value for the frame and writes the buffer. The same resolved values
//! ride along by name in `values`, for a renderer that runs the package
//! through a kernel of its own rather than the shader - the CPU reference
//! - so both read one resolution of the clip's settings.
//!
//! It lives here, in the crate every other one can see, so the catalogue
//! that builds it and the compositor that runs it need not know each other.

use std::collections::BTreeMap;
use std::sync::Arc;

/// One fragment pass over a layer.
#[derive(Clone, Debug, PartialEq)]
pub struct ShaderPass {
    /// The package's id, `author.name`: what a renderer without a shader
    /// stage keys its own kernel for the package by.
    pub package: String,
    /// What to cache the compiled pipeline under: the package's id and
    /// version and a fingerprint of its source, so a package that changes
    /// its shader gets a new pipeline - version bump or not - and one that
    /// only changes its knobs keeps the old.
    pub key: String,
    /// The complete WGSL module: the host's prelude with the package's body,
    /// declaring `fn effect(uv: vec2<f32>) -> vec4<f32>`.
    pub source: Arc<str>,
    /// The `Params` uniform, laid out to the struct's offsets. Sixteen bytes
    /// at least, so an empty struct still has a buffer.
    pub params: Vec<u8>,
    /// The same values by the manifest's keys, every declared parameter
    /// present, resolved for the frame: what `params` was written from.
    pub values: BTreeMap<String, f64>,
    /// How much of the result to keep over the untouched layer, `0..=1`. A
    /// look at half strength is half the look; an effect is always one.
    pub intensity: f32,
    /// The package's look-up table, bound as a 3D texture the shader's
    /// `lut()` samples; None binds the identity so the call is harmless.
    pub lut: Option<Arc<Lut>>,
    /// A title's word numbers, bound as a 2D texture the shader's
    /// `reveal_word()` samples; None binds a map with no words in it, so a
    /// word effect leaves a pass over anything that is not a title alone.
    /// See [`RevealMap`].
    pub reveal_map: Option<Arc<RevealMap>>,
    /// The passes drawn before the last, in order, each into a picture of
    /// its own that every pass after it may read: empty for a package drawn
    /// in one pass, which is most of them. The last pass is `fs_main`.
    pub stages: Vec<Stage>,
}

impl ShaderPass {
    /// The uniform buffer's minimum size: a struct with nothing in it still
    /// needs a binding.
    pub const MIN_PARAMS: usize = 16;
}

/// One pass of a package drawn in several, before its last: which entry
/// point of the module draws it, and how much smaller than the layer the
/// picture it draws is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stage {
    /// The fragment entry point that draws it.
    pub entry: String,
    /// How many times smaller than the layer the picture is, across and
    /// down: a power of two, 1 the layer's own size.
    pub shrink: [u32; 2],
}

impl Stage {
    /// The size of the picture the stage draws over a layer `width` by
    /// `height`: the layer's divided by the shrink, rounded up, never
    /// nothing.
    pub fn size(&self, width: u32, height: u32) -> (u32, u32) {
        let [across, down] = self.shrink.map(|shrink| shrink.max(1));
        (width.div_ceil(across).max(1), height.div_ceil(down).max(1))
    }
}

/// One two-input transition combine, as the compositor runs it.
///
/// Where a [`ShaderPass`] changes one layer, a transition reads two - the
/// outgoing picture and the incoming one - and a `progress` from 0 to 1, and
/// writes the single picture between them. It is resolved from a transition
/// package and the cut's timing by the effect catalogue and carried to the
/// renderer as data, exactly like a pass: the renderer compiles and caches
/// the pipeline by `key` and pours `params` into the shader's uniform buffer
/// as the catalogue laid them out.
#[derive(Clone, Debug, PartialEq)]
pub struct TransitionPass {
    /// What to cache the compiled pipeline under: the package's id and
    /// version, the same rule a [`ShaderPass`] follows.
    pub key: String,
    /// The complete WGSL module: the host's transition prelude with the
    /// package's body, declaring
    /// `fn transition(uv: vec2<f32>, progress: f32) -> vec4<f32>`.
    pub source: Arc<str>,
    /// The `Params` uniform, laid out to the struct's offsets. Sixteen bytes
    /// at least, so an empty struct still has a buffer.
    pub params: Vec<u8>,
    /// How far through the cut this frame is, `0..=1`: 0 is all the outgoing
    /// picture, 1 all the incoming one.
    pub progress: f32,
    /// The package's look-up table, bound like a pass's so the shared
    /// grading helpers work; None binds the identity.
    pub lut: Option<Arc<Lut>>,
    /// The shape a compositor that runs no shaders draws instead: the
    /// FFmpeg `xfade` name the package's manifest declares, which the CPU
    /// reference knows how to draw in plain arithmetic. None, or a name it
    /// does not know, and the compositor declines the combine, leaving the
    /// dissolve the incoming layer already carries.
    pub xfade: Option<String>,
}

/// A 3D look-up table: `size` texels a side, RGBA floats, red fastest, then
/// green, then blue - the order a `.cube` file lists its rows in and the
/// layout a `texture_3d` is uploaded from. A colour is looked up by its
/// own components: the table maps every input colour to an output one.
/// Floats, not bytes: a table read in log spreads seventeen stops over its
/// range, and eight bits of that would be steps a fifteenth of a stop
/// apart - bands in any sky.
#[derive(Clone, Debug, PartialEq)]
pub struct Lut {
    /// A hash of the contents, so a renderer can cache the upload.
    pub id: u64,
    /// Texels a side, at least 2.
    pub size: u32,
    /// `size³ × 4` floats, alpha 1.
    pub rgba: Arc<[f32]>,
}

impl Lut {
    /// A table from `size³` RGB triples, red fastest, as the table gives
    /// them - usually 0..=1, though a table made for log or for HDR may
    /// reach past either end. A table of the wrong length, or with a value
    /// that is not a number, is None.
    pub fn from_rgb(size: u32, rgb: &[f32]) -> Option<Lut> {
        let texels = (size as usize).checked_pow(3)?;
        if size < 2 || rgb.len() != texels * 3 || !rgb.iter().all(|value| value.is_finite()) {
            return None;
        }
        let mut rgba = Vec::with_capacity(texels * 4);
        for triple in rgb.chunks_exact(3) {
            rgba.extend_from_slice(triple);
            rgba.push(1.0);
        }
        let bytes: Vec<u8> = rgba.iter().flat_map(|value| value.to_le_bytes()).collect();
        let id = fnv64(&bytes) ^ u64::from(size);
        Some(Lut {
            id,
            size,
            rgba: rgba.into(),
        })
    }

    /// The table that changes nothing: what a pass without one binds.
    pub fn identity(size: u32) -> Lut {
        let size = size.max(2);
        let step = 1.0 / (size - 1) as f32;
        let mut rgb = Vec::with_capacity((size * size * size * 3) as usize);
        for b in 0..size {
            for g in 0..size {
                for r in 0..size {
                    rgb.extend_from_slice(&[r as f32 * step, g as f32 * step, b as f32 * step]);
                }
            }
        }
        Lut::from_rgb(size, &rgb).expect("a square table")
    }

    /// The colour the table maps `rgb` to, trilinearly interpolated - the
    /// same arithmetic the GPU's sampler does, for a CPU that wants it.
    pub fn sample(&self, rgb: [f32; 3]) -> [f32; 3] {
        let n = self.size as usize;
        let last = (n - 1) as f32;
        let at = |c: f32| {
            let x = c.clamp(0.0, 1.0) * last;
            let i = (x.floor() as usize).min(n - 2);
            (i, x - i as f32)
        };
        let (ri, rf) = at(rgb[0]);
        let (gi, gf) = at(rgb[1]);
        let (bi, bf) = at(rgb[2]);
        let texel = |r: usize, g: usize, b: usize| {
            let o = ((b * n + g) * n + r) * 4;
            [self.rgba[o], self.rgba[o + 1], self.rgba[o + 2]]
        };
        let lerp = |a: [f32; 3], b: [f32; 3], t: f32| {
            [
                a[0] + (b[0] - a[0]) * t,
                a[1] + (b[1] - a[1]) * t,
                a[2] + (b[2] - a[2]) * t,
            ]
        };
        let c00 = lerp(texel(ri, gi, bi), texel(ri + 1, gi, bi), rf);
        let c10 = lerp(texel(ri, gi + 1, bi), texel(ri + 1, gi + 1, bi), rf);
        let c01 = lerp(texel(ri, gi, bi + 1), texel(ri + 1, gi, bi + 1), rf);
        let c11 = lerp(texel(ri, gi + 1, bi + 1), texel(ri + 1, gi + 1, bi + 1), rf);
        lerp(lerp(c00, c10, gf), lerp(c01, c11, gf), bf)
    }
}

/// A title's words, baked into one grayscale map the size of its canvas:
/// each pixel holds the number of the word whose share of the canvas it
/// is - 1 for the first read, 2 for the second, up to [`RevealMap::LAST`] -
/// and [`RevealMap::NO_WORD`], 0, wherever no word's share reaches: the
/// canvas around a title, and the plate around its words. A word's share
/// is all it paints, its outline and shadow and the marks over its letters
/// included (see `concat_text::WordRect`), so an effect that lights or
/// hides one word lights or hides it whole and leaves the plate alone.
///
/// The first word and the plate were both 0 once, so a plate under a
/// title read as its first word: an effect hiding the words still to come
/// hid the plate with them. Numbering from 1 keeps them apart, and lets a
/// shader count words - "the third word" - without knowing how many a
/// title has.
///
/// This is how a per-word reveal effect works without the renderer or the
/// shader knowing what a "word" is: the layout that already happens to
/// paint a title is baked once into a texture, exactly as a colour look-up
/// table bakes a grade, and a shader reads it back with one comparison
/// against `progress`.
#[derive(Clone, Debug, PartialEq)]
pub struct RevealMap {
    /// A hash of the contents, so a renderer can cache the upload.
    pub id: u64,
    /// The canvas width this map was baked at.
    pub width: u32,
    /// The canvas height this map was baked at.
    pub height: u32,
    /// `width * height` bytes, one per pixel, red channel only.
    pub gray: Arc<[u8]>,
}

impl RevealMap {
    /// What a pixel no word's share reaches holds.
    pub const NO_WORD: u8 = 0;
    /// The highest word number a map holds: the 255th word and every one
    /// after it share it.
    pub const LAST: u8 = u8::MAX;

    /// A map `width` by `height`, `rects` each `(x, y, width, height)` in
    /// canvas pixels and in the order the words are read - the first is
    /// word 1. A pixel outside every rect is [`RevealMap::NO_WORD`]; one
    /// inside more than one keeps the later word's number, which is where
    /// two neighbours' shares meet on a pixel.
    pub fn from_rects(width: u32, height: u32, rects: &[(i32, i32, u32, u32)]) -> RevealMap {
        let mut gray = vec![RevealMap::NO_WORD; width as usize * height as usize];
        for (index, &(x, y, w, h)) in rects.iter().enumerate() {
            let value = u8::try_from(index + 1).unwrap_or(RevealMap::LAST);
            let x0 = x.clamp(0, width as i32) as u32;
            let y0 = y.clamp(0, height as i32) as u32;
            let x1 = (x + w as i32).clamp(0, width as i32) as u32;
            let y1 = (y + h as i32).clamp(0, height as i32) as u32;
            for row in y0..y1 {
                let start = row as usize * width as usize + x0 as usize;
                gray[start..start + (x1 - x0) as usize].fill(value);
            }
        }
        // Named by what it is made of - the size and the boxes, which fix
        // every byte - rather than by hashing the frame's worth of bytes.
        let mut made_of = Vec::with_capacity(8 + rects.len() * 16);
        for value in [width, height] {
            made_of.extend_from_slice(&value.to_le_bytes());
        }
        for &(x, y, w, h) in rects {
            made_of.extend_from_slice(&x.to_le_bytes());
            made_of.extend_from_slice(&y.to_le_bytes());
            made_of.extend_from_slice(&w.to_le_bytes());
            made_of.extend_from_slice(&h.to_le_bytes());
        }
        let id = fnv64(&made_of) ^ u64::from(width) ^ (u64::from(height) << 32);
        RevealMap {
            id,
            width,
            height,
            gray: gray.into(),
        }
    }

    /// The map with no words in it: what a pass without one binds, so a
    /// word effect over anything but a title changes nothing, and a
    /// two-by-two texture, so it is almost free to keep resident.
    pub fn identity() -> RevealMap {
        RevealMap::from_rects(2, 2, &[])
    }
}

/// FNV-1a, so a table's id needs no dependency and is the same on every
/// machine.
fn fnv64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_identity_table_returns_what_it_is_given() {
        let lut = Lut::identity(17);
        for rgb in [
            [0.0, 0.0, 0.0],
            [1.0, 1.0, 1.0],
            [0.25, 0.5, 0.75],
            [0.9, 0.1, 0.3],
        ] {
            let out = lut.sample(rgb);
            for (a, b) in out.iter().zip(rgb.iter()) {
                assert!((a - b).abs() < 0.01, "{rgb:?} -> {out:?}");
            }
        }
    }

    #[test]
    fn a_table_of_the_wrong_length_is_refused() {
        assert!(Lut::from_rgb(3, &[0.0; 26 * 3]).is_none());
        assert!(Lut::from_rgb(1, &[0.0; 3]).is_none());
        let mut broken = [0.5; 8 * 3];
        broken[4] = f32::NAN;
        assert!(Lut::from_rgb(2, &broken).is_none(), "not a number");
    }

    /// A table keeps its values as the file gave them, past either end and
    /// finer than eight bits.
    #[test]
    fn a_table_keeps_its_values_as_given() {
        let lut = Lut::from_rgb(2, &[0.1234567, -0.25, 1.75].repeat(8)).expect("a table");
        assert_eq!(lut.sample([0.3, 0.6, 0.9]), [0.1234567, -0.25, 1.75]);
        assert_ne!(
            lut.id,
            Lut::from_rgb(2, &[0.1234568, -0.25, 1.75].repeat(8))
                .expect("a table")
                .id
        );
    }

    #[test]
    fn the_identity_reveal_map_has_no_words() {
        let map = RevealMap::identity();
        assert!(map.gray.iter().all(|&g| g == 0));
    }

    #[test]
    fn words_are_numbered_from_one_and_outside_is_no_word() {
        let map = RevealMap::from_rects(10, 10, &[(0, 0, 2, 2), (5, 0, 2, 2), (0, 5, 2, 2)]);
        assert_eq!(map.gray[0], 1);
        assert_eq!(map.gray[5], 2);
        assert_eq!(map.gray[5 * 10], 3);
        // A pixel no rect covers - a plate's padding - is no word, and is
        // not the first word.
        assert_eq!(map.gray[9 * 10 + 9], RevealMap::NO_WORD);
        assert_ne!(map.gray[9 * 10 + 9], map.gray[0]);
    }

    /// Words past the 255th share the last number a byte holds.
    #[test]
    fn words_past_the_last_number_share_it() {
        let rects: Vec<(i32, i32, u32, u32)> = (0..300).map(|x| (x, 0, 1, 1)).collect();
        let map = RevealMap::from_rects(300, 1, &rects);
        assert_eq!(map.gray[253], 254);
        assert_eq!(map.gray[254], RevealMap::LAST);
        assert_eq!(map.gray[299], RevealMap::LAST);
    }

    /// Where two words' shares meet on a pixel, the later word has it.
    #[test]
    fn where_two_shares_meet_the_later_word_has_the_pixel() {
        let map = RevealMap::from_rects(4, 1, &[(0, 0, 3, 1), (2, 0, 2, 1)]);
        assert_eq!(&map.gray[..], &[1, 1, 2, 2]);
    }

    /// A stage's picture is the layer's size shrunk and rounded up, never
    /// less than a pixel, and a shrink of nothing is none.
    #[test]
    fn a_stage_draws_the_layer_shrunk_and_rounded_up() {
        let stage = |shrink: [u32; 2]| Stage {
            entry: "fs_small".to_owned(),
            shrink,
        };
        assert_eq!(stage([1, 1]).size(1920, 1080), (1920, 1080));
        assert_eq!(stage([4, 1]).size(1920, 1080), (480, 1080));
        assert_eq!(stage([16, 16]).size(1921, 1080), (121, 68));
        assert_eq!(stage([64, 64]).size(8, 8), (1, 1));
        assert_eq!(stage([0, 2]).size(10, 10), (10, 5));
    }

    #[test]
    fn a_single_word_is_word_one() {
        let map = RevealMap::from_rects(4, 4, &[(0, 0, 2, 2)]);
        assert_eq!(map.gray[0], 1);
        assert_eq!(map.gray[3], RevealMap::NO_WORD);
    }
}
