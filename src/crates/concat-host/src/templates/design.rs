// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! The templates the app ships, made the way a person makes one: each is
//! built here through the engine's own commands, packed by [`super::save`]
//! as any template is, and given a poster the compositor draws at a moment
//! that shows what it is. Nothing in `templates/<id>/template.json` is
//! written by hand.
//!
//! To change one, change it here and write them all again on a machine
//! with a GPU:
//!
//! ```sh
//! cargo test -p concat-host --lib -- --ignored draw_the_built_in_templates
//! ```
//!
//! With `CONCAT_TEMPLATE_FRAMES` naming a folder, a sheet of each
//! template's frames, one every half second, lands there too, for looking
//! the whole edit over.
//!
//! Every design is original, on the habits short sales videos share: a
//! hook in the first second, the product in every shot, the price and a
//! button to press at the end, and nothing that matters where the apps
//! they are posted to lay their own buttons and captions. The words are
//! Vietnamese, set in bundled faces that spell every Vietnamese letter.
//! None carries music: nothing is licensed to ship with the app, and a
//! seller adds the sound where they post.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use concat_project::commands::{ClipPatch, MotionSlot, NewMedia};
use concat_project::model::{
    AppliedFilter, Background, KeyEase, KeyProperty, Mask, MaskShape, MaskSource, RunStyle,
    ShapeGradient, ShapeKind, ShapeShadow, ShapeStyle, TextAlign, TextRun, TextStyle,
    VideoSettings,
};
use concat_project::{Command, DocumentSettings, Editor};

use super::SlotFill;
use crate::preview::{FrameSpec, Monitor};
use crate::{AppDirs, Session, Titles, media};

/// The frame every built-in template is made for: upright 1080p, as the
/// short-video apps take it.
const WIDTH: u32 = 1080;
const HEIGHT: u32 = 1920;

/// The poster's size: the frame at two fifths, sharp on a gallery card
/// twice as dense as it is shown.
const POSTER_WIDTH: u32 = 432;
const POSTER_HEIGHT: u32 = 768;

/// FFmpeg's JPEG quantiser for the poster, 2 the best.
const POSTER_QUALITY: u8 = 3;

/// One frame of a contact sheet, and how many sit in a row.
const SHEET_WIDTH: u32 = 216;
const SHEET_HEIGHT: u32 = 384;
const SHEET_COLUMNS: u32 = 10;

// The faces, each one that spells every Vietnamese letter.
const VIETNAM: &str = "Be Vietnam Pro";
const ANTON: &str = "Anton";
const PAYTONE: &str = "Paytone One";
const SCRIPT: &str = "Dancing Script";
const BANGERS: &str = "Bangers";

/// What stands in for a slot on the poster: footage the seller has not
/// shot yet, drawn as a neutral frame.
#[derive(Clone, Copy, Debug)]
enum StandIn {
    /// A studio sweep, light, with a soft pool of light where the product
    /// would stand.
    Product,
    /// A darker room with a head and shoulders in it, for a slot where the
    /// seller talks to the camera.
    Person,
}

/// One template being made.
struct Design {
    /// Its folder's name and what names it to the API.
    id: &'static str,
    /// What the gallery calls it: document data, so in Vietnamese, the
    /// language of its words.
    name: &'static str,
    /// The instant the poster shows.
    poster_at: f64,
    editor: Editor,
    /// What stands in for each slot on the poster, by media id.
    stand_ins: Vec<(String, StandIn)>,
}

impl Design {
    fn new(id: &'static str, name: &'static str, poster_at: f64) -> Design {
        let editor = Editor::with_video(VideoSettings {
            width: WIDTH,
            height: HEIGHT,
            rate_num: 30,
            rate_den: 1,
            ..VideoSettings::default()
        });
        Design {
            id,
            name,
            poster_at,
            editor,
            stand_ins: Vec::new(),
        }
    }

    /// One command through the engine, which must take it; the id it
    /// minted, if any.
    fn run(&mut self, command: Command) -> Option<String> {
        let said = format!("{command:?}");
        match self.editor.apply(command) {
            Ok(outcome) => outcome.created_id,
            Err(error) => panic!("{}: the engine refused {said}: {error}", self.id),
        }
    }

    /// The lane `index` up from the bottom, made when there are fewer.
    fn lane(&mut self, index: usize) -> String {
        while self.editor.project().active().tracks.len() <= index {
            self.run(Command::AddTrack { bottom: false });
        }
        self.editor.project().active().tracks[index].id.clone()
    }

    /// What fills the frame behind a picture that does not: the picture
    /// itself, enlarged and blurred, so footage shot the wide way still
    /// fills an upright frame.
    fn blur_behind(&mut self) {
        let timeline_id = self.editor.project().active().id.clone();
        self.run(Command::SetTimelineBackground {
            timeline_id,
            background: Background::Blur {
                amount: Background::DEFAULT_BLUR,
            },
        });
    }

    /// A slot: a placeholder named for the shot it wants, its clip on
    /// lane `lane` for `seconds` from `start`.
    fn slot(
        &mut self,
        lane: usize,
        name: &str,
        (start, seconds): (f64, f64),
        stand_in: StandIn,
    ) -> String {
        let lane = self.lane(lane);
        let number = self.stand_ins.len() + 1;
        let media_id = self
            .run(Command::AddMedia {
                item: NewMedia {
                    path: format!("slot-{number}.mp4"),
                    name: name.to_owned(),
                    duration: Some(seconds),
                    kind: concat_project::model::MediaKind::Video,
                    width: Some(WIDTH),
                    height: Some(HEIGHT),
                    frame_rate: Some(30.0),
                    frame_rate_fraction: Some("30/1".to_owned()),
                    video_codec: Some("h264".to_owned()),
                    audio_codec: Some("aac".to_owned()),
                    has_audio: true,
                    audio_tracks: Vec::new(),
                    origin: None,
                    color_space: Default::default(),
                },
            })
            .expect("a media id");
        self.run(Command::SetMediaPlaceholder {
            media_id: media_id.clone(),
            placeholder: true,
        });
        let clip = self
            .run(Command::AddClip {
                media_id: media_id.clone(),
                track_id: lane,
                start,
                ripple: false,
            })
            .expect("a clip id");
        self.stand_ins.push((media_id, stand_in));
        clip
    }

