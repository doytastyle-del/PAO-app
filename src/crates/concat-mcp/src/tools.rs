// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! The tools: which API method or edit command each one is, and what an
//! agent is told about it.
//!
//! Every tool is a [`concat_api::Request`] in the end. Most are one method
//! or one edit command as it is, their arguments that request's fields and
//! their schema cut from the API's ([`crate::schema`]); a handful compose,
//! as captions are a batch of titles and waiting on an export is asking its
//! status until it ends, and say so. None decides what an edit means.
//!
//! Names are stable: an agent's instructions and a user's allow-list name
//! them. A tool is added, never renamed; a removed one would be a version
//! bump of this server.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use concat_api::{ApiError, ErrorCode, Request};
use serde_json::{Map, Value, json};

use crate::backend::Backend;
use crate::schema::Schemas;
use crate::summary;

/// The longest preview side handed back when the agent names no size: a
/// frame an agent can look at without a 4K PNG in its context.
const PREVIEW_SIDE: f64 = 1280.0;
/// How often a wait asks how an export stands.
const POLL: Duration = Duration::from_millis(250);
/// How long `export_wait` waits when told nothing, and at most.
const WAIT_DEFAULT: f64 = 60.0;
const WAIT_LONGEST: f64 = 600.0;
/// How much of a transcript one answer holds, in characters of its JSON:
/// some ten thousand tokens, well inside what an agent's client takes from
/// one call, so a long clip's words come in pages rather than not at all.
const TRANSCRIPT_PAGE: usize = 24_000;
/// How much of a lane's clips one answer of `timeline_read` holds, on the
/// same terms: a caption lane of hundreds comes in pages.
const LANE_PAGE: usize = TRANSCRIPT_PAGE;
/// How many stages an export has, for one progress figure across them.
const STAGES: usize = 5;

/// Where a stage comes in an export, from 0. A job's status names the
/// stage the exporter reports - "rendering" (or "rendering in software",
/// going again after the hardware encoder stopped), "mixing audio",
/// "muxing" - and the API's documentation names them "video", "audio" and "mux"; both
/// are known here, and one this does not know counts as the first.
fn stage_place(stage: &str) -> usize {
    match stage {
        "cutout" => 0,
        "stabilize" => 1,
        "video" | "rendering" | "rendering in software" => 2,
        "audio" | "mixing audio" => 3,
        "mux" | "muxing" => 4,
        _ => 0,
    }
}

/// What a tool does with its arguments.
#[derive(Clone, Copy, Debug)]
pub enum Action {
    /// An API method, its arguments the method's params.
    Method {
        /// The method's name, `area.verb`.
        method: &'static str,
        /// What the reply is shown as.
        reply: Reply,
    },
    /// One edit command on a project: `edit.apply` with the command's
    /// fields as arguments, beside the project's `path`.
    Command {
        /// The command's `op`.
        op: &'static str,
    },
    /// `version`, with the app's name and how this server reaches it added.
    Version,
    /// `project.get`, summarised; or one lane's clips, a page at a time.
    TimelineRead,
    /// `captions.transcribe`, then its job's status until it ends or the
    /// time is up: what was heard.
    Transcribe,
    /// `captions.place` of what a hearing's job kept, corrected, or of the
    /// segments given: what was placed, in short.
    Place,
    /// A reading aloud, the API method `method`: started, waited on until
    /// it has placed its voices, and the project as it then stands.
    Voice {
        /// The method's name, `speech.verb`.
        method: &'static str,
    },
    /// `export.status` until the job ends or the time is up.
    ExportWait,
    /// `updateClip` with only a mask.
    Mask,
    /// `preview.frame`, as an image.
    PreviewFrame,
}

/// How a reply is shown to the agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    /// As the API sent it.
    Raw,
    /// An editor view, as [`summary::view`].
    Summary,
}

/// One tool.
#[derive(Clone, Debug)]
pub struct Tool {
    /// The name an agent calls it by.
    pub name: &'static str,
    /// The name a person is shown.
    pub title: &'static str,
    /// What the agent is told: what it does, its units, its ranges.
    pub description: &'static str,
    /// Changes nothing.
    pub read_only: bool,
    /// May remove or overwrite something.
    pub destructive: bool,
    /// Calling it twice is calling it once.
    pub idempotent: bool,
    /// What it does.
    pub action: Action,
}

const fn method(
    name: &'static str,
    title: &'static str,
    description: &'static str,
    method: &'static str,
    reply: Reply,
) -> Tool {
    Tool {
        name,
        title,
        description,
        read_only: false,
        destructive: false,
        idempotent: false,
        action: Action::Method { method, reply },
    }
}

const fn command(
    name: &'static str,
    title: &'static str,
    description: &'static str,
    op: &'static str,
) -> Tool {
    Tool {
        name,
        title,
        description,
        read_only: false,
        destructive: false,
        idempotent: false,
        action: Action::Command { op },
    }
}

impl Tool {
    const fn reading(mut self) -> Tool {
        self.read_only = true;
        self.idempotent = true;
        self
    }

    const fn destroying(mut self) -> Tool {
        self.destructive = true;
        self
    }

    const fn idempotent(mut self) -> Tool {
        self.idempotent = true;
        self
    }
}

