// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

// Word reveal: a title's words come in one at a time, in the order they
// are read (`reveal_word`). `word` - keyed by the Captions sheet to the
// moment each is said, or walked on at `pace` words a second - is the one
// the reading is on; a word comes in over the first `fade` of its turn and
// shows `dim` of itself before. A word not yet in gives way to what is
// around the words - the plate, where the title has one, or the clear
// canvas - so the plate behind it stays whole, and its outline and shadow
// go with it.

struct Params { word: f32, pace: f32, fade: f32, dim: f32 }

/// What is around the words above `uv`: the first pixel straight up that
/// is no word's - the plate, where the title has one, or the clear canvas.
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
    // How far into its own turn the word is: 0 as the reading reaches its
    // number, 1 as it reaches the next.
    let into = params.word + params.pace * frame.clip_time - w;
    let fade = params.fade / 100.0;
    var shown = select(0.0, 1.0, into >= -0.0005);
    if (fade > 0.001) {
        shown = clamp(into / fade, 0.0, 1.0);
    }
    let keep = mix(clamp(params.dim / 100.0, 0.0, 1.0), 1.0, shown);
    if (keep >= 0.9999) {
        return c;
    }
    let back = around(uv);
    // Mixed through their cover, so a half-shown white letter over a clear
    // canvas is white at half its cover, not grey.
    let a = mix(back.a, c.a, keep);
    let rgb = mix(back.rgb * back.a, c.rgb * c.a, keep) / max(a, 1e-6);
    return vec4<f32>(rgb, a);
}