    /// A title on lane `lane`, its middle - or for a left-aligned one its
    /// left edge - at `(x, y)` off the frame's centre, in frame widths and
    /// heights.
    fn title(
        &mut self,
        lane: usize,
        (start, seconds): (f64, f64),
        style: TextStyle,
        (x, y): (f64, f64),
    ) -> String {
        let lane = self.lane(lane);
        let clip = self
            .run(Command::AddTextClip {
                track_id: Some(lane),
                above: false,
                start,
                style: Some(style),
                duration: Some(seconds),
                offset_y: Some(y),
            })
            .expect("a clip id");
        self.place(&clip, x, y);
        clip
    }

    /// A shape on lane `lane`, called `name` there, its middle at `(x, y)`.
    fn shape(
        &mut self,
        lane: usize,
        (start, seconds): (f64, f64),
        name: &str,
        style: ShapeStyle,
        (x, y): (f64, f64),
    ) -> String {
        let lane = self.lane(lane);
        let clip = self
            .run(Command::AddShapeClip {
                track_id: Some(lane),
                above: false,
                start,
                style: Some(style),
                duration: Some(seconds),
                name: name.to_owned(),
            })
            .expect("a clip id");
        self.place(&clip, x, y);
        clip
    }

    fn place(&mut self, clip: &str, x: f64, y: f64) {
        self.run(Command::SetClipTransform {
            clip_id: clip.to_owned(),
            scale: None,
            offset_x: Some(x),
            offset_y: Some(y),
            rotation: None,
            stretch_x: None,
            stretch_y: None,
        });
    }

    fn turn(&mut self, clip: &str, degrees: f64) {
        self.run(Command::SetClipTransform {
            clip_id: clip.to_owned(),
            scale: None,
            offset_x: None,
            offset_y: None,
            rotation: Some(degrees),
            stretch_x: None,
            stretch_y: None,
        });
    }

    fn scale(&mut self, clip: &str, scale: f64) {
        self.run(Command::SetClipTransform {
            clip_id: clip.to_owned(),
            scale: Some(scale),
            offset_x: None,
            offset_y: None,
            rotation: None,
            stretch_x: None,
            stretch_y: None,
        });
    }

    fn motion(&mut self, clip: &str, slot: MotionSlot, kind: &str, seconds: f64, amount: f64) {
        self.run(Command::SetClipMotion {
            clip_id: clip.to_owned(),
            slot,
            kind: Some(Some(kind.to_owned())),
            seconds: Some(seconds),
            amount: matches!(slot, MotionSlot::Loop).then_some(amount),
        });
    }

    /// How a clip comes on.
    fn enter(&mut self, clip: &str, kind: &str, seconds: f64) {
        self.motion(clip, MotionSlot::In, kind, seconds, 1.0);
    }

    /// How a clip goes off.
    fn exit(&mut self, clip: &str, kind: &str, seconds: f64) {
        self.motion(clip, MotionSlot::Out, kind, seconds, 1.0);
    }

    /// What a clip does all along: a lap every `seconds`, at `amount`.
    fn cycle(&mut self, clip: &str, kind: &str, seconds: f64, amount: f64) {
        self.motion(clip, MotionSlot::Loop, kind, seconds, amount);
    }

    /// A slow push in or pull out across the whole clip: scale keyed from
    /// `from` at its head to `to` at its tail.
    fn zoom(&mut self, clip: &str, from: f64, to: f64) {
        for (at, value) in [(0.0, from), (1.0, to)] {
            self.run(Command::SetClipKey {
                clip_id: clip.to_owned(),
                property: KeyProperty::Scale,
                at,
                value,
                ease: KeyEase::IN_OUT,
            });
        }
    }

    /// A transition `seconds` long on lane `lane`, centred on the cut at
    /// `cut`, called `name` there: the package's name in Vietnamese, as a
    /// Vietnamese window would have named it.
    fn transition(&mut self, lane: usize, cut: f64, seconds: f64, id: &str, name: &str) {
        let lane = self.lane(lane);
        let start = cut - seconds / 2.0;
        let clip = self
            .run(Command::AddTransitionClip {
                track_id: Some(lane),
                start,
                duration: Some(seconds),
                transition_id: id.to_owned(),
                name: name.to_owned(),
            })
            .expect("a clip id");
        let placed = self
            .editor
            .project()
            .active()
            .clip(&clip)
            .map(|clip| clip.start);
        assert_eq!(placed, Some(start), "{}: {id} landed off its cut", self.id);
    }

    fn patch(&mut self, clip: &str, patch: ClipPatch) {
        self.run(Command::UpdateClip {
            clip_id: clip.to_owned(),
            patch,
        });
    }

    /// One package on a clip's picture chain, with the knobs given.
    fn effect(&mut self, clip: &str, id: &str, knobs: &[(&str, f64)]) {
        let mut link = AppliedFilter::new(id);
        link.params = knobs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), *value))
            .collect();
        self.patch(
            clip,
            ClipPatch {
                video_effects: Some(vec![link]),
                ..ClipPatch::default()
            },
        );
    }

    /// A clip's own sound off: a quick cut of product shots, whose sound
    /// would stutter at every cut.
    fn silence(&mut self, clip: &str) {
        self.patch(
            clip,
            ClipPatch {
                volume: Some(0.0),
                ..ClipPatch::default()
            },
        );
    }

    /// A clip's sound faded in and out over `seconds`, so a cut does not
    /// click.
    fn soften(&mut self, clip: &str, seconds: f64) {
        self.patch(
            clip,
            ClipPatch {
                fade_in: Some(seconds),
                fade_out: Some(seconds),
                ..ClipPatch::default()
            },
        );
    }

    /// What every design must hold to before it is written: between three
    /// and six slots, the upright frame, and no two clips on one lane at
    /// once.
    fn check(&self) {
        let project = self.editor.project();
        let timeline = project.active();
        assert_eq!(
            (timeline.video.width, timeline.video.height),
            (WIDTH, HEIGHT),
            "{}",
            self.id
        );
        let slots = project.media.iter().filter(|item| item.placeholder).count();
        assert!((3..=6).contains(&slots), "{}: {slots} slots", self.id);
        for track in &timeline.tracks {
            let mut spans: Vec<(f64, f64, &str)> = timeline
                .clips
                .iter()
                .filter(|clip| clip.track_id == track.id)
                .map(|clip| (clip.start, clip.start + clip.duration, clip.name.as_str()))
                .collect();
            spans.sort_by(|left, right| left.0.total_cmp(&right.0));
            for pair in spans.windows(2) {
                assert!(
                    pair[0].1 <= pair[1].0 + 1e-9,
                    "{}: {:?} and {:?} share lane {}",
                    self.id,
                    pair[0].2,
                    pair[1].2,
                    track.id
                );
            }
        }
    }
}