/// Every tool, in the order `tools/list` gives them.
pub fn catalogue() -> Vec<Tool> {
    use Reply::{Raw, Summary};
    vec![
        Tool {
            name: "concat_version",
            title: "PAO version",
            description: "What this PAO build speaks: the API version, the build, its capabilities, and how this MCP server reaches it (`mcp.mode`: \"window\" when it goes through the open PAO window's server, \"headless\" when it runs the editor engine itself). Call it first if unsure what is available.",
            read_only: true,
            destructive: false,
            idempotent: true,
            action: Action::Version,
        },
        method(
            "project_list",
            "Recent projects",
            "The projects this machine opened most recently, newest first: each one's folder `path`, name, frame size and rate. A project is a folder; every other project tool names it by that `path`.",
            "project.list",
            Raw,
        )
        .reading(),
        method(
            "project_create",
            "Create a project",
            "Creates a project folder named `name` inside the existing directory `location`, and opens it. `video` sets the frame and rate (1920×1080 at 30 fps when absent). Returns the project summary; its folder is `location/name`, which is the `path` later tools take. Refuses a folder that already holds a project.",
            "project.create",
            Summary,
        ),
        method(
            "project_open",
            "Open a project",
            "Opens a project folder so it can be read and edited. Opening one already open returns it as it stands, unsaved edits included. The project open in the PAO window is refused, unless the window lets scripts edit it (Settings > Automation, and `project.live` among `version`'s capabilities): then this returns it as the window has it, unsaved edits included. Opening it is not needed: every call naming it runs in the window, where the person watches each edit land and can undo it. A call that arrives while the person is dragging something waits for the drag to end; one the window cannot get to within seconds is refused as busy, with nothing changed, and is safe to send again. Returns the project summary.",
            "project.open",
            Summary,
        )
        .idempotent(),
        method(
            "project_save",
            "Save a project",
            "Writes an open project's document to its folder; edits are only in memory until this is called. `name` renames the project as it saves. The project open in the window is saved as the window's Save saves it, and returns once it is written; the window also saves it by itself a moment after each edit, and it is renamed there, not here.",
            "project.save",
            Raw,
        )
        .idempotent(),
        method(
            "project_close",
            "Close a project",
            "Closes an open project. With `save: true` it is saved first; otherwise unsaved edits are dropped. The project open in the window, while the window lets scripts edit it, is not closed: with `save: true` it is saved as the window's Save does, and otherwise nothing happens - the window keeps it open with every edit, and later calls naming it still run in the window. Turning the window's switch off is what stops them.",
            "project.close",
            Raw,
        )
        .destroying(),
        Tool {
            name: "timeline_read",
            title: "Read the timeline",
            description: "An open project's active timeline as a compact summary: frame size and fps, the lanes (`tracks`, top to bottom, with their ids), every clip in time order with its id, kind, track, start, duration and end in seconds and whatever is not at its default (speed, volume, opacity, transform, effects, keyframed properties, text), and the media bin with each item's id. A caption lane says how many `captions` it holds; past 30 they are not among the clips but summed up on the lane - their span, the first and last few with their ids - and `lane` lists a lane's clips a page at a time. Read this to learn the ids other tools need.",
            read_only: true,
            destructive: false,
            idempotent: true,
            action: Action::TimelineRead,
        },
        method(
            "project_get",
            "Get the whole project",
            "An open project's full state: every timeline, clip field, media item and setting, as the editor holds it. Large; `timeline_read` is usually enough.",
            "project.get",
            Raw,
        )
        .reading(),
        method(
            "project_set_video",
            "Set frame size and rate",
            "Sets the active timeline's frame (width, height in pixels) and rate (rateNum/rateDen frames a second, e.g. 30000/1001 for 29.97) as one undoable edit.",
            "project.setVideo",
            Summary,
        ),
        method(
            "media_probe",
            "Probe a media file",
            "Reports what is inside a video, audio or image file - duration in seconds, streams, frame size and rate, codecs - without changing any project.",
            "media.probe",
            Raw,
        )
        .reading(),
        method(
            "media_import",
            "Import media",
            "Adds a file (an absolute path) to an open project's media bin, as dropping it on the window does. The new item's id is the summary's `createdId`; place it on the timeline with `clip_add`. Importing a path already in the bin changes nothing.",
            "media.import",
            Summary,
        )
        .idempotent(),
        method(
            "edit_apply",
            "Apply an edit",
            "Applies any one edit command to an open project, as one undoable step. `command` is an object tagged by `op` - every edit the window can make is one, with the same limits and refusals; the typed tools below are the common ones. `{\"op\": \"batch\", \"commands\": [...]}` applies several commands as one atomic, undoable step: all land or none does, and `createdId` is the last id minted inside. A refusal comes back as the sentence the window would show, with nothing changed. Returns the project summary; a command that creates something puts its id in `createdId`.",
            "edit.apply",
            Summary,
        ),
        method(
            "edit_undo",
            "Undo",
            "Steps an open project's history back one edit (a batch is one edit). On the project open in the window, it takes back only the newest edit made through the same PAO server as this call (every caller of that server shares them): once the person, or a caller of another server, has edited since, it is refused, and the person undoes their own steps in the window.",
            "edit.undo",
            Summary,
        ),
        method(
            "edit_redo",
            "Redo",
            "Steps an open project's history forward one edit; on the project open in the window, only an edit made through the same PAO server that was undone through it.",
            "edit.redo",
            Summary,
        ),
        command(
            "clip_add",
            "Place a clip",
            "Places a clip of a media item (`mediaId`, from the bin) on a lane (`trackId`, from `timeline_read`) starting at `start` seconds. Its length is the media's (5 s for a still). `ripple: true` pushes later clips on that lane right instead of overlapping them. The new clip's id is `createdId`.",
            "addClip",
        ),
        command(
            "clips_add_sequence",
            "Place clips end to end",
            "Lays several media items (`mediaIds`, from the bin, in order) end to end starting at `start` seconds, each its media's length (5 s for a still), in one undoable step. With no `trackId` they go on the lowest lane free for the whole run; on a named lane, `ripple: true` makes room as a drop does. `createdId` is the last clip's id; `timeline_read` lists the rest.",
            "addClipsInSequence",
        ),
        command(
            "clip_trim",
            "Trim a clip",
            "Moves one edge of a clip by `delta` seconds of timeline: `edge` \"start\" with a positive delta shortens it from the head (the picture does not slide), \"end\" with a positive delta lengthens it. A clip is never shorter than 1/60 s or longer than its media allows. `ripple: true` closes or opens the gap behind it on that lane, and on the main lane the other lanes follow while the timeline's linkage is on (`timeline_linkage`).",
            "trimClip",
        ),
        command(
            "clips_split",
            "Split clips",
            "Cuts each named clip in two at `time` seconds on the timeline. The first part keeps the id; the second gets a new one. Clips the time does not fall inside are left alone.",
            "splitClips",
        ),
        command(
            "clips_move",
            "Move clips",
            "Moves clips in one undoable step: each to a new `start` (seconds, at least 0) and `trackId`. Unknown ids are skipped.",
            "moveClips",
        ),
        command(
            "clips_move_to_new_lane",
            "Move clips onto a new lane",
            "Moves clips onto a lane made for them, in one undoable step: each to a new `start` (seconds), the lane on top or with `bottom: true` under every other. Its id is `createdId`. A move that lands no clip makes no lane.",
            "moveClipsToNewTrack",
        ),
        command(
            "clips_remove",
            "Delete clips",
            "Deletes clips from the active timeline. `ripple: true` closes the gaps they leave on their lanes, and on the main lane the other lanes follow while the timeline's linkage is on (`timeline_linkage`); false leaves the gaps.",
            "removeClips",
        )
        .destroying(),
        command(
            "clip_update",
            "Change a clip",
            "Changes only the fields given in `patch`: volume (gain, 1 is unchanged, may exceed 1), fadeIn/fadeOut (seconds), opacity (0-1), muted, flipH/flipV, blend, crop (fractions off each edge, null to remove), videoEffects and filters (the whole chain: a list of {id, params}; ids from `effects_list`), transitionIn ({id, duration} on the cut into the clip, null to remove), text (a title's style, null to remove), masks (see `clip_masks`), background (the clip's own background, null to follow the timeline's) and audioStream.",
            "updateClip",
        ),
        Tool {
            name: "clip_masks",
            title: "Mask a clip",
            description: "Sets a clip's masks, top first; an empty list takes them all off. Each is {source: {kind: \"shape\", shape, width, height, roundness}, mode, x, y, rotation, scale, feather, expand, opacity, invert}. `shape` is linear, mirror, circle, rectangle, heart or star; `mode` (add, subtract, intersect, none) is how it joins the masks above it; `x`/`y` move its centre as fractions of the picture's width/height (positive right/down); `width`/`height` and `expand` are fractions of the picture's shorter side; `rotation` in degrees; `feather`, `opacity` and `roundness` 0-1; `invert` keeps the outside. Fields left out take a new circle's. Give an `id` to key it later with `mask_key_set`.",
            read_only: false,
            destructive: false,
            idempotent: true,
            action: Action::Mask,
        },
        command(
            "mask_key_set",
            "Key a mask",
            "Animates one of a clip's masks: puts a key on `number` (x, y, rotation, scale, feather, expand, opacity, width, height, roundness) of the mask `maskId` at `at`, a fraction of the clip's length from 0 to 1, holding `value`. A key already within a hair of `at` is replaced. `ease` as `keyframe_set`'s.",
            "setMaskKey",
        ),
        command(
            "clip_stabilize",
            "Stabilize a clip",
            "Takes the camera's shake out of a video clip, or with `stabilize: null` stops. `smoothness` 0-1 (low keeps pans and removes jitter, high leaves only the slowest moves), `maxZoom` (at least 1) is how far the picture may be enlarged to hide the moving edges, `tripod: true` locks the frame entirely. The shake is measured when the clip is previewed or exported.",
            "setClipStabilize",
        ),
        command(
            "clip_frame",
            "Fit or fill the frame",
            "Sizes a picture to the frame in one step: `framing` \"fit\" shows all of it (bars where the shapes differ), \"fill\" covers the frame and crops the overhang. Where the clip's scale is keyframed, the key goes at `at` (a fraction of the clip, 0-1).",
            "frameClip",
        ),
        command(
            "timeline_background",
            "Set the background",
            "Sets what shows behind pictures that do not cover the frame, on a whole timeline (`timelineId` from `timeline_read`): `{\"kind\": \"none\"}` (black), `{\"kind\": \"blur\", \"amount\": 0-1}` (the clip itself, enlarged and blurred), `{\"kind\": \"color\", \"color\": \"#rrggbb\"}` or `{\"kind\": \"image\", \"mediaId\": ...}`. One clip's own background is `clip_update`'s `background`.",
            "setTimelineBackground",
        ),
        command(
            "timeline_linkage",
            "Link the lanes to the main one",
            "Turns linkage on or off for a timeline (`timelineId` from `timeline_read`, `on`). On - the default - a ripple on the main lane (the lowest one with a picture) moves the other lanes with it: clips after the edit follow, a clip running across it stays, and a title wholly over footage a ripple delete removed goes with it. Off, a ripple moves only its own lane.",
            "setTimelineLinkage",
        ),
        command(
            "clip_transform",
            "Place, scale or rotate a clip",
            "Sets a picture's placement; only the fields given change. scale 0.05-8 (1 fits the frame), offsetX/offsetY as fractions of the frame's width/height from the centre (positive is right/down, within ±3), rotation in degrees, stretchX/stretchY 0.1-10.",
            "setClipTransform",
        ),
        command(
            "clip_speed",
            "Change a clip's speed",
            "Plays a clip faster or slower: `speed` from 0.0625 to 16 (2 is double speed). The same stretch of source is kept, so the clip's length on the timeline changes.",
            "setClipSpeed",
        ),
        command(
            "title_add",
            "Add a title",
            "Places a title (text over the picture) at `start` seconds for `duration` seconds (4 s when absent). `style` sets the words and look - `content`, `fontFamily`, `fontSize` (fraction of frame height, 0.09 by default), `fontWeight` (100-900), `color` (\"#rrggbb\"), `align`, `background`, `strokeWidth`... - and needs only the fields that differ from the default. `offsetY` places it vertically as a fraction of frame height from the centre (positive is down). With no `trackId` and `above: true` it lands on a lane above the picture. The new clip's id is `createdId`. To give some of its words a look of their own afterwards, use `title_style_words`.",
            "addTextClip",
        ),
        command(
            "title_style_words",
            "Style some of a title's words",
            "Gives some of a title's words a look of their own, as dragging over them in the window's Text tab does: the characters `start` to `end` (counted in characters of the title's text, not bytes; `end` is one past the last) wear each field of `patch` - `color` (\"#rrggbb\"), `fontWeight` (100-900), `italic`, `underline`, `strikethrough`, `fontScale` (a multiple of the title's size, 0.1-10) and `strokeColor` - over the title's own look. Fields left out stay as they were on those characters; the rest of the title is untouched and keeps following its style. Typed words carry these looks along. `timeline_read` lists them as the clip's `textRuns`.",
            "styleTextRange",
        ),
        command(
            "title_clear_word_styles",
            "Clear words' own looks",
            "Gives a title's words back to its own look: every look of their own between the characters `start` and `end`, or on all of its words when they are left out.",
            "clearTextStyles",
        ),
        method(
            "captions_add",
            "Add captions",
            "Places captions written out whole in one undoable step: one title per entry, from `start` to `end` seconds, on a caption lane of their own above the picture (its id is `createdId`; restyle them all at once with `edit_apply` and a `setCaptionLook` command). What is left out follows the window's Captions sheet: the look, size and place it has chosen, its word effect and its switch for sales words. `style` is a look of your own for all of them, at its own size (its `content` is ignored); `offsetY` is where they sit, as a fraction of frame height from the centre: 0.35 near the bottom, 0 the middle, -0.35 the top.",
            "captions.add",
            Summary,
        ),
        // Hearing and placing are two tools, as they are two methods of the
        // API, rather than one with a flag to place: whisper mishears the
        // words a seller most needs right - a brand, a price, a phone
        // number - so an assistant reads what was heard and corrects it
        // before anything lands, and the captions then arrive as one undo
        // step, in the length and word effect asked for. Placing takes the
        // hearing's job and the corrected stretches alone, so the words'
        // times never pass through the agent: a minute of speech is some
        // three hundred of them, which it would read and have to write
        // back exactly. A wait that runs out is taken up again by its job,
        // never heard twice, and a hearing no longer wanted is stopped by
        // it.
        Tool {
            name: "captions_transcribe",
            title: "Hear a clip's speech",
            description: "Hears what is said in a video or sound clip (`clipId`) and returns its `job` and `segments`: each stretch of speech numbered (`index`) and timed in seconds into the clip's sound, with its `text` and its `words`, each timed too. Nothing is placed: `captions_place` takes the `job`, with what was misheard corrected - a brand, a price or a phone number above all. Waits up to `timeoutSeconds`, reporting progress; still hearing then, call it again with the `job` it gave. A long transcript comes in pages.",
            read_only: true,
            destructive: false,
            idempotent: true,
            action: Action::Transcribe,
        },
        method(
            "captions_cancel",
            "Stop hearing a clip",
            "Stops a hearing `captions_transcribe` began, by its `job`; it ends as \"cancelled\" and keeps nothing it heard.",
            "captions.cancel",
            Raw,
        )
        .destroying(),
        Tool {
            name: "captions_place",
            title: "Place heard words as captions",
            description: "Puts heard words on the timeline as captions over the clip they were heard in (`clipId`), each where it was said, on a caption lane of their own, in one undoable step. Pass the hearing's `job` from `captions_transcribe`, with only the stretches it misheard as `corrections` (each its `index` and the right `text`; an empty text leaves the stretch out): each word keeps its time while a stretch's word count stays the same. Or pass `segments` of your own. Returns the caption lane's id (`createdId`, which `setCaptionLook` restyles), how many captions it holds, and its first and last.",
            read_only: false,
            destructive: false,
            idempotent: false,
            action: Action::Place,
        },
        Tool {
            name: "titles_read_aloud",
            title: "Read titles aloud",
            description: "Voices titles where they stand: each title in `clipIds`, and every title on the lane `trackId` (a caption lane, say), is read aloud and placed as a sound clip where it starts, all in one undoable step. A read longer than its title is read again faster, up to 1.3 times the pace; each of `reads` says its `rate` and the seconds it still runs past its title (`overflow`). Without `model` it reads only in a Vietnamese voice (Piper, else Mimic 3), saying prices, percentages and phone numbers as people do, and is refused, saying what to download, when none is installed; for Mongolian, name `model` `orpheus-mn-q8` and `voice` 3400 (Bataa, a man), read at its own pace, or `elevenlabs-mn` and `voice` 3500 (a woman) or 3501 (a man), read online with an ElevenLabs API key set in Settings. `speed` is the pace, 1 by default. Waits for the reading, reporting progress, and returns the project summary with `reads`, each naming the `model` that read it.",
            read_only: false,
            destructive: false,
            idempotent: false,
            action: Action::Voice {
                method: "speech.readTitles",
            },
        },
        Tool {
            name: "voiceover_add",
            title: "Add a voice-over",
            description: "Reads a script (`text`) aloud and places it as a sound clip starting at `start` seconds, in one undoable step: a voice-over. It is read once at the pace asked for (`speed`, 1 by default), however long that takes; the read in `reads` says its `duration` in seconds. Without `model` it reads only in a Vietnamese voice (Piper, else Mimic 3), saying prices, percentages and phone numbers as people do, and is refused, saying what to download, when none is installed; for Mongolian, name `model` `orpheus-mn-q8` and `voice` 3400 (Bataa, a man), read at its own pace, or `elevenlabs-mn` and `voice` 3500 (a woman) or 3501 (a man), read online with an ElevenLabs API key set in Settings. Waits for the reading, reporting progress, and returns the project summary with `reads`, each naming the `model` that read it.",
            read_only: false,
            destructive: false,
            idempotent: false,
            action: Action::Voice {
                method: "speech.narrate",
            },
        },
        command(
            "keyframe_set",
            "Set a keyframe",
            "Animates a clip: puts a key on `property` (scale, offsetX, offsetY, rotation, stretchX, stretchY, opacity, volume; a mask's numbers are `mask_key_set`'s) at `at`, a fraction of the clip's length from 0 (its start) to 1 (its end), holding `value` in the property's own units - the number the inspector shows. A key already within a hair of `at` is replaced. `ease` is how the value is approached: [x1, y1, x2, y2] like a CSS cubic-bezier, linear when absent.",
            "setClipKey",
        ),
        command(
            "keyframe_clear",
            "Remove a keyframe",
            "Removes the key on `property` at `at` (a fraction of the clip's length), if there is one.",
            "clearClipKey",
        )
        .destroying(),
        command(
            "clip_animate",
            "Animate a clip",
            "Gives a video, picture, title or shape a ready-made move, as the window's Animate tab does: `slot` \"in\" is how it comes on, \"out\" how it goes off, \"loop\" what it does all along, under both. Moves are named for the way they go: slide-left comes on from the right and goes off to the left; zoom-in grows, zoom-out shrinks. A move replaces the one on its slot; an in and an out longer than the clip share it. Other moves and keyframes stay; `timeline_read` lists each clip's `motion`.",
            "setClipMotion",
        )
        .idempotent(),
        command(
            "effect_layer_add",
            "Add an effect layer",
            "Places an effect or look as a layer over the timeline: from `start` for `duration` seconds (5 s when absent), it treats everything beneath it. `effectId` is a package id from `effects_list`; the layer's opacity (via `clip_update`) is how strongly it applies. To put an effect on one clip instead, set that clip's `videoEffects` with `clip_update`. With `sound: true` and an \"audio\" package it is a sound layer (kind \"soundLayer\"): its chain, in the clip's `filters`, treats the mix of everything audible for its span, its opacity the wet/dry and its fades the ramps.",
            "addLayerClip",
        ),
        command(
            "effect_key_set",
            "Animate an effect parameter",
            "Puts a key on one parameter (`key`, from `effects_list`) of one effect in a clip's chain (`entry`, its index in the clip's videoEffects, from 0) at `at` (a fraction of the clip's length, 0-1), holding `value` in the parameter's own units. Keep the value within the range `effects_list` gives.",
            "setEffectKey",
        ),
        command(
            "track_add",
            "Add a lane",
            "Adds a lane to the active timeline: on top, or with `bottom: true` under every other. Its id is `createdId`.",
            "addTrack",
        ),
        method(
            "effects_list",
            "List effects",
            "Every effect package this build has - id, name, kind (\"effect\", \"filter\", \"audio\", \"transition\" or \"generator\"), category and each parameter's key, range, default and unit - so an effect chain, a layer or a transition can be built correctly. `kind` narrows the list.",
            "catalogue.list",
            Raw,
        )
        .reading(),
        method(
            "project_cover",
            "Write the project's cover",
            "Writes the project's cover to `output` as a PNG: the picture or frame set with `edit_apply` and a `setCover` command ({\"kind\":\"frame\",\"time\":s} or {\"kind\":\"picture\",\"path\":file}), or with none a frame early in the edit. `width` and `height` default to the timeline's.",
            "project.cover",
            Raw,
        ),
        method(
            "clip_cut_silences",
            "Cut the silences out of a clip",
            "Cuts the pauses out of a video or sound clip of someone speaking - a take spoken to camera - as one undo step: a voice detector finds the speech, each stretch is kept with `pad` seconds of air either side (0.1 by default), pauses shorter than `minSilence` seconds stay in (0.4 by default), and the lane closes up behind each cut unless `ripple` is false. A clip with no speech is left whole. Refused for a clip with no sound, one whose sound is detached, or one whose speed is a curve. Read the timeline again afterwards: the clip is now several.",
            "clips.cutSilences",
            Summary,
        )
        .destroying(),
        method(
            "clip_auto_duck",
            "Duck music under speech",
            "Lowers a music or other sound clip wherever someone speaks over it - voice-overs, videos with their sound - as one undo step: a voice detector finds the speech, and the clip's volume keyframes dip to `level` under it and come back up between. Where the clip's volume already has keyframes (a fade, a ride), the dips are laid over them, the lower of the two at every moment, and the result replaces them; with no speech heard nothing changes. To take every volume keyframe off, `edit_apply` with `{\"op\":\"clearClipKeys\",\"clipId\":...,\"property\":\"volume\"}`. Refused for a clip that is not a sound clip, one no louder than `level` even at its loudest, or one nothing with sound plays with.",
            "clips.autoDuck",
            Summary,
        )
        .destroying(),
        method(
            "clip_reframe",
            "Reframe a clip to follow the person",
            "Makes footage filmed wider than the frame - a 16:9 take on a 9:16 timeline - fill the frame and follow the person in it, as one undo step: the built-in person model finds them five times a second, the clip is enlarged to fill the frame's height when it does not already, and offsetX keyframes keep them in the middle as far as the clip reaches without its edges showing, gliding rather than jumping and holding still while no one is in view. They replace the clip's offsetX keyframes. To take them off, `edit_apply` with `{\"op\":\"clearClipKeys\",\"clipId\":...,\"property\":\"offsetX\"}`. Refused for a clip that is not a video, one no wider than the frame, one rotated or with keyframes on its scale, offsetY, rotation or stretch, and one with no person found in it.",
            "clips.reframe",
            Summary,
        )
        .idempotent()
        .destroying(),
        method(
            "clips_bounds",
            "Where titles and shapes are drawn",
            "Each title's and shape's painted block in the active timeline, as the renderer measured it: `width` and `height` as fractions of the frame, and `offsetX`/`offsetY`, where the block's centre sits from the clip's position. Sizes are before the clip's scale.",
            "clips.bounds",
            Raw,
        )
        .reading(),
        method(
            "sounds_list",
            "List the built-in sounds",
            "The sound effects and music PAO carries, then its Music library's tracks, all free to use (CC0): each one's `id`, `name`, `category` and length in seconds. A built-in sound's name is Vietnamese and its category one of Whoosh, Impact, Riser, Pop, Ding, Fun, Ambience, Music; a track's name is its title and its category its mood - Upbeat, Playful, Electronic or Groove - instrumental, without words, for background music under a sales video. Lay one with `sound_add`.",
            "sounds.list",
            Raw,
        )
        .reading(),
        method(
            "sound_add",
            "Add a sound effect or music",
            "Puts one of the built-in sounds or Music library tracks (`soundId`, an `id` from `sounds_list`) on the timeline at `start` seconds, on the first lane with room, in one undoable step: its file is copied into the project and brought into the bin; a track is downloaded first, the first time, which can take some seconds. A whoosh for a cut starts a little before it; music for the whole video starts at 0.",
            "sounds.place",
            Summary,
        ),
        method(
            "shapes_list",
            "List stickers",
            "Every card on the Stickers page, in order: its `id` and the `style` it places. Lay one with `edit_apply` and an `addShapeClip` command carrying the card's style, so it lands as the editor's own card would.",
            "shapes.list",
            Raw,
        )
        .reading(),
        method(
            "template_list",
            "List templates",
            "The template library: the ready-made templates that ship with the app (`builtIn`, 9:16 sales videos in Vietnamese), then the user's own. Each has its `path` - a folder, or a built-in's id - its name, its length, and the slots (placeholder media ids, in the order they play, each named for the shot it wants) a project made from it must fill.",
            "template.list",
            Raw,
        )
        .reading(),
        method(
            "template_instantiate",
            "Make a project from a template",
            "Makes a project from a template - `template` (its `path` from template_list), `location` and `name` as for `project_create` - with every slot filled by a file (`fills`: [{mediaId, file}]). Opens it and returns its summary.",
            "template.instantiate",
            Summary,
        ),
        method(
            "export_start",
            "Start an export",
            "Starts rendering an open project's active timeline to `output` (an .mp4 path), as the window's Export does. Returns at once with a `job` id; follow it with `export_wait` or `export_status`. Optional: crf (quality, lower is better, 20 by default), preset (x264 speed, \"medium\"), width/height, rateNum/rateDen, codec (\"h264\", \"hevc\" or \"av1\"), tenBit, colorRange, hdr. One export runs at a time; another is refused as busy.",
            "export.run",
            Raw,
        ),
        method(
            "export_status",
            "Export status",
            "How an export job stands, at once: `state` (\"running\", \"done\", \"cancelled\" or \"failed\"), `stage` (\"cutout\", \"stabilize\", \"rendering\", \"mixing audio\" or \"muxing\"), frames done of total, `fraction` of the stage (0-1), and once done the file and its size, or the error.",
            "export.status",
            Raw,
        )
        .reading(),
        Tool {
            name: "export_wait",
            title: "Wait for an export",
            description: "Waits for an export job to end, up to `timeoutSeconds` (60 by default, 600 at most), reporting progress as it goes, and returns its status as `export_status` does. If it is still running when the time is up, call it again.",
            read_only: true,
            destructive: false,
            idempotent: true,
            action: Action::ExportWait,
        },
        method(
            "export_cancel",
            "Cancel an export",
            "Stops a running export job at its next frame, or a reading still going after titles_read_aloud or voiceover_add; it then ends as \"cancelled\".",
            "export.cancel",
            Raw,
        )
        .destroying(),
        Tool {
            name: "preview_frame",
            title: "Preview a frame",
            description: "Renders the true composited frame at `time` seconds on an open project's timeline and returns it as an image to look at - titles, effects and transforms included. Without `width` and `height` it fits within 1280 pixels; give both for another size (8192 at most). With `output` (a .png path) it is written there instead, replacing any file already at that path.",
            // Not read-only: with `output` it writes a file, over one that
            // is there. A client that trusts the hint to skip asking would
            // let an agent overwrite anything under home.
            read_only: false,
            destructive: true,
            idempotent: true,
            action: Action::PreviewFrame,
        },
    ]
}

