// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

// Word highlight: karaoke for a title. Its words are numbered in the order
// they are read (`reveal_word`), and `word` - keyed by the Captions sheet
// to the moment each is said, or walked on at `pace` words a second - is
// the one the reading is on. That word, or every word up to it, takes
// `color`: the light fill of letters outlined in a darker colour, the dark
// fill of ones outlined in a lighter colour (told apart at `split`), or
// the whole word - never the plate behind it, and the outline and the
// shadow only when asked. A `backing` with any alpha puts a box behind the
// lit word. Worked in the display encoding, where the swatches were picked.

struct Params { color: vec4<f32>, backing: vec4<f32>, mode: f32, ink: f32, measure: f32, split: f32, soft: f32, word: f32, pace: f32 }

/// The number of the word the reading is on: `word`, carried on at `pace`
/// words a second since the clip began. A word's turn starts the moment
/// the reading reaches its number.
fn reading() -> f32 {
    return floor(params.word + params.pace * frame.clip_time + 0.0005);
}

/// What is around the words above `uv`: the first pixel straight up that
/// is no word's - the plate, where the title has one, or the clear canvas
/// - so a pixel of the plate can be told from a letter on it.
fn around(uv: vec2<f32>) -> vec4<f32> {
    // Two rows a step: a 4K title's tallest stack of lines in reach, and
    // the plate a title keeps above its words (two rows at the least, see
    // concat_text::word_regions) never stepped over.
    let up = 2.0 * texel().y;
    var y = uv.y;
    for (var i = 0; i < 2048; i++) {
        y -= up;
        if (y < 0.0) {
            break;
        }
        let at = vec2<f32>(uv.x, y);
        if (reveal_word(at) < 0.5) {
            return sample(at);
        }
    }
    return vec4<f32>(0.0);
}

fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample(uv);
    let w = reveal_word(uv);
    if (w < 0.5) {
        return c;
    }
    let at = reading();
    // Apart, not as one call's arguments: a `<` and a `>` among them would
    // read as a template's brackets.
    let being_read = abs(w - at) < 0.5;
    let read_so_far = w < at + 0.5;
    let every = params.mode > 0.5;
    let lit = select(being_read, read_so_far, every);
    if (!lit) {
        return c;
    }
    let back = around(uv);
    let plated = back.a > 0.004;
    // How much of the pixel is letter: all of it over a clear canvas, where
    // a straight colour is the letter's own however little it covers, or
    // how far it strays from the plate's colour over a plate.
    var letter = select(0.0, 1.0, c.a > 0.002);
    if (plated) {
        letter = smoothstep(0.02, 0.12, length(c.rgb - back.rgb) + abs(c.a - back.a));
    }
    // Which of a letter's paint takes the colour, by how light it is -
    // its brightest channel, which tells a blue fill from a black outline,
    // or its luminance, which tells a red fill from a white one, as
    // `measure` says - split where `split` says: halfway between the
    // title's fill and its outline, as the Captions sheet sets it.
    let soft = max(params.soft, 0.005);
    let level = select(max(max(c.r, c.g), c.b), luma(c.rgb), params.measure > 0.5);
    let light = smoothstep(params.split - soft, params.split + soft, level);
    var share = 1.0;
    if (params.ink < 0.5) {
        share = light;
    } else if (params.ink < 1.5) {
        share = 1.0 - light;
    }
    let lit_rgb = mix(c.rgb, params.color.rgb, clamp(letter * share * params.color.a, 0.0, 1.0));
    let box = params.backing;
    if (box.a <= 0.0) {
        return vec4<f32>(lit_rgb, c.a);
    }
    if (plated) {
        // The box takes the plate's place behind the word, under its letters.
        let under = mix(c.rgb, box.rgb, box.a);
        return vec4<f32>(mix(under, lit_rgb, letter), c.a);
    }
    // Over a clear canvas the letters lie over the box.
    let a = c.a + box.a * (1.0 - c.a);
    return vec4<f32>((lit_rgb * c.a + box.rgb * box.a * (1.0 - c.a)) / max(a, 1e-6), a);
}