/// Words in one face, at one weight and size, in one colour, with no
/// shadow: what every title here starts from.
fn words(content: &str, family: &str, weight: u16, size: f64, color: &str) -> TextStyle {
    TextStyle {
        content: content.to_owned(),
        font_family: family.to_owned(),
        font_weight: f64::from(weight),
        font_size: size,
        color: color.to_owned(),
        shadow: false,
        ..TextStyle::default()
    }
}

/// `style` on a plate of `color`, its corners rounded by `radius` and the
/// words `pad` in from its edges, each as a fraction of frame height.
fn on_plate(style: TextStyle, color: &str, radius: f64, (pad_x, pad_y): (f64, f64)) -> TextStyle {
    TextStyle {
        background: color.to_owned(),
        background_radius: radius,
        background_padding_x: pad_x,
        background_padding_y: pad_y,
        ..style
    }
}

/// `style` outlined in `color`, `width` of the frame's height thick.
fn outlined(style: TextStyle, color: &str, width: f64) -> TextStyle {
    TextStyle {
        stroke_color: color.to_owned(),
        stroke_width: width,
        ..style
    }
}

/// A look of its own for the first `part` of `content`.
fn run(content: &str, part: &str, style: RunStyle) -> TextRun {
    let byte = content
        .find(part)
        .unwrap_or_else(|| panic!("{part:?} is not in {content:?}"));
    let start = content[..byte].chars().count();
    TextRun {
        start,
        end: start + part.chars().count(),
        style,
    }
}

/// A colour of its own, and a size, for a stretch of words.
fn tinted(color: &str, scale: Option<f64>) -> RunStyle {
    RunStyle {
        color: Some(color.to_owned()),
        font_scale: scale,
        ..RunStyle::default()
    }
}

/// `#rrggbb` as a colour knob holds it: packed RGBA in one number, opaque.
fn packed(color: &str) -> f64 {
    let rgb = u32::from_str_radix(color.trim_start_matches('#'), 16).expect("#rrggbb");
    f64::from((rgb << 8) | 0xff)
}

/// A soft shadow under a shape.
fn shadow() -> Option<ShapeShadow> {
    Some(ShapeShadow {
        color: "#00000066".to_owned(),
        blur: 0.012,
        distance: 0.006,
        angle: 90.0,
    })
}

/// An arrow pointing down, `width` long, in `color`.
fn arrow_down(color: &str, width: f64) -> ShapeStyle {
    ShapeStyle {
        kind: ShapeKind::Arrow,
        width,
        fill: color.to_owned(),
        stroke: color.to_owned(),
        stroke_width: 0.011,
        shadow: shadow(),
        ..ShapeStyle::default()
    }
}

/// "Giới thiệu sản phẩm": a product brought on in four shots - a hook, two
/// selling points, the price and a button to buy - in teal, navy and a
/// warm yellow, fifteen seconds long.
fn product_intro() -> Design {
    const TEAL: &str = "#0f9d8a";
    const NAVY: &str = "#0b2545";
    const YELLOW: &str = "#ffd23f";
    const RED: &str = "#e63946";
    const WHITE: &str = "#ffffff";
    // The lanes, bottom up.
    const SHOTS: usize = 0;
    const CUTS: usize = 1;
    const HANDLE: usize = 2;
    const HOOK: usize = 3;
    const POINTS: usize = 4;
    const MORE_POINTS: usize = 5;
    const SEAL: usize = 6;
    const PRICE: usize = 7;
    const WAS: usize = 8;
    const BUTTON: usize = 9;
    const ARROW: usize = 10;

    let mut design = Design::new("pao.template-product-intro", "Giới thiệu sản phẩm", 2.0);
    design.blur_behind();

    let shots = [
        ("Toàn cảnh sản phẩm", (0.0, 4.0), 1.0, 1.12),
        ("Cận cảnh chi tiết", (4.0, 3.5), 1.14, 1.0),
        ("Lúc dùng sản phẩm", (7.5, 3.5), 1.0, 1.1),
        ("Sản phẩm và giá", (11.0, 4.0), 1.1, 1.0),
    ];
    for (name, span, from, to) in shots {
        let clip = design.slot(SHOTS, name, span, StandIn::Product);
        design.zoom(&clip, from, to);
        design.soften(&clip, 0.15);
    }
    design.transition(CUTS, 4.0, 0.5, "concat.push", "Đẩy");
    design.transition(CUTS, 7.5, 0.5, "concat.zoom-transition", "Thu phóng");
    design.transition(CUTS, 11.0, 0.5, "concat.whip-pan", "Lia nhanh");

    // The shop's name, all along, under the app's own tabs.
    let handle = on_plate(
        words("@tenshopcuaban", VIETNAM, 700, 0.017, WHITE),
        "#0b254599",
        0.02,
        (0.018, 0.008),
    );
    let handle = design.title(HANDLE, (0.0, 15.0), handle, (0.0, -0.385));
    design.enter(&handle, "fade", 0.4);

    // The hook: what it is, then the headline word by word.
    let kicker = on_plate(
        words("MỚI RA MẮT", VIETNAM, 900, 0.021, NAVY),
        YELLOW,
        0.02,
        (0.022, 0.01),
    );
    let kicker = design.title(HOOK, (0.1, 3.65), kicker, (0.0, -0.265));
    design.enter(&kicker, "pop", 0.35);
    design.exit(&kicker, "fade", 0.25);
    let headline = "SIÊU PHẨM\nĐÃ VỀ!";
    let hook = TextStyle {
        shadow: true,
        line_height: 1.08,
        runs: vec![run(headline, "ĐÃ VỀ!", tinted(YELLOW, Some(1.3)))],
        ..outlined(words(headline, VIETNAM, 900, 0.05, WHITE), NAVY, 0.005)
    };
    let hook = design.title(POINTS, (0.2, 3.55), hook, (0.0, -0.15));
    design.effect(
        &hook,
        "concat.word-appear",
        &[("pace", 5.0), ("fade", 40.0)],
    );
    design.exit(&hook, "zoom-in", 0.3);

    // The selling points, each sliding in over its shot: centred left of
    // the middle, clear of the buttons the apps lay down the right, since
    // a centred title wraps at the frame's width and one anchored at its
    // edge at half of it.
    let points = [
        (POINTS, "01  Chất liệu cao cấp", (4.35, 2.9), 0.17),
        (POINTS, "02  Thiết kế tiện lợi", (7.85, 2.9), 0.17),
        (MORE_POINTS, "03  Giao hàng tận nơi", (8.35, 2.4), 0.24),
    ];
    for (lane, point, span, y) in points {
        let number = &point[..2];
        let look = TextStyle {
            runs: vec![run(point, number, tinted(TEAL, Some(1.15)))],
            ..on_plate(
                words(point, VIETNAM, 700, 0.028, NAVY),
                "#ffffffee",
                0.014,
                (0.022, 0.012),
            )
        };
        let clip = design.title(lane, span, look, (-0.1, y));
        design.enter(&clip, "slide-right", 0.4);
        design.exit(&clip, "fade", 0.25);
    }

    // The price on a seal, the old price struck through over it.
    let seal = ShapeStyle {
        kind: ShapeKind::Star,
        points: 18,
        inner_radius: 0.87,
        width: 0.24,
        fill: YELLOW.to_owned(),
        gradient: Some(ShapeGradient {
            radial: true,
            color: "#ffb703".to_owned(),
            angle: 90.0,
        }),
        shadow: shadow(),
        ..ShapeStyle::default()
    };
    let at = (0.17, -0.15);
    let seal = design.shape(SEAL, (11.3, 3.7), "Huy hiệu giá", seal, at);
    let price = "CHỈ\n199K";
    let tag = TextStyle {
        line_height: 0.95,
        runs: vec![run(price, "CHỈ", tinted(NAVY, Some(0.42)))],
        ..words(price, ANTON, 400, 0.066, RED)
    };
    let tag = design.title(PRICE, (11.3, 3.7), tag, at);
    for clip in [&seal, &tag] {
        design.turn(clip, -10.0);
        design.enter(clip, "pop", 0.45);
        design.cycle(clip, "pulse", 1.2, 0.7);
    }
    let was = TextStyle {
        strikethrough: true,
        shadow: true,
        ..words("350K", ANTON, 400, 0.03, WHITE)
    };
    let was = design.title(WAS, (11.5, 3.5), was, (0.12, -0.3));
    design.turn(&was, -10.0);
    design.enter(&was, "pop", 0.35);

    // The button to press, and where.
    let button = on_plate(
        words("MUA NGAY", VIETNAM, 900, 0.044, WHITE),
        RED,
        0.06,
        (0.05, 0.017),
    );
    let button = design.title(BUTTON, (12.0, 3.0), button, (0.0, 0.215));
    design.enter(&button, "pop", 0.4);
    design.cycle(&button, "heartbeat", 1.0, 0.8);
    let arrow = design.shape(
        ARROW,
        (12.3, 2.7),
        "Mũi tên",
        arrow_down(WHITE, 0.07),
        (0.0, 0.31),
    );
    design.turn(&arrow, 90.0);
    design.enter(&arrow, "fade", 0.3);
    design.cycle(&arrow, "float", 0.9, 0.6);

    design
}