/// What a tool call came to: MCP content, and whether it is an error the
/// agent should read and correct.
pub struct Outcome {
    /// The content blocks.
    pub content: Vec<Value>,
    /// The same result as JSON, for a client that reads it structured.
    pub structured: Option<Value>,
    /// A tool execution error.
    pub is_error: bool,
}

impl Outcome {
    fn json(value: Value) -> Outcome {
        let text = serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string());
        Outcome {
            content: vec![json!({ "type": "text", "text": text })],
            structured: value.is_object().then_some(value),
            is_error: false,
        }
    }

    /// [`Outcome::json`] on one line, for an answer long enough that its
    /// indentation would cost an agent's context more than it helps it
    /// read: a transcript, word by word.
    fn compact(value: Value) -> Outcome {
        Outcome {
            content: vec![json!({ "type": "text", "text": value.to_string() })],
            structured: value.is_object().then_some(value),
            is_error: false,
        }
    }

    fn error(error: &ApiError) -> Outcome {
        let code = serde_json::to_value(error.code)
            .ok()
            .and_then(|code| code.as_str().map(str::to_owned))
            .unwrap_or_default();
        Outcome {
            content: vec![
                json!({ "type": "text", "text": format!("{} (code: {code})", error.message) }),
            ],
            structured: Some(json!({ "error": { "code": code, "message": error.message } })),
            is_error: true,
        }
    }
}

/// What a call may use besides its arguments.
pub struct Context<'a> {
    /// Where requests go.
    pub backend: &'a mut dyn Backend,
    /// Set when the client cancels the call.
    pub cancelled: &'a AtomicBool,
    /// Reports progress, when the client asked for it: done so far, out
    /// of a total, and a sentence.
    pub progress: Option<&'a dyn Fn(f64, f64, String)>,
}

/// The tools with their schemas, made once.
pub struct Toolbox {
    tools: Vec<(Tool, Value)>,
    schemas: Schemas,
}

impl Toolbox {
    /// Every tool in [`catalogue`], with the schema the API gives it.
    /// Panics on a tool whose method or command the API does not have: a
    /// test builds this, so the panic is a failed build, not a user's.
    pub fn new() -> Toolbox {
        let schemas = Schemas::generate();
        let tools = catalogue()
            .into_iter()
            .map(|tool| {
                let schema = input_schema(&schemas, &tool)
                    .unwrap_or_else(|| panic!("the API has nothing for the {} tool", tool.name));
                (tool, schema)
            })
            .collect();
        Toolbox { tools, schemas }
    }

    /// `tools/list`'s list.
    pub fn list(&self) -> Vec<Value> {
        self.tools
            .iter()
            .map(|(tool, schema)| {
                json!({
                    "name": tool.name,
                    "title": tool.title,
                    "description": tool.description,
                    "inputSchema": schema,
                    "annotations": {
                        "title": tool.title,
                        "readOnlyHint": tool.read_only,
                        "destructiveHint": tool.destructive,
                        "idempotentHint": tool.idempotent,
                        "openWorldHint": false,
                    },
                })
            })
            .collect()
    }

    /// The tool called `name`, with its schema.
    pub fn find(&self, name: &str) -> Option<&(Tool, Value)> {
        self.tools.iter().find(|(tool, _)| tool.name == name)
    }

    /// The schemas tools are cut from.
    pub fn schemas(&self) -> &Schemas {
        &self.schemas
    }

    /// Runs the tool `name`; `None` when there is no such tool.
    pub fn call(&self, name: &str, arguments: Value, context: Context<'_>) -> Option<Outcome> {
        let (tool, schema) = self.find(name)?;
        let arguments = match arguments {
            Value::Null => Value::Object(Map::new()),
            other => other,
        };
        if STRICT.contains(&name)
            && let Some(unknown) = unknown_field(schema, &arguments)
        {
            return Some(Outcome::error(&ApiError::invalid(format!(
                "invalid arguments: unknown field `{unknown}`"
            ))));
        }
        Some(match run(tool, arguments, context) {
            Ok(outcome) => outcome,
            Err(error) => Outcome::error(&error),
        })
    }
}

impl Default for Toolbox {
    fn default() -> Self {
        Toolbox::new()
    }
}

/// Tools that refuse an argument their schema does not name, as they
/// always have: a field of `captions_add` spelt wrong would otherwise be
/// dropped without a word, and the Captions sheet's choice used for it.
const STRICT: &[&str] = &["captions_add"];

/// The first of `arguments` that `schema` does not name.
fn unknown_field<'a>(schema: &Value, arguments: &'a Value) -> Option<&'a str> {
    let named = schema.get("properties").and_then(Value::as_object)?;
    arguments
        .as_object()?
        .keys()
        .map(String::as_str)
        .find(|key| !named.contains_key(*key))
}

/// The schema a tool's arguments follow.
fn input_schema(schemas: &Schemas, tool: &Tool) -> Option<Value> {
    match tool.action {
        Action::Method { method, .. } => schemas.method(method),
        Action::Command { op } => schemas.command(op),
        Action::Version => schemas.method("version"),
        Action::TimelineRead => {
            let mut schema = schemas.method("project.get")?;
            schema["properties"]["lane"] = json!({
                "type": "string",
                "description": "A lane's id: its clips one by one in time order, a page at a time, in place of the summary - how a long caption lane is read.",
            });
            schema["properties"]["after"] = json!({
                "type": "string",
                "description": "With `lane`: the id of the last clip the previous page listed; the list goes on from the clip after it, or from `nextId` should the lane now have that first, even if the lane changed in between.",
            });
            schema["properties"]["nextId"] = json!({
                "type": "string",
                "description": "With `after`: the `nextId` the previous page gave, the first clip it did not list; should `after` be gone, or now come after it, the list goes on from it.",
            });
            schema["properties"]["afterStart"] = json!({
                "type": "number",
                "description": "With `after`: the `afterStart` the previous page gave, that clip's start; should that clip be gone from the lane, the list goes on from the first clip starting no earlier, or from `nextId` should the lane have that first.",
            });
            schema["properties"]["from"] = json!({
                "type": "integer",
                "minimum": 0,
                "description": "With `lane`: where the list goes on by place, the `next` the last answer gave. Clips added or removed between pages move the places; `after` with `nextId` does not skip.",
            });
            Some(schema)
        }
        Action::Transcribe => {
            let mut schema = schemas.method("captions.transcribe")?;
            schema["properties"]["timeoutSeconds"] = wait_property();
            schema["properties"]["job"] = json!({
                "type": "string",
                "description": "The `job` an earlier call gave, to wait on or read on through rather than hear the clip anew.",
            });
            schema["properties"]["from"] = json!({
                "type": "integer",
                "minimum": 0,
                "description": "With `job`: where a long transcript goes on, the `next` the last answer gave.",
            });
            Some(schema)
        }
        Action::Place => {
            let mut schema = schemas.method("captions.place")?;
            schema["properties"]["job"] = json!({
                "type": "string",
                "description": "The `job` captions_transcribe gave: what it heard is placed, each word at its time.",
            });
            schema["properties"]["corrections"] = json!({
                "type": "array",
                "description": "With `job`: the stretches it misheard, by `index`, each with the `text` that was said.",
                "items": {
                    "type": "object",
                    "properties": {
                        "index": { "type": "integer", "minimum": 0 },
                        "text": { "type": "string" },
                    },
                    "required": ["index", "text"],
                },
            });
            // Given by the job instead, as a rule.
            if let Some(required) = schema["required"].as_array_mut() {
                required.retain(|name| name != "segments");
            }
            Some(schema)
        }
        Action::ExportWait => {
            let mut schema = schemas.method("export.status")?;
            schema["properties"]["timeoutSeconds"] = wait_property();
            Some(schema)
        }
        Action::PreviewFrame => schemas.method("preview.frame"),
        Action::Voice { method } => schemas.method(method),
        Action::Mask => {
            let update = schemas.command("updateClip")?;
            let mut masks = update
                .pointer("/properties/patch/properties/masks")?
                .clone();
            masks["description"] = json!("The masks, top first; empty takes them all off.");
            Some(json!({
                "type": "object",
                "properties": {
                    "path": update.pointer("/properties/path")?.clone(),
                    "clipId": update.pointer("/properties/clipId")?.clone(),
                    "masks": masks,
                },
                "required": ["path", "clipId", "masks"],
            }))
        }
    }
}

/// The `timeoutSeconds` a wait takes.
fn wait_property() -> Value {
    json!({
        "type": "number",
        "minimum": 0,
        "maximum": WAIT_LONGEST,
        "default": WAIT_DEFAULT,
        "description": "How long to wait, in seconds.",
    })
}

/// A request from a method's arguments.
fn request(method: &str, mut arguments: Value) -> Result<Request, ApiError> {
    let Some(fields) = arguments.as_object_mut() else {
        return Err(ApiError::invalid("the arguments are an object"));
    };
    fields.insert("method".to_owned(), json!(method));
    serde_json::from_value(arguments)
        .map_err(|error| ApiError::invalid(format!("invalid arguments: {error}")))
}

/// `edit.apply` of one command, from the command's arguments and the
/// project's `path` beside them.
fn edit(op: &str, mut arguments: Value) -> Result<Request, ApiError> {
    let Some(fields) = arguments.as_object_mut() else {
        return Err(ApiError::invalid("the arguments are an object"));
    };
    let path = fields
        .remove("path")
        .ok_or_else(|| ApiError::invalid("invalid arguments: missing field `path`"))?;
    fields.insert("op".to_owned(), json!(op));
    request("edit.apply", json!({ "path": path, "command": arguments }))
}

fn run(tool: &Tool, arguments: Value, context: Context<'_>) -> Result<Outcome, ApiError> {
    let backend = context.backend;
    match tool.action {
        Action::Method { method, reply } => {
            let result = backend.call(request(method, arguments)?)?;
            Ok(Outcome::json(match reply {
                Reply::Raw => result,
                Reply::Summary => summary::view(&result),
            }))
        }
        Action::Command { op } => {
            let result = backend.call(edit(op, arguments)?)?;
            Ok(Outcome::json(summary::view(&result)))
        }
        Action::Version => {
            let mut result = backend.call(request("version", arguments)?)?;
            // The app's name, beside the build's version under `concat`,
            // which clients already read and which stays.
            result["app"] = json!("PAO");
            result["mcp"] = backend.describe();
            Ok(Outcome::json(result))
        }
        Action::TimelineRead => timeline_read(arguments, backend),
        Action::Transcribe => transcribe(arguments, backend, context.cancelled, context.progress),
        Action::Place => place(arguments, backend),
        Action::Voice { method } => voice(
            method,
            arguments,
            backend,
            context.cancelled,
            context.progress,
        ),
        Action::ExportWait => export_wait(arguments, backend, context.cancelled, context.progress),
        Action::PreviewFrame => preview(arguments, backend),
        Action::Mask => {
            let result = backend.call(mask(arguments)?)?;
            Ok(Outcome::json(summary::view(&result)))
        }
    }
}

/// `timeline_read`: the project's summary; or with `lane`, that lane's
/// clips one by one - as many as fit in [`LANE_PAGE`], always one at
/// least - from just `after` the clip the page before ended on or from
/// `nextId`, the first clip it left out, whichever the lane now has
/// first, wherever it has them, or from its clip `from` by place; and
/// when more remain, the clip this page ends on and the first it leaves
/// out, to go on from: how a caption lane the summary sums up is read.
/// Going on from those two clips, rather than from a place, skips nothing
/// when an edit between pages adds or takes away clips before them, nor
/// when a ripple takes away the clip a page ended on and pulls the clips
/// after it back onto or before where it was. With that clip gone, the
/// first clip starting no earlier than it did counts too, so a `nextId`
/// dragged later hides nothing between.
fn timeline_read(mut arguments: Value, backend: &mut dyn Backend) -> Result<Outcome, ApiError> {
    let invalid = |why: &str| ApiError::invalid(format!("invalid arguments: {why}"));
    let fields = arguments
        .as_object_mut()
        .ok_or_else(|| invalid("the arguments are an object"))?;
    let lane = match fields.remove("lane") {
        None | Some(Value::Null) => None,
        Some(Value::String(lane)) => Some(lane),
        Some(_) => return Err(invalid("`lane` is a lane's id, such as \"t3\"")),
    };
    let from = match fields.remove("from") {
        None | Some(Value::Null) => None,
        Some(value) => Some(
            value
                .as_u64()
                .and_then(|from| usize::try_from(from).ok())
                .ok_or_else(|| invalid("`from` is a clip's place on its lane, from 0"))?,
        ),
    };
    let after = match fields.remove("after") {
        None | Some(Value::Null) => None,
        Some(Value::String(after)) => Some(after),
        Some(_) => return Err(invalid("`after` is a clip's id, such as \"c12\"")),
    };
    let since = match fields.remove("afterStart") {
        None | Some(Value::Null) => None,
        Some(value) => Some(
            value
                .as_f64()
                .ok_or_else(|| invalid("`afterStart` is a start in seconds"))?,
        ),
    };
    let unlisted = match fields.remove("nextId") {
        None | Some(Value::Null) => None,
        Some(Value::String(unlisted)) => Some(unlisted),
        Some(_) => return Err(invalid("`nextId` is a clip's id, such as \"c13\"")),
    };
    if since.is_some() && after.is_none() {
        return Err(invalid(
            "`afterStart` goes with `after`: the start of the clip it names",
        ));
    }
    if unlisted.is_some() && after.is_none() {
        return Err(invalid(
            "`nextId` goes with `after`: the first clip the page that gave both did not list",
        ));
    }
    let Some(lane) = lane else {
        if from.is_some() || after.is_some() {
            return Err(invalid(
                "`from` and `after` go on through one lane's clips: name the lane with `lane`",
            ));
        }
        let view = backend.call(request("project.get", arguments)?)?;
        return Ok(Outcome::json(summary::view(&view)));
    };
    if from.is_some() && after.is_some() {
        return Err(invalid(
            "`from` and `after` each say where the list goes on: give one",
        ));
    }
    let view = backend.call(request("project.get", arguments)?)?;
    let clips = summary::lane(&view, &lane).ok_or_else(|| {
        ApiError::invalid(format!(
            "no lane {lane} on the active timeline: timeline_read lists the lanes"
        ))
    })?;
    let count = clips.len();
    if count == 0 && from.unwrap_or(0) == 0 {
        return Ok(Outcome::json(
            json!({ "lane": lane, "clips": [], "note": "nothing is on the lane" }),
        ));
    }
    // Where the page begins: at a place; or going on from the page before,
    // at whichever the lane now has first of the clip just after the one
    // that page ended on and the first it left out (`nextId`), wherever
    // the lane has them now - a clip listed again is harmless, one skipped
    // is not - or, with both gone from the lane, at the first clip that
    // starts no earlier than the one it ended on did (`gone`), which may
    // miss one a ripple pulled back further, and says so.
    let place = |id: &str| {
        clips
            .iter()
            .position(|clip| clip["id"].as_str() == Some(id))
    };
    let past = after.as_deref().and_then(place).map(|at| at + 1);
    let resumed = unlisted.as_deref().and_then(place);
    // With `after` gone, the first clip that starts no earlier than it did
    // counts as well: a `nextId` dragged later than the clips after it must
    // not hide them, while one a ripple pulled back still comes first.
    let by_time = match (past, since) {
        (None, Some(since)) if after.is_some() => Some(
            clips
                .iter()
                .position(|clip| clip["start"].as_f64().is_some_and(|start| start >= since))
                .unwrap_or(count),
        ),
        _ => None,
    };
    // `nextId` gone from the lane as well, said after `after` is.
    let nor = match (&unlisted, resumed) {
        (Some(unlisted), None) => format!(", nor is clip {unlisted}"),
        _ => String::new(),
    };
    let (first, gone) = match (&after, past.into_iter().chain(resumed).min()) {
        (None, _) => (from.unwrap_or(0), None),
        (Some(_), Some(at)) => (by_time.map_or(at, |by_time| at.min(by_time)), None),
        (Some(after), None) => {
            let since = since.ok_or_else(|| {
                ApiError::invalid(match &unlisted {
                    None => format!(
                        "invalid arguments: clip {after} is no longer on lane {lane} - removed, or moved to another lane, since the page that listed it - so the list cannot go on after it: give \"nextId\" and \"afterStart\" too, as that page gave them, to go on from the first clip it did not list or, with that gone as well, from the first clip that starts no earlier; or read the lane again from its first clip"
                    ),
                    Some(unlisted) => format!(
                        "invalid arguments: clip {after} is no longer on lane {lane} - removed, or moved to another lane, since the page that listed it - nor is clip {unlisted}, the first it did not list, so the list cannot go on after it: give \"afterStart\" too, the start that page gave, to go on from the first clip that starts no earlier, or read the lane again from its first clip"
                    ),
                })
            })?;
            let later = clips
                .iter()
                .position(|clip| clip["start"].as_f64().is_some_and(|start| start >= since))
                .unwrap_or(count);
            (later, Some(since))
        }
    };
    let missed = "a clip a ripple pulled back onto or before that start may be missed: read the lane from its first clip to be sure";
    if first >= count {
        let Some(after) = &after else {
            return Err(ApiError::invalid(format!(
                "invalid arguments: lane {lane} holds {count} clips, numbered from 0"
            )));
        };
        let note = match gone {
            Some(since) => format!(
                "clip {after} is no longer on lane {lane}{nor}, and no clip on it starts at or after {since} s: the list is done, though {missed}"
            ),
            None => format!("clip {after} is the last on lane {lane}: the list is done"),
        };
        return Ok(Outcome::json(
            json!({ "lane": lane, "clips": [], "note": note }),
        ));
    }
    let page = page_of(clips[first..].iter().cloned(), LANE_PAGE);
    let next = first + page.len();
    let end = page
        .last()
        .map(|clip| (clip["id"].clone(), clip["start"].clone()));
    let mut result = json!({ "lane": lane, "clips": page });
    let mut notes = Vec::new();
    if let (Some(after), None) = (&after, past) {
        notes.push(match gone {
            Some(since) => format!(
                "clip {after} is no longer on lane {lane}{nor}: the list goes on from the first clip that starts at or after {since} s, and {missed}"
            ),
            None => match since {
                Some(since) => format!(
                    "clip {after} is no longer on lane {lane}: the list goes on from the first clip the page before did not list, or from the first clip that starts at or after {since} s should the lane now have that first"
                ),
                None => format!(
                    "clip {after} is no longer on lane {lane}: the list goes on from the first clip the page before did not list"
                ),
            },
        });
    }
    if let (Some((id, start)), Some(left)) = (end, clips.get(next)) {
        // `next` still names the place, for an agent going on `from` it;
        // `nextId` the first clip left out, to go on from should a ripple
        // take the clip this page ends on away.
        result["next"] = json!(next);
        result["after"] = id.clone();
        result["afterStart"] = start.clone();
        result["nextId"] = left["id"].clone();
        notes.push(format!(
            "clips {first} to {} of {count}: call timeline_read again with \"lane\": \"{lane}\", \"after\": {id}, \"afterStart\": {start} and \"nextId\": {} for the rest",
            next - 1,
            left["id"]
        ));
    }
    if !notes.is_empty() {
        result["note"] = json!(notes.join("; "));
    }
    Ok(Outcome::compact(result))
}

/// As many of `items` as fit in `budget` characters of their JSON, in
/// order, and always the first.
fn page_of(items: impl Iterator<Item = Value>, budget: usize) -> Vec<Value> {
    let mut page = Vec::new();
    let mut size = 0;
    for item in items {
        let length = item.to_string().len();
        if !page.is_empty() && size + length > budget {
            break;
        }
        size += length;
        page.push(item);
    }
    page
}

/// `clip_masks`: a clip patch with only its masks.
fn mask(mut arguments: Value) -> Result<Request, ApiError> {
    let invalid = |why: &str| ApiError::invalid(format!("invalid arguments: {why}"));
    let fields = arguments
        .as_object_mut()
        .ok_or_else(|| invalid("the arguments are an object"))?;
    let path = fields
        .remove("path")
        .ok_or_else(|| invalid("missing field `path`"))?;
    let clip = fields
        .remove("clipId")
        .ok_or_else(|| invalid("missing field `clipId`"))?;
    let masks = fields
        .remove("masks")
        .ok_or_else(|| invalid("missing field `masks`"))?;
    if let Some(unknown) = fields.keys().next() {
        return Err(invalid(&format!("unknown field `{unknown}`")));
    }
    edit(
        "updateClip",
        json!({ "path": path, "clipId": clip, "patch": { "masks": masks } }),
    )
}

/// `captions_transcribe`: the clip's speech heard - or a hearing an earlier
/// call began, named by `job`, waited on again - until the job ends or the
/// time is up, with progress reported on the way; what was heard, from the
/// stretch `from` on, as [`transcript`] pages it.
fn transcribe(
    mut arguments: Value,
    backend: &mut dyn Backend,
    cancelled: &AtomicBool,
    progress: Option<&dyn Fn(f64, f64, String)>,
) -> Result<Outcome, ApiError> {
    let timeout = wait_seconds(&mut arguments)?;
    let clip = arguments.get("clipId").cloned().unwrap_or(Value::Null);
    let from = match arguments
        .as_object_mut()
        .and_then(|fields| fields.remove("from"))
    {
        None | Some(Value::Null) => None,
        Some(value) => Some(
            value
                .as_u64()
                .and_then(|index| usize::try_from(index).ok())
                .ok_or_else(|| {
                    ApiError::invalid("invalid arguments: `from` is a stretch's `index`")
                })?,
        ),
    };
    let job = match arguments
        .as_object_mut()
        .and_then(|fields| fields.remove("job"))
    {
        None | Some(Value::Null) => {
            if from.is_some() {
                return Err(ApiError::invalid(
                    "invalid arguments: `from` goes on through the transcript of a hearing's `job`",
                ));
            }
            let started = backend.call(request("captions.transcribe", arguments)?)?;
            started["job"]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| ApiError::failed("the hearing began without a job to follow"))?
        }
        Some(Value::String(job)) => job,
        Some(_) => {
            return Err(ApiError::invalid(
                "invalid arguments: `job` is a job's name, such as \"j3\"",
            ));
        }
    };
    let status = request("export.status", json!({ "job": job }))?;
    let until = Instant::now() + Duration::from_secs_f64(timeout);
    let mut reported = -1.0_f64;
    loop {
        let current = backend.call(status.clone())?;
        let stage = current["stage"].as_str().unwrap_or_default().to_owned();
        match current["state"].as_str() {
            Some("running") => {}
            Some("done") => {
                if let Some(progress) = progress {
                    progress(100.0, 100.0, "heard".to_owned());
                }
                let result = transcript(&job, &clip, &current["segments"], from.unwrap_or(0))?;
                return Ok(Outcome::compact(result));
            }
            _ => {
                return Err(serde_json::from_value(current["error"].clone())
                    .unwrap_or_else(|_| ApiError::failed("the hearing ended without its words")));
            }
        }
        if let Some(progress) = progress {
            // Reading the sound and loading the model are the first tenth
            // of the bar; hearing is the rest. A value must rise.
            let fraction = current["fraction"].as_f64().unwrap_or(0.0).clamp(0.0, 1.0);
            let overall = match stage.as_str() {
                "hearing" => (10.0 + 90.0 * fraction).min(99.9),
                "loading" => 5.0,
                _ => 0.0,
            };
            if overall > reported {
                reported = overall;
                progress(
                    (overall * 10.0).round() / 10.0,
                    100.0,
                    format!("running {stage}").trim().to_owned(),
                );
            }
        }
        if cancelled.load(Ordering::Relaxed) {
            return Err(ApiError::new(
                ErrorCode::Cancelled,
                format!(
                    "stopped waiting; the hearing goes on as job {job}, which captions_cancel stops"
                ),
            ));
        }
        if Instant::now() >= until {
            return Ok(Outcome::json(json!({
                "job": job,
                "clipId": clip,
                "state": "running",
                "stage": stage,
                "fraction": current["fraction"],
                "note": format!(
                    "still hearing: call captions_transcribe again with the same arguments and \"job\": \"{job}\", or stop it with captions_cancel"
                ),
            })));
        }
        std::thread::sleep(POLL);
    }
}

/// What the hearing `job` of `clip` heard, from its stretch `from` on: each
/// stretch numbered, as `captions_place` corrects it, and it and each of
/// its words timed to the millisecond - an agent's context being better
/// spent on words than on digits - as many stretches as fit in
/// [`TRANSCRIPT_PAGE`], always one at least, and the one to go on from
/// when more remain.
fn transcript(job: &str, clip: &Value, segments: &Value, from: usize) -> Result<Value, ApiError> {
    let heard = segments.as_array().map(Vec::as_slice).unwrap_or_default();
    if heard.is_empty() {
        return Ok(json!({
            "job": job, "clipId": clip, "segments": [], "note": "nothing was said in the clip",
        }));
    }
    if from >= heard.len() {
        return Err(ApiError::invalid(format!(
            "invalid arguments: hearing {job} heard {} stretches, numbered from 0",
            heard.len()
        )));
    }
    let timed = |part: &Value| {
        let seconds = |key: &str| summary::round(part[key].as_f64().unwrap_or(0.0), 3);
        json!({ "start": seconds("start"), "end": seconds("end"), "text": part["text"] })
    };
    let stretches = heard.iter().enumerate().skip(from).map(|(index, segment)| {
        let mut stretch = timed(segment);
        stretch["index"] = json!(index);
        if let Some(words) = segment["words"]
            .as_array()
            .filter(|words| !words.is_empty())
        {
            stretch["words"] = words.iter().map(timed).collect();
        }
        stretch
    });
    let page = page_of(stretches, TRANSCRIPT_PAGE);
    let next = from + page.len();
    let mut result = json!({ "job": job, "clipId": clip, "segments": page });
    if next < heard.len() {
        result["next"] = json!(next);
        result["note"] = json!(format!(
            "stretches {from} to {} of {}: call captions_transcribe again with \"job\": \"{job}\" and \"from\": {next} for the rest",
            next - 1,
            heard.len()
        ));
    }
    Ok(result)
}

/// `captions_place`: `captions.place` of the words a hearing kept - named
/// by its `job`, the stretches it misheard corrected - or of the
/// `segments` given; what was placed, in short.
fn place(mut arguments: Value, backend: &mut dyn Backend) -> Result<Outcome, ApiError> {
    let invalid = |why: &str| ApiError::invalid(format!("invalid arguments: {why}"));
    let fields = arguments
        .as_object_mut()
        .ok_or_else(|| invalid("the arguments are an object"))?;
    let corrections = fields.remove("corrections").filter(|list| !list.is_null());
    match fields.remove("job") {
        None | Some(Value::Null) => {
            if corrections.is_some() {
                return Err(invalid(
                    "`corrections` amend the words of a hearing's `job`",
                ));
            }
        }
        Some(Value::String(job)) => {
            if fields.get("segments").is_some_and(|given| !given.is_null()) {
                return Err(invalid("a hearing's `job` or `segments`, not both"));
            }
            let mut segments = kept_words(&job, backend)?;
            let corrections = match corrections {
                None => Vec::new(),
                Some(Value::Array(corrections)) => corrections,
                Some(_) => return Err(invalid("`corrections` is a list of {index, text}")),
            };
            let count = segments.len();
            for correction in corrections {
                let (Some(index), Some(text)) =
                    (correction["index"].as_u64(), correction["text"].as_str())
                else {
                    return Err(invalid("each correction is an `index` and a `text`"));
                };
                let stretch = usize::try_from(index)
                    .ok()
                    .and_then(|index| segments.get_mut(index))
                    .ok_or_else(|| {
                        invalid(&format!(
                            "hearing {job} heard {count} stretches, numbered from 0; there is no {index}"
                        ))
                    })?;
                stretch["text"] = json!(text);
            }
            fields.insert("segments".to_owned(), Value::Array(segments));
        }
        Some(_) => return Err(invalid("`job` is a job's name, such as \"j3\"")),
    }
    let result = backend.call(request("captions.place", arguments)?)?;
    Ok(Outcome::json(summary::placed_captions(&result)))
}

/// What the hearing `job` heard, each stretch with its words' times, as
/// its status keeps it once it is done.
fn kept_words(job: &str, backend: &mut dyn Backend) -> Result<Vec<Value>, ApiError> {
    let status = backend.call(request("export.status", json!({ "job": job }))?)?;
    match status["state"].as_str() {
        Some("done") => {}
        Some("running") => {
            return Err(ApiError::new(
                ErrorCode::Busy,
                format!(
                    "hearing {job} is still going: wait for it with captions_transcribe and \"job\": \"{job}\""
                ),
            ));
        }
        _ => {
            return Err(
                serde_json::from_value(status["error"].clone()).unwrap_or_else(|_| {
                    ApiError::failed(format!("hearing {job} ended without its words"))
                }),
            );
        }
    }
    match status.get("segments") {
        Some(Value::Array(segments)) if !segments.is_empty() => Ok(segments.clone()),
        _ => Err(ApiError::invalid(format!(
            "job {job} kept no words to place: it heard nothing, or it was not a hearing"
        ))),
    }
}

/// How long a wait may last: its `timeoutSeconds`, taken out of the
/// arguments, `WAIT_DEFAULT` when absent and `WAIT_LONGEST` at most.
fn wait_seconds(arguments: &mut Value) -> Result<f64, ApiError> {
    match arguments
        .as_object_mut()
        .and_then(|fields| fields.remove("timeoutSeconds"))
    {
        None | Some(Value::Null) => Ok(WAIT_DEFAULT),
        Some(value) => value
            .as_f64()
            .filter(|seconds| seconds.is_finite() && *seconds >= 0.0)
            .map(|seconds| seconds.min(WAIT_LONGEST))
            .ok_or_else(|| {
                ApiError::invalid("invalid arguments: `timeoutSeconds` is a number of seconds")
            }),
    }
}