/// "Flash sale": five quick shots under a red band - FLASH SALE, half
/// off, today only - cut on flashes, ten seconds long, and loud in red,
/// yellow and black.
fn flash_sale() -> Design {
    const RED: &str = "#e8112d";
    const YELLOW: &str = "#ffd400";
    const INK: &str = "#111111";
    const WHITE: &str = "#ffffff";
    const SHOTS: usize = 0;
    const CUTS: usize = 1;
    const BAND: usize = 2;
    const BANNER: usize = 3;
    const BADGE: usize = 4;
    const BADGE_TEXT: usize = 5;
    const TODAY: usize = 6;
    const LOW: usize = 7;
    const SPARKS: usize = 8;
    const MORE_SPARKS: usize = 9;
    const ARROW: usize = 10;

    let mut design = Design::new("pao.template-flash-sale", "Flash sale", 1.6);
    design.blur_behind();

    let shots = [
        ("Sản phẩm chính", (0.0, 1.8)),
        ("Góc khác", (1.8, 1.8)),
        ("Chi tiết", (3.6, 1.8)),
        ("Màu, mẫu khác", (5.4, 1.8)),
        ("Chốt đơn", (7.2, 2.8)),
    ];
    for (index, (name, span)) in shots.into_iter().enumerate() {
        let clip = design.slot(SHOTS, name, span, StandIn::Product);
        let (from, to) = if index % 2 == 0 {
            (1.0, 1.1)
        } else {
            (1.1, 1.0)
        };
        design.zoom(&clip, from, to);
        design.silence(&clip);
    }
    design.transition(CUTS, 1.8, 0.3, "concat.flash-transition", "Lóe sáng");
    design.transition(CUTS, 3.6, 0.3, "concat.glitch-transition", "Glitch");
    design.transition(CUTS, 5.4, 0.3, "concat.flash-transition", "Lóe sáng");
    design.transition(CUTS, 7.2, 0.4, "concat.zoom-blur-transition", "Mờ phóng");

    // The band and its words, all along.
    let band = ShapeStyle {
        kind: ShapeKind::Parallelogram,
        width: 0.6,
        height: 0.12,
        fill: RED.to_owned(),
        gradient: Some(ShapeGradient {
            radial: false,
            color: "#b5001b".to_owned(),
            angle: 90.0,
        }),
        shadow: shadow(),
        ..ShapeStyle::default()
    };
    let band = design.shape(BAND, (0.0, 10.0), "Băng đỏ", band, (0.0, -0.33));
    design.enter(&band, "slide-right", 0.35);
    let banner = TextStyle {
        tracking: 0.004,
        ..outlined(words("FLASH SALE", ANTON, 400, 0.066, YELLOW), INK, 0.004)
    };
    let banner = design.title(BANNER, (0.15, 9.85), banner, (0.0, -0.333));
    design.enter(&banner, "pop", 0.4);
    design.cycle(&banner, "pulse", 0.8, 0.6);

    // Half off, on a yellow disc.
    let disc = ShapeStyle {
        kind: ShapeKind::Circle,
        width: 0.21,
        fill: YELLOW.to_owned(),
        stroke: RED.to_owned(),
        stroke_width: 0.008,
        shadow: shadow(),
        ..ShapeStyle::default()
    };
    let at = (0.2, -0.13);
    let disc = design.shape(BADGE, (0.5, 9.5), "Huy hiệu giảm giá", disc, at);
    let off = "-50%";
    let off = TextStyle {
        runs: vec![run(off, "%", tinted(RED, Some(0.6)))],
        ..words(off, ANTON, 400, 0.07, RED)
    };
    let off = design.title(BADGE_TEXT, (0.5, 9.5), off, at);
    for clip in [&disc, &off] {
        design.turn(clip, -12.0);
        design.enter(clip, "pop", 0.45);
        design.cycle(clip, "heartbeat", 0.9, 1.0);
    }

    // Today only, under the band.
    let today = "CHỈ HÔM NAY";
    let today = TextStyle {
        runs: vec![run(today, "HÔM NAY", tinted(YELLOW, None))],
        ..on_plate(
            words(today, VIETNAM, 900, 0.032, WHITE),
            INK,
            0.006,
            (0.022, 0.01),
        )
    };
    let today = design.title(TODAY, (0.9, 9.1), today, (-0.12, -0.245));
    design.turn(&today, -3.0);
    design.enter(&today, "slide-left", 0.35);
    design.cycle(&today, "pulse", 1.1, 0.5);

    // Sparks round the disc.
    let spark = |color: &str, width: f64| ShapeStyle {
        kind: ShapeKind::Star,
        points: 4,
        inner_radius: 0.32,
        width,
        fill: color.to_owned(),
        ..ShapeStyle::default()
    };
    let first = design.shape(
        SPARKS,
        (0.7, 9.3),
        "Lấp lánh",
        spark(WHITE, 0.05),
        (0.43, -0.23),
    );
    let second = design.shape(
        MORE_SPARKS,
        (0.85, 9.15),
        "Lấp lánh",
        spark(YELLOW, 0.035),
        (-0.02, -0.1),
    );
    for clip in [&first, &second] {
        design.enter(clip, "zoom-in", 0.3);
        design.cycle(clip, "pulse", 0.7, 2.0);
    }

    // Few left, then the order button, low in the frame.
    let few = on_plate(
        words("SỐ LƯỢNG CÓ HẠN", VIETNAM, 900, 0.03, WHITE),
        RED,
        0.012,
        (0.024, 0.012),
    );
    let few = design.title(LOW, (3.7, 3.4), few, (0.0, 0.2));
    design.enter(&few, "rise", 0.4);
    design.exit(&few, "fade", 0.25);
    let order = on_plate(
        words("CHỐT ĐƠN NGAY", VIETNAM, 900, 0.036, RED),
        YELLOW,
        0.06,
        (0.035, 0.015),
    );
    let order = design.title(LOW, (7.35, 2.65), order, (0.0, 0.215));
    design.enter(&order, "pop", 0.4);
    design.cycle(&order, "heartbeat", 0.9, 1.0);
    let arrow = design.shape(
        ARROW,
        (7.6, 2.4),
        "Mũi tên",
        arrow_down(WHITE, 0.07),
        (0.0, 0.31),
    );
    design.turn(&arrow, 90.0);
    design.enter(&arrow, "fade", 0.25);
    design.cycle(&arrow, "float", 0.8, 0.6);

    design
}

/// "Review nhanh": the seller talks to the camera the whole way, three
/// close-ups of the product pop up as cards over them, a rating and an
/// honest-review tag sit at the top, and it ends stamped ĐÁNG MUA with the
/// good points lit one by one. Fifteen seconds, in pink and gold.
fn quick_review() -> Design {
    const PINK: &str = "#ff3e7f";
    const GOLD: &str = "#ffc531";
    const INK: &str = "#16161d";
    const RED: &str = "#e63946";
    const WHITE: &str = "#ffffff";
    const TALK: usize = 0;
    const CARDS: usize = 1;
    const TAG: usize = 2;
    const STARS: usize = 3;
    const SCORE: usize = 8;
    const STAMP: usize = 9;
    const STAMP_TEXT: usize = 10;
    const GOOD: usize = 11;
    const LINK: usize = 12;

    let mut design = Design::new("pao.template-quick-review", "Review nhanh", 13.6);
    design.blur_behind();

    // The seller, talking, the whole way: their sound is the video's.
    let talk = design.slot(
        TALK,
        "Video bạn nói (quay selfie)",
        (0.0, 15.0),
        StandIn::Person,
    );
    design.soften(&talk, 0.2);

    // Three close-ups as rounded cards over the chest, where the face is
    // not. The mask keeps a square of the picture's shorter side, so a
    // card is square whichever way it was shot.
    let card_mask = Mask {
        source: MaskSource::Shape {
            shape: MaskShape::Rectangle,
            width: 1.0,
            height: 1.0,
            roundness: 0.2,
        },
        ..Mask::of("mask-1", "", MaskShape::Rectangle)
    };
    let cards = [
        ("Cận cảnh: mặt trước", (2.0, 3.0)),
        ("Cận cảnh: chi tiết", (5.6, 3.0)),
        ("Cận cảnh: khi dùng", (9.2, 2.8)),
    ];
    for (name, span) in cards {
        let card = design.slot(CARDS, name, span, StandIn::Product);
        design.scale(&card, 0.56);
        design.place(&card, 0.0, 0.12);
        design.patch(
            &card,
            ClipPatch {
                masks: Some(vec![card_mask.clone()]),
                ..ClipPatch::default()
            },
        );
        design.silence(&card);
        design.enter(&card, "pop", 0.4);
        design.exit(&card, "zoom-out", 0.3);
        design.cycle(&card, "float", 2.4, 0.5);
    }

    // The tag, top left, all along.
    let tag = TextStyle {
        align: TextAlign::Left,
        ..on_plate(
            words("REVIEW THẬT", VIETNAM, 900, 0.025, WHITE),
            PINK,
            0.024,
            (0.024, 0.011),
        )
    };
    let tag = design.title(TAG, (0.0, 15.0), tag, (-0.42, -0.385));
    design.enter(&tag, "slide-right", 0.4);

    // Five stars coming on one after another, and the score beside them.
    let star = ShapeStyle {
        kind: ShapeKind::Star,
        points: 5,
        inner_radius: 0.48,
        width: 0.042,
        corner_radius: 0.15,
        fill: GOLD.to_owned(),
        shadow: shadow(),
        ..ShapeStyle::default()
    };
    for index in 0..5 {
        let start = 0.6 + 0.12 * index as f64;
        let x = (128.0 + 92.0 * index as f64 - 540.0) / f64::from(WIDTH);
        let clip = design.shape(
            STARS + index,
            (start, 15.0 - start),
            "Ngôi sao",
            star.clone(),
            (x, -0.32),
        );
        design.enter(&clip, "pop", 0.3);
    }
    let score = TextStyle {
        align: TextAlign::Left,
        shadow: true,
        runs: vec![run("5/5", "/5", tinted(WHITE, Some(0.7)))],
        ..words("5/5", ANTON, 400, 0.034, GOLD)
    };
    let score = design.title(SCORE, (1.3, 13.7), score, (0.08, -0.32));
    design.enter(&score, "fade", 0.3);

    // The verdict: a stamp, then the good points lit as they are read.
    let stamp = ShapeStyle {
        kind: ShapeKind::Square,
        width: 0.4,
        height: 0.105,
        corner_radius: 0.3,
        fill: "#ffffffe6".to_owned(),
        stroke: RED.to_owned(),
        stroke_width: 0.008,
        shadow: shadow(),
        ..ShapeStyle::default()
    };
    let at = (0.0, -0.03);
    let stamp = design.shape(STAMP, (11.8, 3.2), "Con dấu", stamp, at);
    let verdict = words("ĐÁNG MUA", VIETNAM, 900, 0.046, RED);
    let verdict = design.title(STAMP_TEXT, (11.8, 3.2), verdict, at);
    for clip in [&stamp, &verdict] {
        design.turn(clip, -8.0);
        design.enter(clip, "zoom-out", 0.3);
    }
    let good = TextStyle {
        shadow: true,
        ..outlined(
            words("Đẹp, bền, giá hời", VIETNAM, 900, 0.03, WHITE),
            INK,
            0.004,
        )
    };
    let good = design.title(GOOD, (12.3, 2.7), good, (0.0, 0.09));
    // Every word read so far lit in gold, two a second.
    design.effect(
        &good,
        "concat.word-highlight",
        &[("mode", 1.0), ("pace", 2.0), ("color", packed(GOLD))],
    );
    design.enter(&good, "rise", 0.35);
    let link = on_plate(
        words("LINK Ở GIỎ HÀNG", VIETNAM, 900, 0.026, WHITE),
        PINK,
        0.05,
        (0.03, 0.013),
    );
    let link = design.title(LINK, (13.0, 2.0), link, (0.0, 0.215));
    design.enter(&link, "pop", 0.35);
    design.cycle(&link, "heartbeat", 1.0, 0.8);

    design
}