/// `titles_read_aloud` and `voiceover_add`: the reading `method` started,
/// waited on with its progress reported until it has placed its voices,
/// and the project as it then stands, with what each read came to. A
/// call the client cancels asks the reading to stop and is answered with
/// nothing, as the protocol has it: a reading stopped before its voices
/// are placed changes nothing, and one already placing them lands all the
/// same. One still reading when the wait is up says so, and how to follow
/// or stop it; its voices land when it ends.
fn voice(
    method: &str,
    arguments: Value,
    backend: &mut dyn Backend,
    cancelled: &AtomicBool,
    progress: Option<&dyn Fn(f64, f64, String)>,
) -> Result<Outcome, ApiError> {
    let path = arguments.get("path").cloned().unwrap_or(Value::Null);
    let started = backend.call(request(method, arguments)?)?;
    let job = started.get("job").cloned().unwrap_or(Value::Null);
    let status = request("export.status", json!({ "job": job }))?;
    let until = Instant::now() + Duration::from_secs_f64(WAIT_LONGEST);
    let mut reported = -1.0_f64;
    loop {
        let mut current = backend.call(status.clone())?;
        let state = current["state"].as_str().unwrap_or_default().to_owned();
        if let Some(progress) = progress {
            let fraction = current["fraction"].as_f64().unwrap_or(0.0).clamp(0.0, 1.0);
            let overall = if state == "running" {
                (fraction * 100.0).min(99.9)
            } else {
                100.0
            };
            if overall > reported {
                reported = overall;
                let stage = current["stage"].as_str().unwrap_or("reading");
                progress(
                    (overall * 10.0).round() / 10.0,
                    100.0,
                    format!("{state} {stage}").trim().to_owned(),
                );
            }
        }
        match state.as_str() {
            "running" => {}
            "done" => {
                let view = backend.call(request("project.get", json!({ "path": path }))?)?;
                let mut summary = summary::view(&view);
                summary["reads"] = current["reads"].take();
                return Ok(Outcome::json(summary));
            }
            _ => {
                return Err(serde_json::from_value(current["error"].take())
                    .unwrap_or_else(|_| ApiError::failed("the reading ended without its voices")));
            }
        }
        if cancelled.load(Ordering::Relaxed) {
            // A reading that has ended meanwhile has nothing left to stop.
            let _ = backend.call(request("speech.cancel", json!({ "job": job }))?);
            return Err(ApiError::new(
                ErrorCode::Cancelled,
                "stopped: the reading was cancelled",
            ));
        }
        if Instant::now() >= until {
            current["note"] = json!(
                "still reading: follow the job with export_wait, or stop it with export_cancel; its voices are placed when it ends"
            );
            return Ok(Outcome::json(current));
        }
        std::thread::sleep(POLL);
    }
}

/// `export_wait`: the job's status once it has ended, or when the time is
/// up, with progress reported on the way.
fn export_wait(
    mut arguments: Value,
    backend: &mut dyn Backend,
    cancelled: &AtomicBool,
    progress: Option<&dyn Fn(f64, f64, String)>,
) -> Result<Outcome, ApiError> {
    let timeout = wait_seconds(&mut arguments)?;
    let status = request("export.status", arguments)?;
    let until = Instant::now() + Duration::from_secs_f64(timeout);
    let mut reported = -1.0_f64;
    loop {
        let mut current = backend.call(status.clone())?;
        let running = current["state"] == "running";
        if let Some(progress) = progress {
            let stage = current["stage"].as_str().unwrap_or_default();
            let place = stage_place(stage) as f64;
            let fraction = current["fraction"].as_f64().unwrap_or(0.0).clamp(0.0, 1.0);
            let overall = if !running {
                100.0
            } else if matches!(stage, "loading" | "reading") {
                // A reading aloud followed here once its own wait ran out:
                // its fraction is the whole reading, as `voice` reports
                // it, not one stage of an export's five.
                (fraction * 100.0).min(99.9)
            } else {
                ((place + fraction) / STAGES as f64 * 100.0).min(99.9)
            };
            // A progress value must rise; a stage that starts over at 0
            // says nothing new until it passes where the last one was.
            if overall > reported {
                reported = overall;
                let frames = match (current["frame"].as_i64(), current["total"].as_i64()) {
                    (Some(frame), Some(total)) if total > 0 => format!(" {frame}/{total}"),
                    _ => String::new(),
                };
                let state = current["state"].as_str().unwrap_or_default();
                progress(
                    (overall * 10.0).round() / 10.0,
                    100.0,
                    format!("{state} {stage}{frames}").trim().to_owned(),
                );
            }
        }
        if !running {
            return Ok(Outcome::json(current));
        }
        if cancelled.load(Ordering::Relaxed) {
            return Err(ApiError::new(
                ErrorCode::Cancelled,
                "stopped waiting; the export goes on",
            ));
        }
        if Instant::now() >= until {
            current["note"] = json!("still running: call export_wait again, or export_status");
            return Ok(Outcome::json(current));
        }
        std::thread::sleep(POLL);
    }
}