/// "Đập hộp": six quick shots from the parcel to the verdict, a cardboard
/// box of a title to open on, each step on a numbered tag, and QUÁ ƯNG!
/// over the last shot to close. Sixteen seconds, in kraft, cream and
/// orange.
fn unboxing() -> Design {
    const KRAFT: &str = "#c8894f";
    const TAPE: &str = "#ecd3a8";
    const CREAM: &str = "#fff4e0";
    const BROWN: &str = "#3b2412";
    const ORANGE: &str = "#ff7a1a";
    const YELLOW: &str = "#ffd23f";
    const PINK: &str = "#ff5c8a";
    const WHITE: &str = "#ffffff";
    const SHOTS: usize = 0;
    const CUTS: usize = 1;
    const BOX: usize = 2;
    const BOX_TAPE: usize = 3;
    const BOX_TITLE: usize = 4;
    const BOX_LINE: usize = 5;
    const STEP_DOT: usize = 6;
    const STEP_NUMBER: usize = 7;
    const STEP_WORDS: usize = 8;
    const VERDICT: usize = 9;
    const HEART: usize = 10;
    const MORE_HEART: usize = 11;
    const LINK: usize = 12;
    const ARROW: usize = 13;

    let mut design = Design::new("pao.template-unboxing", "Đập hộp", 1.7);
    design.blur_behind();

    let steps = [
        ("Hộp hàng vừa nhận", "Nhận hàng", (0.0, 2.8)),
        ("Mở hộp", "Mở hộp", (2.8, 2.6)),
        ("Bên trong hộp", "Bên trong có gì?", (5.4, 2.6)),
        ("Cận cảnh sản phẩm", "Cận cảnh", (8.0, 2.6)),
        ("Dùng thử", "Dùng thử", (10.6, 2.6)),
        ("Cảm nhận", "Cảm nhận", (13.2, 2.8)),
    ];
    let last = steps.len() - 1;
    for (index, (name, step, (start, seconds))) in steps.into_iter().enumerate() {
        let clip = design.slot(SHOTS, name, (start, seconds), StandIn::Product);
        let (from, to) = if index % 2 == 0 {
            (1.0, 1.1)
        } else {
            (1.1, 1.0)
        };
        design.zoom(&clip, from, to);
        design.soften(&clip, 0.08);

        // The step's tag, low on the left: a numbered dot and its words,
        // sliding on together after the cut and fading before the next.
        // The last shot's words are the verdict, below.
        if index == last {
            continue;
        }
        let span = (start + 0.3, seconds - 0.45);
        let dot = ShapeStyle {
            kind: ShapeKind::Circle,
            width: 0.06,
            fill: ORANGE.to_owned(),
            stroke: WHITE.to_owned(),
            stroke_width: 0.004,
            shadow: shadow(),
            ..ShapeStyle::default()
        };
        let dot = design.shape(STEP_DOT, span, "Số bước", dot, (-0.34, 0.2));
        let number = (index + 1).to_string();
        let number = design.title(
            STEP_NUMBER,
            span,
            words(&number, ANTON, 400, 0.032, WHITE),
            (-0.34, 0.2),
        );
        let label = format!("BƯỚC {}\n{step}", index + 1);
        let kicker = format!("BƯỚC {}", index + 1);
        let label = TextStyle {
            align: TextAlign::Left,
            line_height: 1.1,
            runs: vec![run(&label, &kicker, tinted(ORANGE, Some(0.62)))],
            ..on_plate(
                words(&label, VIETNAM, 900, 0.028, BROWN),
                CREAM,
                0.014,
                (0.02, 0.012),
            )
        };
        let label = design.title(STEP_WORDS, span, label, (-0.28, 0.2));
        for clip in [&dot, &number, &label] {
            design.enter(clip, "slide-right", 0.35);
            design.exit(clip, "fade", 0.2);
        }
    }
    design.transition(CUTS, 2.8, 0.4, "concat.slide", "Trượt");
    design.transition(CUTS, 5.4, 0.4, "concat.zoom-transition", "Thu phóng");
    design.transition(CUTS, 8.0, 0.4, "concat.push", "Đẩy");
    design.transition(CUTS, 10.6, 0.4, "concat.whip-pan", "Lia nhanh");
    design.transition(CUTS, 13.2, 0.4, "concat.zoom-blur-transition", "Mờ phóng");

    // The opening: a cardboard box taped across, ĐẬP HỘP on it, and an
    // invitation under it in a hand.
    let at = (0.0, -0.2);
    let cardboard = ShapeStyle {
        kind: ShapeKind::Square,
        width: 0.5,
        height: 0.16,
        corner_radius: 0.12,
        fill: KRAFT.to_owned(),
        gradient: Some(ShapeGradient {
            radial: false,
            color: "#a96d37".to_owned(),
            angle: 90.0,
        }),
        shadow: shadow(),
        ..ShapeStyle::default()
    };
    let cardboard = design.shape(BOX, (0.2, 2.45), "Hộp các-tông", cardboard, at);
    let tape = ShapeStyle {
        kind: ShapeKind::Square,
        width: 0.085,
        height: 0.19,
        fill: TAPE.to_owned() + "e6",
        ..ShapeStyle::default()
    };
    let tape = design.shape(BOX_TAPE, (0.2, 2.45), "Băng keo", tape, (-0.13, -0.2));
    let title = TextStyle {
        shadow: true,
        ..outlined(words("ĐẬP HỘP", PAYTONE, 400, 0.056, WHITE), BROWN, 0.006)
    };
    let title = design.title(BOX_TITLE, (0.2, 2.45), title, (0.0, -0.205));
    for clip in [&cardboard, &tape, &title] {
        design.turn(clip, -3.0);
        design.enter(clip, "drop", 0.5);
        design.exit(clip, "zoom-in", 0.3);
    }
    let invite = on_plate(
        words("cùng mình nha!", SCRIPT, 400, 0.04, BROWN),
        CREAM,
        0.03,
        (0.026, 0.008),
    );
    let invite = design.title(BOX_LINE, (0.65, 2.0), invite, (0.06, -0.1));
    design.turn(&invite, -3.0);
    design.enter(&invite, "rise", 0.4);
    design.exit(&invite, "fade", 0.3);

    // The close: the verdict between two hearts, and where to buy.
    let verdict = TextStyle {
        shadow: true,
        tracking: 0.003,
        ..outlined(words("QUÁ ƯNG!", BANGERS, 400, 0.07, YELLOW), BROWN, 0.007)
    };
    let verdict = design.title(VERDICT, (13.5, 2.5), verdict, (0.0, -0.2));
    design.turn(&verdict, -6.0);
    design.enter(&verdict, "pop", 0.45);
    design.cycle(&verdict, "wiggle", 1.4, 0.5);
    let heart = |width: f64| ShapeStyle {
        kind: ShapeKind::Heart,
        width,
        fill: PINK.to_owned(),
        shadow: shadow(),
        ..ShapeStyle::default()
    };
    let left = design.shape(HEART, (13.7, 2.3), "Trái tim", heart(0.06), (-0.37, -0.27));
    let right = design.shape(
        MORE_HEART,
        (13.85, 2.15),
        "Trái tim",
        heart(0.045),
        (0.36, -0.14),
    );
    for clip in [&left, &right] {
        design.enter(clip, "pop", 0.35);
        design.cycle(clip, "heartbeat", 1.0, 1.0);
    }
    let link = on_plate(
        words("Link ở giỏ hàng", VIETNAM, 700, 0.026, WHITE),
        ORANGE,
        0.05,
        (0.03, 0.013),
    );
    let link = design.title(LINK, (13.9, 2.1), link, (0.0, 0.215));
    design.enter(&link, "pop", 0.35);
    design.cycle(&link, "pulse", 1.0, 0.8);
    let arrow = design.shape(
        ARROW,
        (14.1, 1.9),
        "Mũi tên",
        arrow_down(WHITE, 0.065),
        (0.0, 0.31),
    );
    design.turn(&arrow, 90.0);
    design.enter(&arrow, "fade", 0.25);
    design.cycle(&arrow, "float", 0.8, 0.6);

    design
}

/// Every template the app ships, in the order they were made.
fn designs() -> Vec<Design> {
    vec![product_intro(), flash_sale(), quick_review(), unboxing()]
}

/// Writes `design` into `out/<id>/`: its document, packed by
/// [`super::save`], and its poster. With `frames`, a sheet of its frames
/// lands there as `<id>.png`.
fn write(design: &Design, out: &Path, frames: Option<&Path>) {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let config = scratch.path().join("config");
    let settings = DocumentSettings {
        name: design.name.to_owned(),
        width: WIDTH,
        height: HEIGHT,
        rate_num: 30,
        rate_den: 1,
        canvas: concat_project::model::OPAQUE_BLACK,
    };
    let document = design.editor.to_document(&settings);
    // No folder behind it: a template's poster is drawn below, not grabbed
    // from footage it does not have.
    let unsaved = scratch.path().join("unsaved");
    let info = super::save(
        &config,
        &document,
        &settings,
        &unsaved.to_string_lossy(),
        design.name,
    )
    .unwrap_or_else(|error| panic!("{}: {error}", design.id));

    let folder = out.join(design.id);
    std::fs::create_dir_all(&folder).expect("the template's folder");
    std::fs::copy(
        Path::new(&info.path).join(super::MANIFEST),
        folder.join(super::MANIFEST),
    )
    .expect("the document is written");

    // The poster: the template made into a project with the stand-ins in
    // its slots, and drawn by the compositor as the monitor would draw it.
    let mut fills = Vec::new();
    for (media_id, stand_in) in &design.stand_ins {
        let path = scratch.path().join(match stand_in {
            StandIn::Product => "product.png",
            StandIn::Person => "person.png",
        });
        if !path.exists() {
            draw_stand_in(&path, *stand_in);
        }
        let item = media::probe(&path.to_string_lossy())
            .expect("the stand-in probes")
            .to_new_media();
        fills.push(SlotFill {
            media_id: media_id.clone(),
            item,
        });
    }
    let location = scratch.path().join("projects");
    std::fs::create_dir_all(&location).expect("a projects folder");
    let made = super::instantiate(&info.path, &location.to_string_lossy(), design.name, fills)
        .unwrap_or_else(|error| panic!("{}: {error}", design.id));
    let session = Session::open_info(&made).expect("the project opens");
    let painter = Painter::new(&scratch.path().join("data"));
    let pixels = painter.frame(&session, design.poster_at, POSTER_WIDTH, POSTER_HEIGHT);
    let poster = concat_core::frame::Frame::from_rgba(POSTER_WIDTH, POSTER_HEIGHT, pixels)
        .expect("a whole frame");
    let jpeg = concat_media::jpeg(&poster, POSTER_QUALITY).expect("the poster encodes");
    std::fs::write(folder.join(super::POSTER), jpeg).expect("the poster is written");

    if let Some(frames) = frames {
        let length = session.project().active().duration();
        let count = (length / 0.5).floor() as u32;
        let rows = count.div_ceil(SHEET_COLUMNS);
        let (sheet_width, sheet_height) = (SHEET_WIDTH * SHEET_COLUMNS, SHEET_HEIGHT * rows);
        let mut sheet = vec![0u8; (sheet_width * sheet_height * 4) as usize];
        for index in 0..count {
            let time = 0.25 + 0.5 * f64::from(index);
            let pixels = painter.frame(&session, time, SHEET_WIDTH, SHEET_HEIGHT);
            let (column, row) = (index % SHEET_COLUMNS, index / SHEET_COLUMNS);
            for line in 0..SHEET_HEIGHT {
                let from = (line * SHEET_WIDTH * 4) as usize;
                let to = (((row * SHEET_HEIGHT + line) * sheet_width + column * SHEET_WIDTH) * 4)
                    as usize;
                let width = (SHEET_WIDTH * 4) as usize;
                sheet[to..to + width].copy_from_slice(&pixels[from..from + width]);
            }
        }
        std::fs::create_dir_all(frames).expect("the frames folder");
        write_png(
            &frames.join(format!("{}.png", design.id)),
            sheet_width,
            sheet_height,
            &sheet,
        );
    }
}