/// `preview_frame`: the picture as an image, or the file written.
fn preview(mut arguments: Value, backend: &mut dyn Backend) -> Result<Outcome, ApiError> {
    let wants_file = arguments
        .get("output")
        .is_some_and(|output| !output.is_null());
    let sized = ["width", "height"]
        .iter()
        .all(|key| arguments.get(*key).is_some_and(|value| !value.is_null()));
    if !wants_file && !sized {
        // The timeline's own frame, fitted within PREVIEW_SIDE.
        let path = arguments.get("path").cloned().unwrap_or(Value::Null);
        let view = backend.call(request("project.get", json!({ "path": path }))?)?;
        let width = view
            .pointer("/settings/width")
            .and_then(Value::as_f64)
            .unwrap_or(1920.0);
        let height = view
            .pointer("/settings/height")
            .and_then(Value::as_f64)
            .unwrap_or(1080.0);
        let scale = (PREVIEW_SIDE / width.max(height)).min(1.0);
        if let Some(fields) = arguments.as_object_mut() {
            fields.insert(
                "width".to_owned(),
                json!(((width * scale).round() as u32).max(1)),
            );
            fields.insert(
                "height".to_owned(),
                json!(((height * scale).round() as u32).max(1)),
            );
        }
    }
    let time = arguments.get("time").cloned().unwrap_or(Value::Null);
    let result = backend.call(request("preview.frame", arguments)?)?;
    let Some(png) = result.get("png").and_then(Value::as_str) else {
        return Ok(Outcome::json(result));
    };
    Ok(Outcome {
        content: vec![
            json!({ "type": "image", "data": png, "mimeType": "image/png" }),
            json!({
                "type": "text",
                "text": format!("The frame at {time} s, {}×{}.", result["width"], result["height"]),
            }),
        ],
        structured: Some(
            json!({ "width": result["width"], "height": result["height"], "time": time }),
        ),
        is_error: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::check;

    /// One call each tool may take, as an agent would write it.
    fn samples() -> Vec<(&'static str, Value)> {
        vec![
            ("concat_version", json!({})),
            ("project_list", json!({})),
            (
                "project_create",
                json!({ "location": "/tmp", "name": "Cut", "video": { "width": 1080, "height": 1920, "rateNum": 30, "rateDen": 1 } }),
            ),
            ("project_open", json!({ "path": "/tmp/Cut" })),
            ("project_save", json!({ "path": "/tmp/Cut" })),
            ("project_close", json!({ "path": "/tmp/Cut", "save": true })),
            (
                "timeline_read",
                json!({ "path": "/tmp/Cut", "lane": "t3", "after": "c120", "afterStart": 48.5, "nextId": "c121" }),
            ),
            ("project_get", json!({ "path": "/tmp/Cut" })),
            (
                "project_set_video",
                json!({ "path": "/tmp/Cut", "video": { "width": 1920, "height": 1080, "rateNum": 30000, "rateDen": 1001 } }),
            ),
            ("media_probe", json!({ "path": "/tmp/a.mp4" })),
            (
                "media_import",
                json!({ "path": "/tmp/Cut", "file": "/tmp/a.mp4" }),
            ),
            (
                "edit_apply",
                json!({ "path": "/tmp/Cut", "command": { "op": "addTrack" } }),
            ),
            ("edit_undo", json!({ "path": "/tmp/Cut" })),
            ("edit_redo", json!({ "path": "/tmp/Cut" })),
            (
                "clip_add",
                json!({ "path": "/tmp/Cut", "mediaId": "m1", "trackId": "t1", "start": 2.5 }),
            ),
            (
                "clip_trim",
                json!({ "path": "/tmp/Cut", "clipId": "c1", "edge": "end", "delta": -1.0, "ripple": true }),
            ),
            (
                "clips_split",
                json!({ "path": "/tmp/Cut", "clipIds": ["c1"], "time": 3.0 }),
            ),
            (
                "clips_move",
                json!({ "path": "/tmp/Cut", "moves": [{ "clipId": "c1", "start": 0.0, "trackId": "t2" }] }),
            ),
            (
                "clips_move_to_new_lane",
                json!({ "path": "/tmp/Cut", "moves": [{ "clipId": "c1", "start": 2.0 }], "bottom": true }),
            ),
            (
                "clips_remove",
                json!({ "path": "/tmp/Cut", "clipIds": ["c1"], "ripple": false }),
            ),
            (
                "clip_update",
                json!({ "path": "/tmp/Cut", "clipId": "c1", "patch": { "volume": 0.5, "crop": null, "transitionIn": { "id": "cross-fade", "duration": 0.5 }, "videoEffects": [{ "id": "concat.warm", "params": { "amount": 0.4 } }] } }),
            ),
            (
                "clip_transform",
                json!({ "path": "/tmp/Cut", "clipId": "c1", "scale": 1.2, "rotation": 15.0 }),
            ),
            (
                "clip_speed",
                json!({ "path": "/tmp/Cut", "clipId": "c1", "speed": 0.5 }),
            ),
            (
                "title_add",
                json!({ "path": "/tmp/Cut", "start": 1.0, "duration": 3.0, "above": true, "style": { "content": "Hello", "fontSize": 0.08, "align": "left" }, "offsetY": -0.3 }),
            ),
            (
                "title_style_words",
                json!({ "path": "/tmp/Cut", "clipId": "c1", "start": 0, "end": 4, "patch": { "color": "#ffd400", "fontWeight": 800 } }),
            ),
            (
                "title_clear_word_styles",
                json!({ "path": "/tmp/Cut", "clipId": "c1" }),
            ),
            (
                "captions_add",
                json!({ "path": "/tmp/Cut", "captions": [{ "start": 0.0, "end": 1.5, "text": "Hi" }], "style": { "color": "#ffff00" }, "offsetY": 0.3, "wordEffect": "karaoke", "keywords": true }),
            ),
            (
                "captions_transcribe",
                json!({ "path": "/tmp/Cut", "clipId": "c1", "language": "vi", "timeoutSeconds": 120 }),
            ),
            ("captions_cancel", json!({ "job": "j3" })),
            (
                "captions_place",
                json!({ "path": "/tmp/Cut", "clipId": "c1", "segments": [{ "start": 0.0, "end": 1.2, "text": "Mua ngay", "words": [{ "start": 0.0, "end": 0.5, "text": "Mua" }, { "start": 0.5, "end": 1.2, "text": "ngay" }] }], "length": "short", "wordEffect": "karaoke", "placement": "bottom" }),
            ),
            (
                "titles_read_aloud",
                json!({ "path": "/tmp/Cut", "clipIds": ["c1"], "trackId": "t3", "speed": 1.1 }),
            ),
            (
                "voiceover_add",
                json!({ "path": "/tmp/Cut", "text": "Giá chỉ 199k, mua ngay!", "start": 2.5, "model": "vits-piper-vi_VN-vais1000-medium-int8", "voice": 3100 }),
            ),
            (
                "keyframe_set",
                json!({ "path": "/tmp/Cut", "clipId": "c1", "property": "scale", "at": 0.0, "value": 1.0, "ease": [0.42, 0.0, 0.58, 1.0] }),
            ),
            (
                "keyframe_clear",
                json!({ "path": "/tmp/Cut", "clipId": "c1", "property": "opacity", "at": 1.0 }),
            ),
            (
                "clip_animate",
                json!({ "path": "/tmp/Cut", "clipId": "c1", "slot": "in", "kind": "slide-up", "seconds": 0.4 }),
            ),
            (
                "effect_layer_add",
                json!({ "path": "/tmp/Cut", "start": 0.0, "duration": 2.0, "effectId": "concat.warm", "name": "Warm", "trackId": null }),
            ),
            (
                "effect_key_set",
                json!({ "path": "/tmp/Cut", "clipId": "c1", "entry": 0, "key": "amount", "at": 0.5, "value": 0.8 }),
            ),
            ("track_add", json!({ "path": "/tmp/Cut", "bottom": false })),
            (
                "clips_add_sequence",
                json!({ "path": "/tmp/Cut", "mediaIds": ["m1", "m2"], "start": 0.0 }),
            ),
            (
                "clip_masks",
                json!({ "path": "/tmp/Cut", "clipId": "c1", "masks": [{ "id": "heart", "source": { "kind": "shape", "shape": "heart", "width": 0.5, "height": 0.5 }, "mode": "add", "feather": 0.1, "invert": true }] }),
            ),
            (
                "mask_key_set",
                json!({ "path": "/tmp/Cut", "clipId": "c1", "maskId": "heart", "number": "feather", "at": 0.5, "value": 0.3 }),
            ),
            (
                "clip_stabilize",
                json!({ "path": "/tmp/Cut", "clipId": "c1", "stabilize": { "smoothness": 0.7, "maxZoom": 1.2, "tripod": false } }),
            ),
            (
                "clip_frame",
                json!({ "path": "/tmp/Cut", "clipId": "c1", "framing": "fill" }),
            ),
            (
                "timeline_background",
                json!({ "path": "/tmp/Cut", "timelineId": "tl1", "background": { "kind": "blur", "amount": 0.5 } }),
            ),
            (
                "timeline_linkage",
                json!({ "path": "/tmp/Cut", "timelineId": "tl1", "on": false }),
            ),
            ("effects_list", json!({ "kind": "transition" })),
            ("template_list", json!({})),
            ("sounds_list", json!({})),
            (
                "sound_add",
                json!({ "path": "/tmp/Cut", "soundId": "whoosh-fast-1", "start": 2.5 }),
            ),
            ("shapes_list", json!({})),
            ("clips_bounds", json!({ "path": "/tmp/Cut" })),
            (
                "project_cover",
                json!({ "path": "/tmp/Cut", "output": "/tmp/cover.png", "width": 270, "height": 480 }),
            ),
            (
                "template_instantiate",
                json!({ "template": "/t", "location": "/tmp", "name": "From", "fills": [{ "mediaId": "m1", "file": "/tmp/a.mp4" }] }),
            ),
            (
                "export_start",
                json!({ "path": "/tmp/Cut", "output": "/tmp/cut.mp4", "crf": 23, "codec": "h264" }),
            ),
            (
                "clip_cut_silences",
                json!({ "path": "/tmp/Cut", "clipId": "c1", "minSilence": 0.5, "pad": 0.1, "ripple": true }),
            ),
            (
                "clip_auto_duck",
                json!({ "path": "/tmp/Cut", "clipId": "c2", "level": 0.2, "attack": 0.15, "release": 0.5 }),
            ),
            (
                "clip_reframe",
                json!({ "path": "/tmp/Cut", "clipId": "c1" }),
            ),
            ("export_status", json!({ "job": "j1" })),
            ("export_wait", json!({ "job": "j1", "timeoutSeconds": 5 })),
            ("export_cancel", json!({ "job": "j1" })),
            (
                "preview_frame",
                json!({ "path": "/tmp/Cut", "time": 1.5, "width": 320, "height": 180 }),
            ),
        ]
    }

    #[test]
    fn every_tool_has_a_schema_and_a_sample_and_names_are_unique() {
        let toolbox = Toolbox::new();
        let listed = toolbox.list();
        let samples = samples();
        assert_eq!(listed.len(), samples.len(), "a sample for every tool");
        let mut names: Vec<&str> = listed
            .iter()
            .filter_map(|tool| tool["name"].as_str())
            .collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), listed.len(), "unique names");
        for tool in &listed {
            let name = tool["name"].as_str().expect("named");
            assert!(
                name.len() <= 64 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
                "{name}"
            );
            assert_eq!(tool["inputSchema"]["type"], "object", "{name}");
            assert!(
                tool["description"]
                    .as_str()
                    .is_some_and(|text| text.len() > 40),
                "{name}"
            );
        }
    }

    /// Every string in `value`, keys included, that holds `word`.
    fn saying(value: &Value, word: &str) -> Vec<String> {
        match value {
            Value::String(text) if text.contains(word) => vec![text.clone()],
            Value::Array(items) => items.iter().flat_map(|item| saying(item, word)).collect(),
            Value::Object(fields) => fields
                .iter()
                .flat_map(|(key, item)| {
                    let key = key.contains(word).then(|| key.clone());
                    key.into_iter().chain(saying(item, word))
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    /// What an agent, and the person its client shows the tools to, reads
    /// of them - titles, descriptions, every word of their schemas - calls
    /// the app PAO. `concat` stays only in names an agent passes back:
    /// `concat_version`, effect ids, `concat.json`.
    #[test]
    fn the_tools_call_the_app_pao() {
        for tool in Toolbox::new().list() {
            let said = saying(&tool, "Concat");
            assert!(said.is_empty(), "{}: {said:#?}", tool["name"]);
        }
    }

    /// The version names the app beside the build, which stays under
    /// `concat` for the clients that read it there.
    #[test]
    fn the_version_names_the_app_and_keeps_the_build() {
        let mut backend = Recording {
            asked: Vec::new(),
            answer: json!({ "apiVersion": "0.2", "concat": "0.2.13", "capabilities": ["events"] }),
        };
        let cancelled = AtomicBool::new(false);
        let context = Context {
            backend: &mut backend,
            cancelled: &cancelled,
            progress: None,
        };
        let outcome = Toolbox::new()
            .call("concat_version", json!({}), context)
            .expect("a tool");
        let version = outcome.structured.expect("an object");
        assert_eq!(version["app"], "PAO");
        assert_eq!(version["concat"], "0.2.13");
        assert_eq!(version["mcp"]["mode"], "test");
        assert!(matches!(backend.asked[..], [Request::Version]));
    }

    /// captions_add refuses an argument it does not know, as it always
    /// has, before anything is asked of the API: `offset_y` for `offsetY`
    /// is not dropped for the sheet's place.
    #[test]
    fn captions_add_refuses_an_argument_it_does_not_know() {
        let mut backend = Recording {
            asked: Vec::new(),
            answer: json!({}),
        };
        let cancelled = AtomicBool::new(false);
        let context = Context {
            backend: &mut backend,
            cancelled: &cancelled,
            progress: None,
        };
        let outcome = Toolbox::new()
            .call(
                "captions_add",
                json!({ "path": "/p", "captions": [{ "start": 0, "end": 1, "text": "Hi" }], "offset_y": 0.2 }),
                context,
            )
            .expect("a tool");
        assert!(outcome.is_error);
        assert!(
            outcome.content[0]["text"]
                .as_str()
                .is_some_and(|text| text.contains("unknown field `offset_y`")),
            "{:?}",
            outcome.content
        );
        assert!(backend.asked.is_empty(), "nothing asked of the API");
    }

    /// The round trip: what each tool's schema accepts is what its Rust
    /// type reads, and what the Rust type writes the schema accepts.
    #[test]
    fn every_sample_fits_its_schema_and_reads_as_its_request() {
        let toolbox = Toolbox::new();
        for (name, sample) in samples() {
            let (tool, schema) = toolbox.find(name).unwrap_or_else(|| panic!("no {name}"));
            check(schema, &sample, schema, name).unwrap_or_else(|why| panic!("{why}"));
            let built = match tool.action {
                Action::Method { method, .. } => request(method, sample.clone()),
                Action::Command { op } => edit(op, sample.clone()),
                Action::Version => request("version", sample.clone()),
                Action::TimelineRead => {
                    let mut sample = sample.clone();
                    if let Some(fields) = sample.as_object_mut() {
                        for paging in ["lane", "from", "after", "afterStart", "nextId"] {
                            fields.remove(paging);
                        }
                    }
                    request("project.get", sample)
                }
                Action::Transcribe => {
                    let mut sample = sample.clone();
                    if let Some(fields) = sample.as_object_mut() {
                        fields.remove("timeoutSeconds");
                        fields.remove("job");
                        fields.remove("from");
                    }
                    request("captions.transcribe", sample)
                }
                Action::Place => request("captions.place", sample.clone()),
                Action::Voice { method } => request(method, sample.clone()),
                Action::ExportWait => {
                    let mut sample = sample.clone();
                    sample
                        .as_object_mut()
                        .map(|fields| fields.remove("timeoutSeconds"));
                    request("export.status", sample)
                }
                Action::PreviewFrame => request("preview.frame", sample.clone()),
                Action::Mask => mask(sample.clone()),
            };
            let built = built.unwrap_or_else(|error| panic!("{name}: {error}"));
            // Back again: the request as the API writes it fits the API's
            // own schema for requests.
            let written = serde_json::to_value(&built).expect("writes");
            let root = concat_api::request_schema();
            check(&root, &written, &root, name).unwrap_or_else(|why| panic!("{why}"));
        }
    }

    /// A backend whose export reports the statuses it is given, in order,
    /// the last for ever.
    struct Statuses(std::collections::VecDeque<Value>);

    impl Backend for Statuses {
        fn call(&mut self, _request: Request) -> Result<Value, ApiError> {
            let status = if self.0.len() > 1 {
                self.0.pop_front()
            } else {
                self.0.front().cloned()
            };
            Ok(status.expect("a status"))
        }

        fn describe(&self) -> Value {
            json!({ "mode": "test" })
        }
    }

    /// An export that mixes sound and muxes it reports the stages the
    /// exporter names - "rendering", "mixing audio", "muxing" - and the
    /// wait's progress climbs through them to the end.
    #[test]
    fn export_wait_progress_follows_the_stages_the_exporter_reports() {
        let running = |stage: &str, frame: i64, total: i64| {
            json!({ "state": "running", "stage": stage, "frame": frame, "total": total,
                    "fraction": if total > 0 { frame as f64 / total as f64 } else { 0.0 } })
        };
        let mut backend = Statuses(
            [
                running("rendering", 50, 100),
                running("mixing audio", 0, 100),
                running("muxing", 100, 100),
                json!({ "state": "done", "stage": "muxing", "frame": 100, "total": 100, "fraction": 1.0 }),
            ]
            .into(),
        );
        let seen = std::cell::RefCell::new(Vec::new());
        let report =
            |progress: f64, total: f64, _: String| seen.borrow_mut().push((progress, total));
        let cancelled = AtomicBool::new(false);
        let outcome = export_wait(
            json!({ "job": "j1" }),
            &mut backend,
            &cancelled,
            Some(&report),
        )
        .expect("waits");
        assert!(!outcome.is_error);
        assert_eq!(
            *seen.borrow(),
            vec![(50.0, 100.0), (60.0, 100.0), (99.9, 100.0), (100.0, 100.0)]
        );
    }

    /// `kind: null` takes a move off and no `kind` keeps it to retime it:
    /// the schema lets both through and the command reads them apart, so
    /// an agent can do either.
    #[test]
    fn clip_animate_tells_a_move_taken_off_from_one_retimed() {
        let toolbox = Toolbox::new();
        let (_, schema) = toolbox.find("clip_animate").expect("a tool");
        let read = |arguments: Value| {
            check(schema, &arguments, schema, "clip_animate").unwrap_or_else(|why| panic!("{why}"));
            let built = edit("setClipMotion", arguments).expect("reads");
            serde_json::to_value(built).expect("writes")["command"].clone()
        };
        let off = read(json!({ "path": "/p", "clipId": "c1", "slot": "loop", "kind": null }));
        assert_eq!(off.get("kind"), Some(&Value::Null));
        let retimed = read(json!({ "path": "/p", "clipId": "c1", "slot": "in", "seconds": 1.2 }));
        assert_eq!(retimed.get("kind"), None);
        assert_eq!(retimed["seconds"], json!(1.2));
        let nowhere = json!({ "path": "/p", "clipId": "c1", "slot": "middle", "kind": "pop" });
        assert!(check(schema, &nowhere, schema, "clip_animate").is_err());
        assert!(edit("setClipMotion", nowhere).is_err());
    }

    /// A tool that replaces what a clip holds says it may, so a client
    /// that runs the harmless ones unasked asks first: the dips replace
    /// every key on the clip's level, the person's own included, and a
    /// reframe every key on its offset across, a pan keyed by hand too.
    #[test]
    fn ducking_and_reframing_say_they_may_overwrite_keys() {
        let toolbox = Toolbox::new();
        let listed = toolbox.list();
        for name in ["clip_auto_duck", "clip_reframe"] {
            let tool = listed
                .iter()
                .find(|tool| tool["name"] == name)
                .expect("a tool");
            assert_eq!(tool["annotations"]["destructiveHint"], true, "{name}");
            assert_eq!(tool["annotations"]["readOnlyHint"], false, "{name}");
        }
    }

    /// A reading aloud followed with export_wait after its own wait ran
    /// out rises as the reading does - its fraction is the whole reading -
    /// rather than crawling through the first fifth of an export's stages.
    #[test]
    fn export_wait_follows_a_reading_aloud_across_its_whole_fraction() {
        let running = |stage: &str, fraction: f64| json!({ "state": "running", "stage": stage, "fraction": fraction });
        let mut backend = Statuses(
            [
                running("loading", 0.0),
                running("reading", 0.5),
                json!({ "state": "done", "stage": "reading", "fraction": 1.0, "reads": [] }),
            ]
            .into(),
        );
        let seen = std::cell::RefCell::new(Vec::new());
        let report =
            |progress: f64, total: f64, _: String| seen.borrow_mut().push((progress, total));
        let cancelled = AtomicBool::new(false);
        let outcome = export_wait(
            json!({ "job": "j4" }),
            &mut backend,
            &cancelled,
            Some(&report),
        )
        .expect("waits");
        assert!(!outcome.is_error);
        assert_eq!(
            *seen.borrow(),
            vec![(0.0, 100.0), (50.0, 100.0), (100.0, 100.0)]
        );
    }

    /// A hearing is waited on to its end, its progress rising through the
    /// stages the transcriber reports, and what was heard comes back on one
    /// line, each stretch numbered and timed to the millisecond, with the
    /// job `captions_place` takes it by.
    #[test]
    fn captions_transcribe_waits_for_the_words_and_hands_them_back_to_place() {
        let running = |stage: &str, fraction: f64| json!({ "job": "j7", "state": "running", "stage": stage, "fraction": fraction });
        let mut backend = Statuses(
            [
                json!({ "job": "j7", "path": "/p", "output": "" }),
                running("reading", 0.0),
                running("loading", 0.0),
                running("hearing", 0.5),
                json!({ "job": "j7", "state": "done", "stage": "hearing", "fraction": 1.0, "segments": [
                    { "start": 0.123_456, "end": 1.000_000_1, "text": "Mua ngay", "words": [
                        { "start": 0.123_456, "end": 0.5004, "text": "Mua" },
                        { "start": 0.5004, "end": 1.000_000_1, "text": "ngay" }
                    ] }
                ] }),
            ]
            .into(),
        );
        let seen = std::cell::RefCell::new(Vec::new());
        let report =
            |progress: f64, total: f64, _: String| seen.borrow_mut().push((progress, total));
        let cancelled = AtomicBool::new(false);
        let outcome = transcribe(
            json!({ "path": "/p", "clipId": "c1" }),
            &mut backend,
            &cancelled,
            Some(&report),
        )
        .expect("waits");
        assert!(!outcome.is_error);
        assert_eq!(
            *seen.borrow(),
            vec![(0.0, 100.0), (5.0, 100.0), (55.0, 100.0), (100.0, 100.0)]
        );
        assert!(
            outcome.content[0]["text"]
                .as_str()
                .is_some_and(|text| !text.contains('\n')),
            "one line"
        );
        let heard = outcome.structured.expect("an object");
        assert_eq!(
            (&heard["job"], &heard["clipId"]),
            (&json!("j7"), &json!("c1"))
        );
        assert_eq!(
            heard["segments"],
            json!([{ "index": 0, "start": 0.123, "end": 1.0, "text": "Mua ngay", "words": [
                { "start": 0.123, "end": 0.5, "text": "Mua" },
                { "start": 0.5, "end": 1.0, "text": "ngay" }
            ] }])
        );
        assert!(heard.get("next").is_none(), "all of it in one answer");
        let toolbox = Toolbox::new();
        let (_, schema) = toolbox.find("captions_place").expect("a tool");
        let place = json!({ "path": "/p", "clipId": heard["clipId"], "job": heard["job"],
                            "corrections": [{ "index": 0, "text": "Mua ngay nhé" }], "wordEffect": "karaoke" });
        check(schema, &place, schema, "captions_place").unwrap_or_else(|why| panic!("{why}"));
    }

    /// A transcript too long for one answer comes in pages, each well
    /// inside what an agent's client takes from one call, every stretch
    /// once and in order, each answer naming where the next goes on from;
    /// going on needs the hearing's job, and a stretch it never heard is
    /// refused.
    #[test]
    fn a_long_transcript_comes_in_pages_from_its_job() {
        let segments: Vec<Value> = (0..400)
            .map(|index| {
                let start = f64::from(index) * 3.0;
                let words: Vec<Value> =
                    ["Hôm", "nay", "mình", "giới", "thiệu", "sản", "phẩm", "mới"]
                        .iter()
                        .enumerate()
                        .map(|(at, word)| {
                            let at = start + at as f64 * 0.375;
                            json!({ "start": at, "end": at + 0.375, "text": word })
                        })
                        .collect();
                json!({ "start": start, "end": start + 3.0,
                        "text": "Hôm nay mình giới thiệu sản phẩm mới", "words": words })
            })
            .collect();
        let mut backend = Statuses(
            [json!({ "job": "j4", "state": "done", "fraction": 1.0, "segments": segments })].into(),
        );
        let cancelled = AtomicBool::new(false);
        let toolbox = Toolbox::new();
        let (_, schema) = toolbox.find("captions_transcribe").expect("a tool");
        let mut from = 0;
        let mut pages = 0;
        loop {
            let arguments = json!({ "path": "/p", "clipId": "c1", "job": "j4", "from": from });
            check(schema, &arguments, schema, "captions_transcribe")
                .unwrap_or_else(|why| panic!("{why}"));
            let outcome = transcribe(arguments, &mut backend, &cancelled, None).expect("a page");
            let text = outcome.content[0]["text"].as_str().expect("text");
            assert!(
                text.len() < TRANSCRIPT_PAGE + 500,
                "{} characters",
                text.len()
            );
            let page = outcome.structured.expect("an object");
            let indices: Vec<u64> = page["segments"]
                .as_array()
                .expect("stretches")
                .iter()
                .filter_map(|stretch| stretch["index"].as_u64())
                .collect();
            assert_eq!(indices.first(), Some(&from), "it goes on where it was told");
            assert!(
                indices.windows(2).all(|pair| pair[1] == pair[0] + 1),
                "in order"
            );
            pages += 1;
            match page["next"].as_u64() {
                Some(next) => {
                    assert_eq!(next, from + indices.len() as u64);
                    assert!(
                        page["note"]
                            .as_str()
                            .is_some_and(|note| note.contains("\"from\""))
                    );
                    from = next;
                }
                None => {
                    assert_eq!(indices.last(), Some(&399), "to the last stretch");
                    break;
                }
            }
        }
        assert!(pages > 1, "a long transcript is paged");

        let alone = transcribe(
            json!({ "path": "/p", "clipId": "c1", "from": 8 }),
            &mut backend,
            &cancelled,
            None,
        );
        assert!(
            alone.is_err(),
            "`from` without a job would hear the clip again"
        );
        let Err(past) = transcribe(
            json!({ "path": "/p", "clipId": "c1", "job": "j4", "from": 400 }),
            &mut backend,
            &cancelled,
            None,
        ) else {
            panic!("a stretch it never heard");
        };
        assert!(past.message.contains("400 stretches"), "{past}");
    }

    /// A backend that answers each request as `answer` does, and keeps what
    /// it was asked.
    struct Answering<F> {
        asked: Vec<Request>,
        answer: F,
    }

    impl<F: FnMut(&Request) -> Value + Send> Backend for Answering<F> {
        fn call(&mut self, request: Request) -> Result<Value, ApiError> {
            let answer = (self.answer)(&request);
            self.asked.push(request);
            Ok(answer)
        }

        fn describe(&self) -> Value {
            json!({ "mode": "test" })
        }
    }

    /// Captions are placed from what a hearing's job kept, each word with
    /// its time and only the misheard stretch corrected, none of it sent
    /// back by the agent; what comes back is the caption lane in short.
    /// Corrections without a job, a job beside segments, a stretch the
    /// hearing never heard and a hearing still going are refused, and
    /// nothing is placed.
    #[test]
    fn captions_are_placed_by_the_hearings_job_with_its_corrections() {
        let kept = json!([
            { "start": 0.0, "end": 1.0, "text": "Son Bờ Lách Rút", "words": [
                { "start": 0.0, "end": 0.25, "text": "Son" }, { "start": 0.25, "end": 0.5, "text": "Bờ" },
                { "start": 0.5, "end": 0.75, "text": "Lách" }, { "start": 0.75, "end": 1.0, "text": "Rút" }
            ] },
            { "start": 1.5, "end": 2.5, "text": "chỉ 199k", "words": [
                { "start": 1.5, "end": 2.0, "text": "chỉ" }, { "start": 2.0, "end": 2.5, "text": "199k" }
            ] }
        ]);
        let caption = |id: &str, start: f64, text: &str| {
            json!({ "id": id, "kind": "text", "trackId": "t9", "start": start, "duration": 0.5,
                    "text": { "content": text } })
        };
        let edited = json!({
            "project": { "activeTimelineId": "tl1", "timelines": [{ "id": "tl1", "name": "Main",
                "tracks": [{ "id": "t1" }, { "id": "t9" }],
                "clips": [
                    { "id": "c1", "kind": "video", "trackId": "t1", "start": 0.0, "duration": 4.0 },
                    caption("c11", 1.5, "chỉ 199k"),
                    caption("c10", 0.0, "Son Black Rouge"),
                ] }], "media": [] },
            "settings": { "name": "Cut", "width": 1080, "height": 1920, "rateNum": 30, "rateDen": 1 },
            "canUndo": true, "canRedo": false, "createdId": "t9",
        });
        let answer = move |request: &Request| match request {
            Request::ExportStatus { job } if job == "j5" => {
                json!({ "job": "j5", "state": "done", "fraction": 1.0, "segments": kept })
            }
            Request::ExportStatus { .. } => {
                json!({ "job": "j6", "state": "running", "stage": "hearing", "fraction": 0.5 })
            }
            _ => edited.clone(),
        };
        let mut backend = Answering {
            asked: Vec::new(),
            answer,
        };
        let outcome = place(
            json!({ "path": "/p", "clipId": "c1", "job": "j5", "length": "line",
                    "corrections": [{ "index": 0, "text": "Son Black Rouge" }] }),
            &mut backend,
        )
        .expect("placed");
        let Some(Request::CaptionsPlace {
            segments, length, ..
        }) = backend.asked.last()
        else {
            panic!("not placed: {:?}", backend.asked);
        };
        assert_eq!(length.as_deref(), Some("line"));
        assert_eq!(segments.len(), 2);
        assert_eq!(
            segments[0].text, "Son Black Rouge",
            "the misheard stretch corrected"
        );
        assert_eq!(segments[0].words.len(), 4, "its words' times kept");
        assert!((segments[0].words[2].start - 0.5).abs() < 1e-9);
        assert_eq!(segments[1].text, "chỉ 199k", "the rest as it was heard");
        assert_eq!(
            outcome.structured.expect("an object"),
            json!({ "createdId": "t9", "captions": 2, "canUndo": true,
                    "first": { "id": "c10", "start": 0.0, "end": 0.5, "text": "Son Black Rouge" },
                    "last": { "id": "c11", "start": 1.5, "end": 2.0, "text": "chỉ 199k" } })
        );

        let asked = backend.asked.len();
        let own = json!([{ "start": 0.0, "end": 1.0, "text": "Son Black Rouge" }]);
        for (arguments, why) in [
            (
                json!({ "path": "/p", "clipId": "c1", "segments": own,
                        "corrections": [{ "index": 0, "text": "x" }] }),
                "corrections",
            ),
            (
                json!({ "path": "/p", "clipId": "c1", "job": "j5", "segments": own }),
                "not both",
            ),
            (
                json!({ "path": "/p", "clipId": "c1", "job": "j5",
                        "corrections": [{ "index": 2, "text": "x" }] }),
                "no 2",
            ),
            (
                json!({ "path": "/p", "clipId": "c1", "job": "j6" }),
                "still going",
            ),
        ] {
            let Err(refused) = place(arguments, &mut backend) else {
                panic!("placed despite {why}");
            };
            assert!(refused.message.contains(why), "{why}: {refused}");
        }
        assert!(
            backend.asked[asked..]
                .iter()
                .all(|request| matches!(request, Request::ExportStatus { .. })),
            "nothing placed"
        );
    }

    /// A backend that answers every request with `answer`, and keeps what
    /// it was asked.
    struct Recording {
        asked: Vec<Request>,
        answer: Value,
    }

    impl Backend for Recording {
        fn call(&mut self, request: Request) -> Result<Value, ApiError> {
            self.asked.push(request);
            Ok(self.answer.clone())
        }

        fn describe(&self) -> Value {
            json!({ "mode": "test" })
        }
    }

    /// A caption lane of hundreds - a long clip captioned word by word - is
    /// summed up in the summary every read and every edit answers with: on
    /// its lane, how many, their span and the first and last few with their
    /// ids, and none of them among the clips. `lane` reads its captions a
    /// page at a time, each page well inside what an agent's client takes
    /// from one call, every caption once and in order. `from` without a
    /// lane, a lane the timeline has not and a place past its end are
    /// refused.
    #[test]
    fn a_long_caption_lane_is_summed_up_and_read_a_page_at_a_time() {
        let mut clips = vec![json!({
            "id": "c1", "kind": "video", "trackId": "T1", "start": 0.0, "duration": 160.0,
            "mediaId": "m1", "sourceStart": 0.0,
        })];
        clips.extend((0..400).map(|index| {
            json!({ "id": format!("c{}", index + 10), "kind": "text", "trackId": "t9",
                    "name": "giảm giá", "start": f64::from(index) * 0.4, "duration": 0.4,
                    "text": { "content": "giảm giá" },
                    "videoEffects": [{ "id": "concat.word-highlight" }] })
        }));
        let mut backend = Recording {
            asked: Vec::new(),
            answer: json!({
                "project": { "activeTimelineId": "tl1", "media": [], "timelines": [{
                    "id": "tl1", "name": "Main", "clips": clips,
                    "tracks": [{ "id": "t9", "captions": { "style": {}, "offsetY": 0.35 } },
                               { "id": "T1" }] }] },
                "settings": { "name": "Cut", "width": 1080, "height": 1920, "rateNum": 30, "rateDen": 1 },
                "canUndo": true, "canRedo": false,
            }),
        };
        let toolbox = Toolbox::new();
        let cancelled = AtomicBool::new(false);
        let mut call = |name: &str, arguments: Value| {
            let context = Context {
                backend: &mut backend,
                cancelled: &cancelled,
                progress: None,
            };
            toolbox.call(name, arguments, context).expect("a tool")
        };

        let read = call("timeline_read", json!({ "path": "/p" }));
        let text = read.content[0]["text"].as_str().expect("text").len();
        assert!(text < 4_000, "{text} characters");
        let summary = read.structured.expect("an object");
        let lane = &summary["timeline"]["tracks"][0];
        assert_eq!(lane["captions"], 400);
        assert_eq!((&lane["start"], &lane["end"]), (&json!(0.0), &json!(160.0)));
        assert_eq!(
            lane["first"][0],
            json!({ "id": "c10", "start": 0.0, "end": 0.4, "text": "giảm giá" })
        );
        assert_eq!(lane["first"].as_array().map(Vec::len), Some(3));
        assert_eq!(lane["last"][2]["id"], "c409");
        assert!(
            lane["note"]
                .as_str()
                .is_some_and(|note| note.contains("\"lane\": \"t9\"")),
            "{lane}"
        );
        let listed = summary["timeline"]["clips"].as_array().expect("clips");
        assert_eq!(listed.len(), 1, "only the video: {listed:?}");
        let trimmed = call(
            "clip_trim",
            json!({ "path": "/p", "clipId": "c10", "edge": "end", "delta": 0.1 }),
        );
        assert_eq!(
            trimmed.structured.expect("an object")["timeline"],
            summary["timeline"],
            "an edit answers in the same short"
        );

        let (_, schema) = toolbox.find("timeline_read").expect("a tool");
        let mut arguments = json!({ "path": "/p", "lane": "t9" });
        let (mut pages, mut seen) = (0, Vec::new());
        loop {
            check(schema, &arguments, schema, "timeline_read")
                .unwrap_or_else(|why| panic!("{why}"));
            let outcome = call("timeline_read", arguments.clone());
            assert!(!outcome.is_error, "{:?}", outcome.content);
            let text = outcome.content[0]["text"].as_str().expect("text");
            assert!(text.len() < LANE_PAGE + 500, "{} characters", text.len());
            let page = outcome.structured.expect("an object");
            assert_eq!(page["lane"], "t9");
            for clip in page["clips"].as_array().expect("clips") {
                assert!(clip.get("track").is_none(), "the lane goes without saying");
                assert_eq!(clip["effects"], json!(["concat.word-highlight"]));
                seen.push(clip["id"].as_str().expect("an id").to_owned());
            }
            pages += 1;
            match page["next"].as_u64() {
                Some(next) => {
                    assert_eq!(next as usize, seen.len(), "it goes on where it stopped");
                    assert_eq!(page["after"], json!(seen.last()), "the page's last clip");
                    assert_eq!(
                        page["nextId"],
                        json!(format!("c{}", 10 + seen.len())),
                        "the first clip it left out"
                    );
                    for again in [
                        format!("\"after\": {}", page["after"]),
                        format!("\"nextId\": {}", page["nextId"]),
                    ] {
                        assert!(
                            page["note"]
                                .as_str()
                                .is_some_and(|note| note.contains(&again)),
                            "{page}"
                        );
                    }
                    arguments = json!({ "path": "/p", "lane": "t9", "after": page["after"],
                                        "afterStart": page["afterStart"], "nextId": page["nextId"] });
                }
                None => break,
            }
        }
        let every: Vec<String> = (10..410).map(|id| format!("c{id}")).collect();
        assert_eq!(seen, every, "every caption once, in time order");
        assert!(pages > 1, "a long lane comes in pages");

        // By place, as `from` still reads a lane, the same captions.
        let (mut from, mut by_place) = (0, Vec::new());
        loop {
            let page = call(
                "timeline_read",
                json!({ "path": "/p", "lane": "t9", "from": from }),
            )
            .structured
            .expect("an object");
            for clip in page["clips"].as_array().expect("clips") {
                by_place.push(clip["id"].as_str().expect("an id").to_owned());
            }
            match page["next"].as_u64() {
                Some(next) => from = next,
                None => break,
            }
        }
        assert_eq!(by_place, every, "every caption once, by place too");

        for (arguments, why) in [
            (json!({ "path": "/p", "from": 3 }), "name the lane"),
            (json!({ "path": "/p", "after": "c12" }), "name the lane"),
            (json!({ "path": "/p", "lane": "t4" }), "no lane t4"),
            (
                json!({ "path": "/p", "lane": "t9", "from": 400 }),
                "400 clips",
            ),
            (
                json!({ "path": "/p", "lane": "t9", "from": 3, "after": "c12" }),
                "give one",
            ),
            (
                json!({ "path": "/p", "lane": "t9", "afterStart": 1.2 }),
                "goes with `after`",
            ),
            (
                json!({ "path": "/p", "lane": "t9", "nextId": "c13" }),
                "`nextId` goes with `after`",
            ),
        ] {
            let outcome = call("timeline_read", arguments);
            assert!(outcome.is_error, "{why}");
            let said = outcome.content[0]["text"].as_str().unwrap_or_default();
            assert!(said.contains(why), "{why}: {said}");
        }
    }

    /// What an agent is told of `timeline_read` names the number of
    /// captions past which the summary sums a lane up.
    #[test]
    fn timeline_read_says_when_a_caption_lane_is_summed_up() {
        let toolbox = Toolbox::new();
        let (tool, schema) = toolbox.find("timeline_read").expect("a tool");
        let past = format!("past {} ", summary::LISTED_CAPTIONS);
        assert!(tool.description.contains(&past), "{}", tool.description);
        assert_eq!(schema["properties"]["lane"]["type"], "string");
        assert_eq!(schema["properties"]["from"]["type"], "integer");
        assert_eq!(schema["properties"]["after"]["type"], "string");
        assert_eq!(schema["properties"]["afterStart"]["type"], "number");
        assert_eq!(schema["properties"]["nextId"]["type"], "string");
    }

    /// A view of a timeline whose one lane, the caption lane `t9`, holds a
    /// caption for each `(id number, start)`, four tenths of a second long.
    fn caption_lane(captions: &[(u32, f64)]) -> Value {
        let clips: Vec<Value> = captions
            .iter()
            .map(|(id, start)| {
                json!({ "id": format!("c{id}"), "kind": "text", "trackId": "t9",
                        "name": "giảm giá", "start": start, "duration": 0.4,
                        "text": { "content": "giảm giá" } })
            })
            .collect();
        json!({
            "project": { "activeTimelineId": "tl1", "media": [], "timelines": [{
                "id": "tl1", "name": "Main", "clips": clips,
                "tracks": [{ "id": "t9", "captions": { "style": {}, "offsetY": 0.35 } }] }] },
            "settings": { "name": "Cut", "width": 1080, "height": 1920, "rateNum": 30, "rateDen": 1 },
            "canUndo": true, "canRedo": false,
        })
    }

    /// `after` goes on from the clip after the one the page before ended
    /// on, wherever the lane has it now: captions taken away before it
    /// between pages move every place `from` counts, and skip nothing
    /// here. With that clip itself gone and no `nextId` given, `afterStart`
    /// goes on from the first caption starting no earlier and says so, and
    /// without it the call is refused, saying why; after the lane's last
    /// clip the list is done.
    #[test]
    fn a_lane_changed_between_pages_is_read_on_after_the_last_clip_listed() {
        let lane: Vec<(u32, f64)> = (0..400)
            .map(|index| (index + 10, f64::from(index) * 0.4))
            .collect();
        let mut backend = Recording {
            asked: Vec::new(),
            answer: caption_lane(&lane),
        };
        let read = |backend: &mut Recording, arguments: Value| {
            timeline_read(arguments, backend).map(|outcome| outcome.structured.expect("an object"))
        };
        let first = read(&mut backend, json!({ "path": "/p", "lane": "t9" })).expect("a page");
        let listed = first["clips"].as_array().expect("clips").len();
        assert!((30..400).contains(&listed), "{listed} captions on a page");
        let last = &first["clips"][listed - 1];
        assert_eq!(last["id"], json!(format!("c{}", 9 + listed)));
        assert_eq!(first["after"], last["id"]);
        assert_eq!(first["afterStart"], last["start"]);
        assert_eq!(first["next"], json!(listed), "its place still given");
        let next = json!(format!("c{}", 10 + listed));
        assert_eq!(first["nextId"], next, "the first caption it left out");
        let on = |backend: &mut Recording, start: bool| {
            let mut arguments = json!({ "path": "/p", "lane": "t9", "after": first["after"] });
            if start {
                arguments["afterStart"] = first["afterStart"].clone();
            }
            read(backend, arguments)
        };

        // Ten captions before the page's last are taken away.
        let cut: Vec<(u32, f64)> = lane
            .iter()
            .copied()
            .filter(|(id, _)| !(20..30).contains(id))
            .collect();
        backend.answer = caption_lane(&cut);
        let page = on(&mut backend, true).expect("the next page");
        assert_eq!(page["clips"][0]["id"], next, "nothing skipped");
        assert!(
            page["note"]
                .as_str()
                .is_none_or(|note| !note.contains("no longer"))
        );
        let by_place = read(
            &mut backend,
            json!({ "path": "/p", "lane": "t9", "from": listed }),
        )
        .expect("a page by place");
        assert_eq!(
            by_place["clips"][0]["id"],
            json!(format!("c{}", 20 + listed)),
            "by place, ten are skipped"
        );

        // The page's last caption is taken away too.
        let gone: Vec<(u32, f64)> = cut
            .iter()
            .copied()
            .filter(|(id, _)| json!(format!("c{id}")) != first["after"])
            .collect();
        backend.answer = caption_lane(&gone);
        let page = on(&mut backend, true).expect("goes on by its start");
        assert_eq!(
            page["clips"][0]["id"], next,
            "the first caption starting later"
        );
        assert!(
            page["note"]
                .as_str()
                .is_some_and(|note| note.contains("no longer on lane t9")),
            "{page}"
        );
        let refused = on(&mut backend, false).expect_err("nothing to go on after");
        assert!(
            refused.message.contains("no longer on lane t9")
                && refused.message.contains("afterStart"),
            "{}",
            refused.message
        );

        // Every caption after the page's last is taken away, and that one
        // kept: the list is done.
        let ended: Vec<(u32, f64)> = cut
            .iter()
            .copied()
            .filter(|(id, _)| *id < 10 + listed as u32)
            .collect();
        backend.answer = caption_lane(&ended);
        let done = on(&mut backend, false).expect("an answer");
        assert_eq!(done["clips"], json!([]));
        assert!(
            done["note"]
                .as_str()
                .is_some_and(|note| note.contains("the list is done")),
            "{done}"
        );
        assert!(done.get("after").is_none() && done.get("nextId").is_none());
    }

    /// `lane` after a ripple that took the seconds `from` to `to` out of its
    /// time and the captions `gone` with them: a caption that began inside
    /// that span lands at `from`, and one after it moves back by its
    /// length, as the ripple of a delete moves the clips on its own lane
    /// and a ripple on the main lane moves the linked caption lanes.
    fn rippled(lane: &[(u32, f64)], (from, to): (f64, f64), gone: &[u32]) -> Vec<(u32, f64)> {
        lane.iter()
            .filter(|(id, _)| !gone.contains(id))
            .map(|&(id, start)| {
                let pulled = if start > from {
                    to.min(start) - from
                } else {
                    0.0
                };
                (id, start - pulled)
            })
            .collect()
    }

    /// The ids the pages of lane `t9` list going on from `page` to the
    /// end, each going on as the one before says: with its `nextId`, or
    /// with `next` false without it, as an agent leaving it out would.
    fn read_on(backend: &mut Recording, page: &Value, next: bool) -> Vec<String> {
        let (mut page, mut seen) = (page.clone(), Vec::new());
        while page.get("after").is_some() {
            let mut arguments = json!({ "path": "/p", "lane": "t9", "after": page["after"],
                                        "afterStart": page["afterStart"] });
            if next {
                arguments["nextId"] = page["nextId"].clone();
            }
            page = timeline_read(arguments, backend)
                .expect("the next page")
                .structured
                .expect("an object");
            let clips = page["clips"].as_array().expect("clips");
            seen.extend(
                clips
                    .iter()
                    .filter_map(|clip| clip["id"].as_str().map(str::to_owned)),
            );
        }
        seen
    }

    /// A ripple between pages that takes away the caption a page ended on
    /// pulls the captions after it back: onto where it began, as a ripple
    /// delete on its own lane does, or further, as a cut on the main lane
    /// does to a linked caption lane, the caption that began inside the cut
    /// landing where the cut begins. A caption moved from the page's end to
    /// the lane's end leaves those after it behind it. Each time the next
    /// page begins at `nextId`, the first caption the page before left out,
    /// wherever the lane has it now, and the pages go on to list every
    /// caption it did not. With `nextId` gone as well, the list goes on from
    /// the first caption starting no earlier than `afterStart` - one
    /// starting just there included - and says what that may miss.
    #[test]
    fn a_ripple_or_a_move_between_pages_skips_no_caption() {
        let lane: Vec<(u32, f64)> = (0..400)
            .map(|index| (index + 10, f64::from(index) * 0.4))
            .collect();
        let mut backend = Recording {
            asked: Vec::new(),
            answer: caption_lane(&lane),
        };
        let read = |backend: &mut Recording, arguments: Value| {
            timeline_read(arguments, backend).map(|outcome| outcome.structured.expect("an object"))
        };
        let first = read(&mut backend, json!({ "path": "/p", "lane": "t9" })).expect("a page");
        let listed = first["clips"].as_array().expect("clips").len();
        // The page's last caption, where it began, and the first it left out.
        let (end, began) = lane[listed - 1];
        let left = end + 1;
        assert_eq!(first["after"], json!(format!("c{end}")));
        assert_eq!(first["nextId"], json!(format!("c{left}")));
        // Every caption from the first left out on, and then `also`.
        let unlisted = |also: &[u32]| -> Vec<String> {
            (left..410)
                .chain(also.iter().copied())
                .map(|id| format!("c{id}"))
                .collect()
        };
        let by_time = json!({ "path": "/p", "lane": "t9", "after": first["after"],
                              "afterStart": first["afterStart"] });
        let may_miss = |page: &Value| {
            page["note"].as_str().is_some_and(|note| {
                note.contains("may be missed") && note.contains("from its first clip")
            })
        };

        // A ripple delete of the page's last caption pulls the next one onto
        // where it began.
        backend.answer = caption_lane(&rippled(&lane, (began, began + 0.4), &[end]));
        assert_eq!(read_on(&mut backend, &first, true), unlisted(&[]));
        assert_eq!(
            read_on(&mut backend, &first, false),
            unlisted(&[]),
            "by time, the one starting just there too"
        );

        // A cut on the main lane from a fifth of a second before it began
        // takes it away with the footage under it, and pulls the next one
        // back to where the cut begins, before it.
        backend.answer = caption_lane(&rippled(&lane, (began - 0.2, began + 0.6), &[end]));
        assert_eq!(read_on(&mut backend, &first, true), unlisted(&[]));
        let page = read(&mut backend, by_time.clone()).expect("a page by time");
        assert_eq!(
            page["clips"][0]["id"],
            json!(format!("c{}", left + 1)),
            "by time, the one pulled back before it is missed"
        );
        assert!(may_miss(&page), "and the note says so: {page}");

        // The page's last caption is moved to the lane's end.
        let moved: Vec<(u32, f64)> = lane
            .iter()
            .map(|&(id, start)| (id, if id == end { 160.0 } else { start }))
            .collect();
        backend.answer = caption_lane(&moved);
        assert_eq!(
            read_on(&mut backend, &first, true),
            unlisted(&[end]),
            "every caption it left out, and it again where it went"
        );

        // The page's last caption is deleted and the first it left out
        // dragged past the lane's end: the next page goes on by time from
        // where the deleted one began, not from where that one went, and
        // lists it again there.
        let dragged: Vec<(u32, f64)> = lane
            .iter()
            .filter(|&&(id, _)| id != end)
            .map(|&(id, start)| (id, if id == left { 170.0 } else { start }))
            .collect();
        backend.answer = caption_lane(&dragged);
        let mut skipped_by_drag: Vec<String> =
            ((left + 1)..410).map(|id| format!("c{id}")).collect();
        skipped_by_drag.push(format!("c{left}"));
        assert_eq!(
            read_on(&mut backend, &first, true),
            skipped_by_drag,
            "every caption after the page, then the one dragged to the end"
        );

        // A ripple delete of the page's last caption and the next one pulls
        // the one after them onto where the first began.
        backend.answer = caption_lane(&rippled(&lane, (began, began + 0.8), &[end, left]));
        let mut arguments = by_time;
        arguments["nextId"] = first["nextId"].clone();
        let page = read(&mut backend, arguments.clone()).expect("goes on by its start");
        assert_eq!(
            page["clips"][0]["id"],
            json!(format!("c{}", left + 1)),
            "the first caption starting just where the page's last began"
        );
        let gone = format!("c{end} is no longer on lane t9, nor is clip c{left}");
        assert!(
            page["note"]
                .as_str()
                .is_some_and(|note| note.contains(&gone) && note.contains("at or after")),
            "{page}"
        );
        assert!(may_miss(&page), "{page}");
        if let Some(fields) = arguments.as_object_mut() {
            fields.remove("afterStart");
        }
        let refused = read(&mut backend, arguments.clone()).expect_err("nothing to go on from");
        assert!(
            [
                format!("clip c{end} "),
                format!("clip c{left},"),
                "afterStart".to_owned()
            ]
            .iter()
            .all(|word| refused.message.contains(word)),
            "{}",
            refused.message
        );

        // Both are taken away and every caption after them too: the list is
        // done, as far as it can tell.
        backend.answer = caption_lane(&lane[..listed - 1]);
        arguments["afterStart"] = first["afterStart"].clone();
        let done = read(&mut backend, arguments).expect("an answer");
        assert_eq!(done["clips"], json!([]));
        assert!(
            done["note"]
                .as_str()
                .is_some_and(|note| note.contains("the list is done")),
            "{done}"
        );
        assert!(may_miss(&done), "{done}");
    }

    /// A hearing still going when the wait runs out says how to take it up
    /// again; taking it up by its job begins no second one; and one that
    /// failed says why.
    #[test]
    fn a_hearing_outlasting_the_wait_is_taken_up_again_by_its_job() {
        let cancelled = AtomicBool::new(false);
        let mut backend = Recording {
            asked: Vec::new(),
            answer: json!({ "job": "j3", "state": "running", "stage": "hearing", "fraction": 0.25 }),
        };
        let outcome = transcribe(
            json!({ "path": "/p", "clipId": "c1", "job": "j3", "timeoutSeconds": 0 }),
            &mut backend,
            &cancelled,
            None,
        )
        .expect("answers");
        let still = outcome.structured.expect("an object");
        assert_eq!(still["state"], "running");
        assert!(
            still["note"]
                .as_str()
                .is_some_and(|note| note.contains("\"job\": \"j3\"")),
            "{still}"
        );
        assert!(
            backend
                .asked
                .iter()
                .all(|asked| matches!(asked, Request::ExportStatus { job } if job == "j3")),
            "{:?}",
            backend.asked
        );

        backend.answer = json!({ "job": "j3", "state": "failed",
                                 "error": { "code": "failed", "message": "the model would not load" } });
        let Err(failed) = transcribe(
            json!({ "path": "/p", "clipId": "c1", "job": "j3" }),
            &mut backend,
            &cancelled,
            None,
        ) else {
            panic!("a failed hearing answered as heard");
        };
        assert_eq!(failed.message, "the model would not load");
    }

    /// A backend that answers a reading as the API would: its start, then
    /// the statuses it is given, in order, the last for ever. Keeps the
    /// methods it was asked.
    struct Reader {
        start: Result<Value, ApiError>,
        statuses: std::collections::VecDeque<Value>,
        asked: Vec<String>,
    }

    impl Reader {
        fn new(start: Result<Value, ApiError>, statuses: &[Value]) -> Reader {
            Reader {
                start,
                statuses: statuses.iter().cloned().collect(),
                asked: Vec::new(),
            }
        }
    }

    impl Backend for Reader {
        fn call(&mut self, request: Request) -> Result<Value, ApiError> {
            let written = serde_json::to_value(&request).expect("writes");
            let method = written["method"].as_str().unwrap_or_default().to_owned();
            self.asked.push(method.clone());
            match method.as_str() {
                "speech.readTitles" | "speech.narrate" => self.start.clone(),
                "export.status" => Ok(if self.statuses.len() > 1 {
                    self.statuses.pop_front()
                } else {
                    self.statuses.front().cloned()
                }
                .expect("a status")),
                "project.get" => Ok(json!({
                    "project": {
                        "activeTimelineId": "tl1",
                        "timelines": [{
                            "id": "tl1",
                            "tracks": [{ "id": "t1" }],
                            "clips": [{ "id": "c9", "kind": "audio", "trackId": "t1", "start": 1.0, "duration": 1.4 }],
                        }],
                    },
                    "settings": { "name": "Cut" },
                })),
                _ => Ok(json!({})),
            }
        }

        fn describe(&self) -> Value {
            json!({ "mode": "test" })
        }
    }

    fn started() -> Result<Value, ApiError> {
        Ok(json!({ "job": "j1", "path": "/tmp/Cut", "output": "" }))
    }

    #[test]
    fn a_reading_is_waited_on_and_returns_the_project_with_each_read() {
        let read = json!({ "clipId": "c1", "start": 1.0, "duration": 1.4, "rate": 1.2, "overflow": 0.0, "file": "/tmp/Cut/audio/speech.wav", "model": "vits-piper-vi_VN-vais1000-medium-int8" });
        let mut backend = Reader::new(
            started(),
            &[
                json!({ "state": "running", "stage": "reading", "fraction": 0.5 }),
                json!({ "state": "done", "fraction": 1.0, "reads": [read] }),
            ],
        );
        let seen = std::cell::RefCell::new(Vec::new());
        let report = |progress: f64, _: f64, _: String| seen.borrow_mut().push(progress);
        let cancelled = AtomicBool::new(false);
        let outcome = voice(
            "speech.readTitles",
            json!({ "path": "/tmp/Cut", "clipIds": ["c1"] }),
            &mut backend,
            &cancelled,
            Some(&report),
        )
        .unwrap_or_else(|error| panic!("{error}"));
        assert!(!outcome.is_error);
        let structured = outcome.structured.expect("an object");
        assert_eq!(structured["reads"], json!([read]));
        // Which voice read it, for the assistant to tell the person.
        assert_eq!(
            structured["reads"][0]["model"],
            "vits-piper-vi_VN-vais1000-medium-int8"
        );
        assert_eq!(structured["timeline"]["clips"][0]["id"], "c9");
        assert_eq!(*seen.borrow(), [50.0, 100.0]);
        assert_eq!(
            backend.asked,
            [
                "speech.readTitles",
                "export.status",
                "export.status",
                "project.get"
            ]
        );
    }

    #[test]
    fn a_reading_refused_or_failed_comes_back_as_its_error() {
        let cancelled = AtomicBool::new(false);
        let script = json!({ "path": "/tmp/Cut", "text": "Xin chào", "start": 0.0 });
        let mut refused = Reader::new(
            Err(ApiError::failed("no Vietnamese voice is installed")),
            &[],
        );
        let error = voice(
            "speech.narrate",
            script.clone(),
            &mut refused,
            &cancelled,
            None,
        )
        .err()
        .expect("refused");
        assert!(error.message.contains("no Vietnamese voice"), "{error}");
        assert_eq!(refused.asked, ["speech.narrate"], "nothing waited on");

        let mut failed = Reader::new(
            started(),
            &[
                json!({ "state": "failed", "error": { "code": "busy", "message": "the window is busy" } }),
            ],
        );
        let error = voice("speech.narrate", script, &mut failed, &cancelled, None)
            .err()
            .expect("failed");
        assert_eq!(
            (error.code, error.message.as_str()),
            (ErrorCode::Busy, "the window is busy")
        );
    }

    #[test]
    fn a_cancelled_call_stops_the_reading() {
        let mut backend = Reader::new(started(), &[json!({ "state": "running", "fraction": 0.2 })]);
        let cancelled = AtomicBool::new(true);
        let error = voice(
            "speech.readTitles",
            json!({ "path": "/tmp/Cut", "trackId": "t3" }),
            &mut backend,
            &cancelled,
            None,
        )
        .err()
        .expect("stopped");
        assert_eq!(error.code, ErrorCode::Cancelled);
        assert_eq!(
            backend.asked,
            ["speech.readTitles", "export.status", "speech.cancel"]
        );
    }

    #[test]
    fn a_wrong_argument_is_refused_by_the_schema_and_by_the_type_alike() {
        let toolbox = Toolbox::new();
        let (_, schema) = toolbox.find("clip_speed").expect("a tool");
        let wrong = json!({ "path": "/p", "clipId": "c1", "speed": "fast" });
        assert!(check(schema, &wrong, schema, "clip_speed").is_err());
        let error = edit("setClipSpeed", wrong).expect_err("refused");
        assert_eq!(error.code, ErrorCode::Invalid);
        let missing = request("project.open", json!({}));
        assert!(missing.expect_err("refused").message.contains("path"));
        // A caption with no end is refused by the type; one ending before
        // it starts, by the API (`captions.add`).
        assert!(
            request(
                "captions.add",
                json!({ "path": "/p", "captions": [{ "start": 2, "text": "x" }] })
            )
            .is_err()
        );
    }
}