/// The monitor's frames, titles and all, drawn without a window.
struct Painter {
    titles: Titles,
    monitor: Monitor,
}

impl Painter {
    fn new(data: &Path) -> Painter {
        Painter {
            titles: Titles::new(&AppDirs::under(data)),
            monitor: Monitor::new(),
        }
    }

    /// The frame at `time`, `width` by `height`, as RGBA: what the API's
    /// `preview.frame` draws.
    fn frame(&self, session: &Session, time: f64, width: u32, height: u32) -> Vec<u8> {
        let settings = session.settings();
        let mut clips = session.flattened_clips();
        for title in self
            .titles
            .clips_live(session.project(), settings.width, settings.height)
        {
            if let Some(held) = title.held {
                self.monitor.hold_sparse(Path::new(&title.clip.path), held);
            }
            clips.push(title.clip);
        }
        let video = session.video();
        self.monitor
            .frame(
                Arc::new(clips),
                &settings,
                FrameSpec {
                    time,
                    width,
                    height,
                    moving: false,
                    proxy: false,
                    color_space: video.color_space,
                    canvas: video.canvas,
                    nearest: false,
                },
            )
            .expect("the frame draws, effects and all")
    }
}

/// Draws a neutral frame for a slot into a PNG at `path`.
fn draw_stand_in(path: &Path, stand_in: StandIn) {
    let (width, height) = (WIDTH as usize, HEIGHT as usize);
    let mix = |a: [f64; 3], b: [f64; 3], t: f64| -> [f64; 3] {
        let t = t.clamp(0.0, 1.0);
        [
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
        ]
    };
    // Smooth edges a pixel or two wide, for the shapes drawn in.
    let inside = |distance: f64| (0.5 - distance / 2.5).clamp(0.0, 1.0);
    // How far a point is outside a box centred on `(cx, cy)`, `half` its
    // half-size, its corners rounded by `round`: negative inside.
    let boxed = |(x, y): (f64, f64), (cx, cy): (f64, f64), (hw, hh): (f64, f64), round: f64| {
        let (qx, qy) = ((x - cx).abs() - (hw - round), (y - cy).abs() - (hh - round));
        (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - round
    };
    let mut pixels = Vec::with_capacity(width * height * 4);
    for row in 0..height {
        for column in 0..width {
            let (x, y) = (column as f64, row as f64);
            let (u, v) = (x / width as f64, y / height as f64);
            let colour = match stand_in {
                StandIn::Product => {
                    let sweep = mix([243.0, 238.0, 231.0], [214.0, 203.0, 189.0], v);
                    let (dx, dy) = ((u - 0.5) / 0.6, (v - 0.45) / 0.32);
                    let light = (-(dx * dx + dy * dy)).exp() * 0.55;
                    let lit = mix(sweep, [255.0, 253.0, 249.0], light);
                    // The shadow the product stands in.
                    let (sx, sy) = ((x - 540.0) / 300.0, (y - 1240.0) / 46.0);
                    let pool = (-(sx * sx + sy * sy) * 1.6).exp() * 0.22;
                    let floor = mix(lit, [150.0, 136.0, 120.0], pool);
                    // A plain package standing on it, lit from the left,
                    // with a band where a label would go: any product.
                    let package = mix(
                        [224.0, 212.0, 196.0],
                        [192.0, 177.0, 158.0],
                        (y - 765.0) / 470.0,
                    );
                    let package = mix(package, [178.0, 163.0, 144.0], (x - 330.0) / 420.0 * 0.5);
                    let band = inside(boxed((x, y), (540.0, 950.0), (210.0, 55.0), 0.0));
                    let package = mix(package, [241.0, 234.0, 223.0], band * 0.85);
                    let outline = boxed((x, y), (540.0, 1000.0), (210.0, 235.0), 28.0);
                    mix(floor, package, inside(outline))
                }
                StandIn::Person => {
                    let room = mix([92.0, 106.0, 122.0], [44.0, 54.0, 66.0], v);
                    let (dx, dy) = ((u - 0.5) / 0.7, (v - 0.38) / 0.4);
                    let light = (-(dx * dx + dy * dy)).exp() * 0.35;
                    let lit = mix(room, [170.0, 186.0, 201.0], light);
                    // A head, its neck and the shoulders under it, as a
                    // figure in the room's own blue.
                    let head = ((x - 540.0).powi(2) + (y - 790.0).powi(2)).sqrt() - 165.0;
                    let neck = boxed((x, y), (540.0, 1000.0), (78.0, 110.0), 30.0);
                    let (bx, by) = ((x - 540.0) / 440.0, (y - 1640.0) / 560.0);
                    let body = ((bx * bx + by * by).sqrt() - 1.0) * 440.0;
                    let figure = inside(head).max(inside(neck)).max(inside(body));
                    mix(lit, [36.0, 45.0, 57.0], figure * 0.7)
                }
            };
            pixels.extend(colour.map(|channel| channel.round().clamp(0.0, 255.0) as u8));
            pixels.push(255);
        }
    }
    write_png(path, WIDTH, HEIGHT, &pixels);
}

fn write_png(path: &Path, width: u32, height: u32, pixels: &[u8]) {
    let file = std::fs::File::create(path).expect("a file to write");
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("a PNG header");
    writer.write_image_data(pixels).expect("the PNG's pixels");
}

/// Every design builds through the engine and holds to its rules: what
/// stops a design change that the engine refuses, or that piles two clips
/// on one lane, before anyone draws it.
#[test]
fn every_design_builds() {
    for design in designs() {
        design.check();
    }
}

/// Writes every built-in template into this crate's `templates/`, drawn
/// on this machine's GPU; see the module's note.
#[test]
#[ignore = "needs a GPU, and writes the built-in templates into this crate's templates/"]
fn draw_the_built_in_templates() {
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("templates");
    let frames = std::env::var_os("CONCAT_TEMPLATE_FRAMES").map(PathBuf::from);
    for design in designs() {
        design.check();
        write(&design, &out, frames.as_deref());
    }
}
