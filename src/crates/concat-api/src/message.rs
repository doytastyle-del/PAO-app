// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! What crosses the API boundary: a [`Request`] in, a [`Response`] out,
//! and [`Event`]s along the way.
//!
//! All three are serde types with a fixed JSON shape, and that shape is the
//! contract: a transport is free to carry it over stdin, a socket or a
//! function call, but never to reinterpret it. Requests are tagged by
//! `method`, events by `event`, and a response is `{"result": ...}` or
//! `{"error": {"code": ..., "message": ...}}`. Fields are camelCase,
//! matching the document and the command layer, so a caller learns one
//! spelling. On a line or a socket the three travel inside the JSON-RPC 2.0
//! envelope [`crate::rpc`] describes, which adds an id to tie a response to
//! its request and nothing else.
//!
//! A method that takes longer than a caller should wait - an export - is a
//! job: the response names it at once, and everything that happens to it
//! comes back as [`Event`]s carrying that name, ending in `export.done` or
//! `export.failed`. A refusal is an [`ApiError`]: a [`ErrorCode`] a program
//! can branch on and the sentence a person would be shown.
//!
//! The edit vocabulary is not redefined here. [`Request::EditApply`] carries
//! a `concat_project` [`Command`] as it is, so every operation the window
//! can perform is one an API caller can perform, with the same clamps and
//! the same refusals, and a new command needs nothing added here.

use concat_host::export::Progress;
use concat_host::media::MediaSummary;
use concat_host::session::EditorView;
use concat_host::templates::TemplateInfo;
use concat_host::{AppDirs, ProjectInfo};
use concat_project::Command;
use concat_project::model::VideoSettings;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The version of this contract. Bumped when a method's shape changes in a
/// way a caller written against the previous one would misread; adding a
/// method or an optional field does not bump it.
pub const API_VERSION: &str = "0.2";

/// What a caller asks for. One variant per method, named `area.verb`.
///
/// Every method that touches a project names it by its folder, the same
/// path [`Request::ProjectOpen`] took; the API keeps one session per folder
/// and a method on a folder that is not open is an error, not a silent
/// open, so a caller always knows what it is editing.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(tag = "method", rename_all_fields = "camelCase")]
pub enum Request {
    /// The API's version, the build behind it, and what that build
    /// serves. The one method to call first: its reply's `capabilities`
    /// names the transports and optional features this server has, so a
    /// caller knows what to ask for before it asks.
    #[serde(rename = "version")]
    Version,

    /// Creates a project folder under `location`, named `name`, and opens
    /// it. Refuses a folder that already holds a project.
    #[serde(rename = "project.create")]
    ProjectCreate {
        /// The directory the project folder is made in.
        location: String,
        /// The project's name; the folder is named after it.
        name: String,
        /// Frame and rate; 1080p at 30 when absent.
        #[serde(default)]
        video: Option<VideoSettings>,
    },
    /// Opens a project folder. Opening one already open returns its state
    /// as it stands, edits and all.
    #[serde(rename = "project.open")]
    ProjectOpen {
        /// The project folder.
        path: String,
    },
    /// Closes an open project, saving first when asked. Unsaved edits are
    /// dropped otherwise.
    #[serde(rename = "project.close")]
    ProjectClose {
        /// The project folder.
        path: String,
        /// Whether to write the document before closing.
        #[serde(default)]
        save: bool,
    },
    /// The projects this machine opened most recently, newest first.
    #[serde(rename = "project.list")]
    ProjectList,
    /// The state of an open project.
    #[serde(rename = "project.get")]
    ProjectGet {
        /// The project folder.
        path: String,
    },
    /// The document exactly as a save would write it.
    #[serde(rename = "project.document")]
    ProjectDocument {
        /// The project folder.
        path: String,
    },
    /// Writes the document to the project folder.
    #[serde(rename = "project.save")]
    ProjectSave {
        /// The project folder.
        path: String,
        /// A new name for the project, when renaming.
        #[serde(default)]
        name: Option<String>,
    },
    /// Sets the active timeline's frame and rate, as an undoable edit.
    #[serde(rename = "project.setVideo")]
    ProjectSetVideo {
        /// The project folder.
        path: String,
        /// The frame and rate.
        video: VideoSettings,
    },

    /// Applies one edit command. The command's own notes say what each
    /// does; a refusal comes back as the sentence the window would show.
    #[serde(rename = "edit.apply")]
    EditApply {
        /// The project folder.
        path: String,
        /// The edit. Boxed because a command is the largest thing a
        /// request carries; the JSON is the command as it is.
        command: Box<Command>,
    },
    /// Steps the history back one edit.
    #[serde(rename = "edit.undo")]
    EditUndo {
        /// The project folder.
        path: String,
    },
    /// Steps the history forward one edit.
    #[serde(rename = "edit.redo")]
    EditRedo {
        /// The project folder.
        path: String,
    },

    /// Reports what is inside a media file without touching any project.
    #[serde(rename = "media.probe")]
    MediaProbe {
        /// The file.
        path: String,
    },
    /// Probes a file and adds it to a project's bin: what dropping a file
    /// on the window does. A path already in the bin is a no-op.
    #[serde(rename = "media.import")]
    MediaImport {
        /// The project folder.
        path: String,
        /// The file to import.
        file: String,
    },

    /// Every effect package the build knows, with its parameters, so a
    /// caller can build a valid chain without reading a manifest.
    #[serde(rename = "catalogue.list")]
    CatalogueList {
        /// Restrict to one kind: "effect", "filter", "audio", "transition"
        /// or "generator".
        #[serde(default)]
        kind: Option<String>,
    },

    /// The template library: the templates that ship with the app, marked
    /// built-in, then the ones the user saved.
    #[serde(rename = "template.list")]
    TemplateList,
    /// Makes a project from a template with every slot filled, and opens
    /// it. Every slot must be filled; a set that leaves one empty makes
    /// nothing.
    #[serde(rename = "template.instantiate")]
    TemplateInstantiate {
        /// The template, as `template.list` gives its `path`: a bundle
        /// folder, or a built-in template's id (`pao.template-...`).
        template: String,
        /// The directory the project folder is made in.
        location: String,
        /// The project's name.
        name: String,
        /// The file for each slot.
        fills: Vec<Fill>,
    },
    /// Packs an open project into a new template bundle.
    #[serde(rename = "template.save")]
    TemplateSave {
        /// The project folder.
        path: String,
        /// The template's name.
        name: String,
    },

    /// Renders an open project's active timeline to a file, exactly as
    /// the window's Export does: cutouts analysed, stabilized clips'
    /// camera shake measured, titles painted, then the
    /// frame loop and the mix. Returns at once with the job's name; the
    /// render runs on its own thread and reports through [`Event`]s, ending
    /// in [`Event::ExportDone`] or [`Event::ExportFailed`]. One export runs
    /// at a time; a second is refused as [`ErrorCode::Busy`].
    #[serde(rename = "export.run")]
    ExportRun {
        /// The project folder.
        path: String,
        /// How to render it.
        #[serde(flatten)]
        spec: ExportSpec,
    },
    /// Stops a running export at its next frame. The job then ends with
    /// [`Event::ExportFailed`] carrying [`ErrorCode::Cancelled`]. A reading
    /// is stopped as [`Request::SpeechCancel`] stops it.
    #[serde(rename = "export.cancel")]
    ExportCancel {
        /// The job [`Started`] named.
        job: String,
    },
    /// How a job stands: running and how far along, or how it ended. The
    /// same news the events carry, for a caller that was not listening
    /// when it came; the last few finished jobs are remembered.
    #[serde(rename = "export.status")]
    ExportStatus {
        /// The job [`Started`] named.
        job: String,
    },
    /// Hears what is said in one clip, with a speech model that is
    /// installed, as a job: [`Event::CaptionsProgress`] as it goes, ending
    /// in [`Event::CaptionsDone`] with what was heard or
    /// [`Event::CaptionsFailed`]. Nothing is placed yet:
    /// [`Request::CaptionsPlace`] does that, so the words can be read and
    /// corrected first. One transcription runs at a time.
    #[serde(rename = "captions.transcribe")]
    CaptionsTranscribe {
        /// The project folder.
        path: String,
        /// The clip whose sound is heard: a video or a sound clip.
        clip_id: String,
        /// The speech model's id, as the models list names it. When
        /// absent: the one the window's Settings chose while it is
        /// installed and hears the language, else the most accurate
        /// installed model that does.
        #[serde(default)]
        model: Option<String>,
        /// The language spoken, as a code ("vi", "en", "pt"); "auto" is
        /// found by ear. When absent: the window's - Vietnamese in a
        /// Vietnamese window, else the one its Captions sheet would ask
        /// for - or found by ear. An English-only model ignores it.
        #[serde(default)]
        language: Option<String>,
    },
    /// Puts heard words on the timeline as captions over their clip, each
    /// a title where it was said: one undo step.
    #[serde(rename = "captions.place")]
    CaptionsPlace {
        /// The project folder.
        path: String,
        /// The clip the words were heard in.
        clip_id: String,
        /// What was heard, as [`Event::CaptionsDone`] gave it or corrected.
        segments: Vec<CaptionSegment>,
        /// "top", "middle" or "bottom". When absent: where the window's
        /// Captions sheet places them, else bottom.
        #[serde(default)]
        placement: Option<String>,
        /// "small", "medium" or "large". When absent: the size the window's
        /// Captions sheet gives them, else medium.
        #[serde(default)]
        size: Option<String>,
        /// How much each caption holds: "line" a whole stretch as it was
        /// said, "short" runs of at most four words as short videos
        /// caption speech, or "word" one word at a time; when absent, what
        /// the window's Captions sheet has, else short.
        #[serde(default)]
        length: Option<String>,
        /// What each caption does with its words as they are said, keyed
        /// to each word's time: "none", "highlight" (the word being said
        /// in a colour of its own), "karaoke" (every word said so far),
        /// "box" (a box of colour behind the word being said) or "reveal"
        /// (the words come in as they are said); when absent, what the
        /// window's Captions sheet has, else none.
        #[serde(default)]
        word_effect: Option<String>,
        /// Whether each caption's sales words and prices ("giảm giá",
        /// "freeship", "mua ngay", "199k", "50%") are picked out in a
        /// colour its look suits, as sellers caption their videos; when
        /// absent, the window's Captions sheet's switch, else off.
        #[serde(default)]
        keywords: Option<bool>,
    },
    /// Puts captions written out whole on the timeline, each a title from
    /// its start to its end, on a caption lane of their own: one undo
    /// step. In the look, place and size the window's Captions sheet has
    /// chosen, with its word effect and its switch for sales words, unless
    /// the request says.
    #[serde(rename = "captions.add")]
    CaptionsAdd {
        /// The project folder.
        path: String,
        /// The captions, each shown from its start to its end.
        captions: Vec<WrittenCaption>,
        /// The look every caption shares, as a title's style, at its own
        /// size; only the fields that differ from the default are needed.
        /// Each caption's words are its own, and some words' looks
        /// (`runs`) are not used. When absent: the look the window's
        /// Captions sheet has chosen, at the size it gives captions, else
        /// Hanken Grotesk at weight 600, 0.05 of the frame high.
        #[serde(default)]
        style: Option<concat_project::model::TextStyle>,
        /// Where they sit, as a fraction of frame height from the centre,
        /// positive down, from -3 to 3: 0.35 is near the bottom, 0 the
        /// middle, -0.35 the top. When absent: where the window's Captions
        /// sheet places them, else near the bottom.
        #[serde(default)]
        offset_y: Option<f64>,
        /// What each caption does with its words over its time, each
        /// word's moment shared out by its length: "none", "highlight",
        /// "karaoke", "box" or "reveal", as [`Request::CaptionsPlace`]
        /// has them; when absent, what the window's Captions sheet has,
        /// else none.
        #[serde(default)]
        word_effect: Option<String>,
        /// Whether each caption's sales words and prices are picked out in
        /// a colour its look suits; when absent, the window's Captions
        /// sheet's switch, else off.
        #[serde(default)]
        keywords: Option<bool>,
    },
    /// Stops the transcription, running or still waiting its turn. Its job
    /// then ends with [`Event::CaptionsFailed`] carrying
    /// [`ErrorCode::Cancelled`].
    #[serde(rename = "captions.cancel")]
    CaptionsCancel {
        /// The job [`Started`] named.
        job: String,
    },
    /// A strip of `count` pictures from a video file, side by side at
    /// `height` pixels, evenly across `from`..`to` seconds of it (the whole
    /// file when absent): what a clip's body on a timeline is tiled with.
    /// A tile that will not decode takes its nearest neighbour's picture.
    #[serde(rename = "media.filmstrip")]
    MediaFilmstrip {
        /// The video file.
        file: String,
        /// Seconds into it where the strip starts; 0 when absent.
        #[serde(default)]
        from: Option<f64>,
        /// Seconds into it where the strip ends; its end when absent.
        #[serde(default)]
        to: Option<f64>,
        /// How many pictures, 1 to 60.
        count: u32,
        /// Their height in pixels, 16 to 240.
        height: u32,
    },
    /// The loudness outline of a file's sound: the lowest and highest
    /// sample in each slice of it, `per_second` slices a second, what a
    /// waveform is drawn from. Cached in the project's folder when `path`
    /// names an open project.
    #[serde(rename = "media.peaks")]
    MediaPeaks {
        /// The open project whose cache keeps the outline, if any.
        #[serde(default)]
        path: Option<String>,
        /// The file.
        file: String,
        /// Which of its sound streams, by index; the first when absent.
        #[serde(default)]
        stream: Option<u32>,
        /// Slices a second, 1 to the file's own resolution; 20 when absent.
        #[serde(default)]
        per_second: Option<f32>,
    },
    /// The project's cover as a PNG: the picture `edit.apply` `setCover`
    /// chose, the frame it names, or with none a frame early in the edit.
    /// What a projects screen's card and a phone's cover square show.
    #[serde(rename = "project.cover")]
    ProjectCover {
        /// The project folder.
        path: String,
        /// The file to write.
        output: String,
        /// Picture width; the timeline's when absent.
        #[serde(default)]
        width: Option<u32>,
        /// Picture height; the timeline's when absent.
        #[serde(default)]
        height: Option<u32>,
    },
    /// Where each title and shape is drawn, as the painter measured it:
    /// what a transform box is drawn from, so it sits on the words rather
    /// than on a guess at them. Sizes are before the clip's own scale.
    #[serde(rename = "clips.bounds")]
    ClipsBounds {
        /// The project folder.
        path: String,
    },
    /// The Stickers page: every figure card, in order, each with the look
    /// it places. A caller lays one with `edit.apply` `addShapeClip`, the
    /// card's `style` as the command's, so it lands as the window's would.
    #[serde(rename = "shapes.list")]
    ShapesList,
    /// The sounds the app carries, the Audio page's built-in shelf, then
    /// the Music library's tracks: each one's id, name, category and
    /// length, every one free of rights (CC0). The built-in sounds are
    /// none where the app carries none, as on a phone.
    #[serde(rename = "sounds.list")]
    SoundsList,
    /// Puts one of the sounds the app carries, or a Music library track,
    /// on the timeline at `start`, on the first lane with room, as the
    /// Audio page's plus does: its file - a track downloaded first, the
    /// first time - copied into the project's `audio` folder and brought
    /// into the bin (once - the same sound placed again reuses the bin's),
    /// the bin item and the clip one undo step.
    #[serde(rename = "sounds.place")]
    SoundsPlace {
        /// The project folder.
        path: String,
        /// The sound's `id`, as [`Request::SoundsList`] names it. Not
        /// `id`, which a bare request (no envelope) takes as its own.
        sound_id: String,
        /// Where it starts, in seconds on the timeline.
        start: f64,
    },
    /// Every speech model on offer, for hearing (captions) and for reading
    /// aloud (speech), whether each is downloaded, and the voices.
    #[serde(rename = "models.list")]
    ModelsList,
    /// Downloads one model, as a job: [`Event::ModelsProgress`] as the
    /// bytes come, ending in [`Event::ModelsDone`] or
    /// [`Event::ModelsFailed`]. One download of each kind runs at a time.
    #[serde(rename = "models.download")]
    ModelsDownload {
        /// "transcriber" (captions) or "speech".
        kind: String,
        /// The model's id, as [`Request::ModelsList`] names it.
        id: String,
    },
    /// Removes a downloaded model, unless it is in use.
    #[serde(rename = "models.delete")]
    ModelsDelete {
        /// "transcriber" or "speech".
        kind: String,
        /// The model's id.
        id: String,
    },
    /// Reads text aloud into a sound file in the project's folder, as a
    /// job: [`Event::SpeechProgress`] as it goes, ending in
    /// [`Event::SpeechDone`] with the file, or [`Event::SpeechFailed`].
    /// Nothing is placed: import the file and put it on the timeline.
    #[serde(rename = "speech.speak")]
    SpeechSpeak {
        /// The project folder, where the file lands.
        path: String,
        /// What to say.
        text: String,
        /// The speech model's id.
        model: String,
        /// The voice's id, one the model's family reads with.
        voice: i32,
        /// Speaking rate, 1.0 the voice's own; 1.0 when absent.
        #[serde(default)]
        speed: Option<f32>,
    },
    /// Reads titles aloud where each starts, as a job, and places the reads
    /// as sound clips, their files in the bin, in one undo step:
    /// [`Event::SpeechProgress`] as the titles are read, ending in
    /// [`Event::SpeechPlaced`] or [`Event::SpeechFailed`]. A read longer
    /// than its title is read again faster, up to 1.3 times the pace, by a
    /// voice that honours a pace; what still runs over is said in seconds.
    /// Nothing lands until every title is read. A Vietnamese voice reads
    /// prices, percentages and phone numbers as they are said.
    #[serde(rename = "speech.readTitles")]
    SpeechReadTitles {
        /// The project folder.
        path: String,
        /// The titles to read, by clip id.
        #[serde(default)]
        clip_ids: Vec<String>,
        /// A lane whose every title is read as well: a caption lane, say.
        #[serde(default)]
        track_id: Option<String>,
        /// The speech model's id, as the models list names it. Absent, only
        /// a Vietnamese voice reads - Piper, else Mimic 3 - and with neither
        /// downloaded the reading is refused, saying what to download.
        #[serde(default)]
        model: Option<String>,
        /// The voice's id, one the model reads with; the model's own when
        /// absent. With no model named, a Vietnamese voice, which says its
        /// own.
        #[serde(default)]
        voice: Option<i32>,
        /// The pace, from 0.5 to 2, 1 being the voice's own; 1 when absent.
        /// The studio voice reads at its own.
        #[serde(default)]
        speed: Option<f32>,
    },
    /// Reads a script aloud and places it as a sound clip starting at
    /// `start`, its file in the bin, in one undo step, as a job:
    /// [`Event::SpeechProgress`] as it is read, ending in
    /// [`Event::SpeechPlaced`] or [`Event::SpeechFailed`]. Read once, at
    /// the pace asked for, however long it takes. A Vietnamese voice reads
    /// prices, percentages and phone numbers as they are said.
    #[serde(rename = "speech.narrate")]
    SpeechNarrate {
        /// The project folder.
        path: String,
        /// What to say.
        text: String,
        /// Where the voice starts, in seconds on the timeline.
        start: f64,
        /// The speech model's id, as the models list names it. Absent, only
        /// a Vietnamese voice reads - Piper, else Mimic 3 - and with neither
        /// downloaded the reading is refused, saying what to download.
        #[serde(default)]
        model: Option<String>,
        /// The voice's id, one the model reads with; the model's own when
        /// absent. With no model named, a Vietnamese voice, which says its
        /// own.
        #[serde(default)]
        voice: Option<i32>,
        /// The pace, from 0.5 to 2, 1 being the voice's own; 1 when absent.
        /// The studio voice reads at its own.
        #[serde(default)]
        speed: Option<f32>,
    },
    /// Stops the running reading. Its job then ends with
    /// [`Event::SpeechFailed`] carrying [`ErrorCode::Cancelled`] - unless
    /// it was already placing its voices, which land all the same, ending
    /// it with [`Event::SpeechPlaced`].
    #[serde(rename = "speech.cancel")]
    SpeechCancel {
        /// The job [`Started`] named.
        job: String,
    },

    /// Holds the picture a video or image clip shows at `time`: the clip
    /// is split there and the still laid between its halves, the rest of
    /// its lane moved on by the hold - one undo step. A video's frame is
    /// written into the project's cache first. In the reply's view, the
    /// hold is the clip on that lane that starts at `time`.
    #[serde(rename = "clips.freeze")]
    ClipsFreeze {
        /// The project folder.
        path: String,
        /// The video or image clip.
        clip_id: String,
        /// The timeline instant to hold, in seconds; strictly inside the
        /// clip.
        time: f64,
        /// How long the hold lasts, in seconds; 1 when absent.
        #[serde(default)]
        duration: Option<f64>,
    },
    /// Cuts the silences out of a video or sound clip - a take spoken to
    /// camera - one undo step: Silero hears where the clip's sound is
    /// speech, each stretch is kept with a little air either side, pauses
    /// shorter than `minSilence` stay in, and the clip becomes the pieces
    /// kept (`keepSpans`), closed up behind each cut unless `ripple` is
    /// false. A clip with no speech in it is left whole. Refused for a
    /// clip with no sound, one whose sound is detached, or one whose speed
    /// is a curve.
    #[serde(rename = "clips.cutSilences")]
    ClipsCutSilences {
        /// The project folder.
        path: String,
        /// The video or sound clip.
        clip_id: String,
        /// The shortest pause cut out, in seconds; 0.4 when absent.
        #[serde(default)]
        min_silence: Option<f64>,
        /// Air kept either side of each stretch of speech, in seconds;
        /// 0.1 when absent.
        #[serde(default)]
        pad: Option<f64>,
        /// Close the lane up behind each cut; true when absent.
        #[serde(default)]
        ripple: Option<bool>,
    },
    /// Ducks a sound clip - music under a voice - one undo step: Silero
    /// hears where the other clips playing with it (a voice-over, a video
    /// with its sound) speak, and the clip's volume dips to `level` under
    /// each stretch, down over `attack` seconds before it and back up over
    /// `release` after; stretches too close to come back up between are
    /// one dip. The dips replace the clip's volume keys and never go above
    /// its own volume; with no speech heard nothing changes. Refused for a
    /// clip that is not a sound clip, one already no louder than `level`,
    /// and one nothing with sound plays with.
    #[serde(rename = "clips.autoDuck")]
    ClipsAutoDuck {
        /// The project folder.
        path: String,
        /// The sound clip to duck.
        clip_id: String,
        /// The level under speech, a gain like the clip's volume (1 plays
        /// it as recorded); 0.25, about -12 dB, when absent.
        #[serde(default)]
        level: Option<f64>,
        /// Seconds the dip starts before each stretch of speech; 0.15 when
        /// absent.
        #[serde(default)]
        attack: Option<f64>,
        /// Seconds the level takes to come back up after one; 0.4 when
        /// absent.
        #[serde(default)]
        release: Option<f64>,
    },
    /// Reframes a video clip filmed wider than the frame - a 16:9 take on a
    /// 9:16 timeline - to follow the person in it, one undo step: the
    /// built-in person model finds them five times a second, the clip is
    /// enlarged to fill the frame's height when it does not already, and
    /// keys on its horizontal offset keep them in the middle as far as the
    /// clip reaches without its edges showing, gliding rather than jumping
    /// and holding still while no one is in view. The keys replace the
    /// clip's offsetX keys. Refused for a clip that is not a video, one no
    /// wider than the frame, one that is rotated or has keys on its scale,
    /// offsetY, rotation or stretch, and one with no person found in it.
    #[serde(rename = "clips.reframe")]
    ClipsReframe {
        /// The project folder.
        path: String,
        /// The video clip.
        clip_id: String,
    },
    /// Points a clip at another file, probed the way an import is: the
    /// clip keeps its place, length, effects and look, and shows the new
    /// file from the same in-point (or from its start, when the new file is
    /// shorter than that) - one undo step.
    #[serde(rename = "clips.replace")]
    ClipsReplace {
        /// The project folder.
        path: String,
        /// The clip.
        clip_id: String,
        /// The new file.
        file: String,
    },
    /// Writes the span a video or sound clip shows of its file backwards,
    /// into the project's cache, as a job: [`Event::ReverseProgress`] as it
    /// goes, ending in [`Event::ReverseDone`] or [`Event::ReverseFailed`].
    /// The clip is not touched yet: [`Request::ClipsUseReversed`] points it
    /// at the copy. The file imported is never changed, and a span written
    /// before is found again rather than written twice. One reverse runs
    /// at a time.
    #[serde(rename = "clips.reverse")]
    ClipsReverse {
        /// The project folder.
        path: String,
        /// The video or sound clip.
        clip_id: String,
    },
    /// Points a clip at the reversed copy [`Event::ReverseDone`] named, its
    /// in-point at the copy's start: one undo step. Refused when the clip
    /// has moved on its file since the reverse began - the copy then covers
    /// a span the clip no longer shows, and the reverse is asked again.
    #[serde(rename = "clips.useReversed")]
    ClipsUseReversed {
        /// The project folder.
        path: String,
        /// The clip the reverse was asked for.
        clip_id: String,
        /// The copy, as [`Event::ReverseDone`] gave it.
        file: String,
        /// The in-point the copy was written from, as the event gave it.
        source_start: f64,
        /// The seconds of file the copy covers, as the event gave it.
        covered: f64,
    },
    /// Stops the running reverse. Its job then ends with
    /// [`Event::ReverseFailed`] carrying [`ErrorCode::Cancelled`].
    #[serde(rename = "reverse.cancel")]
    ReverseCancel {
        /// The job [`Started`] named.
        job: String,
    },

    /// Composites the true frame at one instant. Written as a PNG to
    /// `output` when there is one, and handed back inline as a
    /// [`Picture`] otherwise, for a caller on the far side of a socket.
    #[serde(rename = "preview.frame")]
    PreviewFrame {
        /// The project folder.
        path: String,
        /// The timeline instant, in seconds.
        time: f64,
        /// The file to write; absent means the picture comes back inline.
        #[serde(default)]
        output: Option<String>,
        /// Frame width; the timeline's when absent.
        #[serde(default)]
        width: Option<u32>,
        /// Frame height; the timeline's when absent.
        #[serde(default)]
        height: Option<u32>,
    },
}

/// One template slot and the file that takes it.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fill {
    /// The placeholder's media id in the template.
    pub media_id: String,
    /// The file to put there; probed on the way in.
    pub file: String,
}

/// How an export is rendered. Everything but the output is optional and
/// defaults to what the window's sheet defaults to.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportSpec {
    /// The file to write.
    pub output: String,
    /// Constant rate factor; lower is better and bigger. 20 when absent.
    #[serde(default)]
    pub crf: Option<u8>,
    /// The x264 preset name. "medium" when absent.
    #[serde(default)]
    pub preset: Option<String>,
    /// Output width; the timeline's when absent.
    #[serde(default)]
    pub width: Option<u32>,
    /// Output height; the timeline's when absent.
    #[serde(default)]
    pub height: Option<u32>,
    /// Frame rate numerator; the timeline's when absent.
    #[serde(default)]
    pub rate_num: Option<i64>,
    /// Frame rate denominator; the timeline's when absent.
    #[serde(default)]
    pub rate_den: Option<i64>,
    /// "h264", "hevc" or "av1". H.264 when absent - HEVC for an HDR file,
    /// which H.264 does not carry.
    #[serde(default)]
    pub codec: Option<String>,
    /// Ten bits a channel. Eight when absent.
    #[serde(default)]
    pub ten_bit: Option<bool>,
    /// "limited" (16-235, what every player and YouTube expect) or "full"
    /// (0-255, for screen content bound for a PC player that reads the
    /// tag). Limited when absent.
    // https://github.com/jub0t/Concat/issues/103
    #[serde(default)]
    pub color_range: Option<String>,
    /// For an HDR timeline: written as HDR, its own HLG or PQ in ten bits
    /// (true, the default), or tone-mapped to SDR (false). Nothing for an
    /// SDR timeline.
    #[serde(default)]
    pub hdr: Option<bool>,
}

/// What a request hands back. Serialised as the payload alone: the variant
/// is implied by the method, so a caller that sent `project.get` reads an
/// editor view and nothing wraps it.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Serialize)]
#[serde(untagged)]
pub enum Reply {
    /// [`Request::Version`].
    Version(VersionInfo),
    /// The project after a change, or as it stands.
    View(Box<EditorView>),
    /// [`Request::ProjectList`].
    Projects(Vec<ProjectInfo>),
    /// [`Request::ProjectDocument`].
    Document(Value),
    /// [`Request::MediaProbe`].
    Media(MediaSummary),
    /// [`Request::CatalogueList`].
    Packages(Vec<PackageInfo>),
    /// [`Request::TemplateList`].
    Templates(Vec<TemplateInfo>),
    /// [`Request::TemplateSave`].
    Template(TemplateInfo),
    /// [`Request::ExportRun`]: the job that is now running.
    Started(Started),
    /// [`Request::ExportStatus`].
    Job(JobStatus),
    /// [`Request::PreviewFrame`] with an output: the file written.
    Written(Written),
    /// [`Request::PreviewFrame`] without one: the picture itself.
    Picture(Picture),
    /// Methods with nothing to say beyond having worked.
    Done(Done),
    /// [`Request::ModelsList`].
    Models(ModelsInfo),
    /// [`Request::ShapesList`].
    Shapes(Vec<ShapeCard>),
    /// [`Request::SoundsList`].
    Sounds(Vec<SoundInfo>),
    /// [`Request::ClipsBounds`].
    Bounds(Vec<ClipBounds>),
    /// [`Request::MediaPeaks`].
    Peaks(PeaksInfo),
}

/// One title's or shape's painted block, in fractions of the frame, before
/// the clip's scale, stretch and turn - the caller applies its placement,
/// keyed or live, as the compositor does.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipBounds {
    /// The text or shape clip.
    pub clip_id: String,
    /// The block's width, a fraction of the frame's width.
    pub width: f64,
    /// The block's height, a fraction of the frame's height.
    pub height: f64,
    /// Where the block's centre sits from the clip's position, a fraction
    /// of the frame's width: zero for a centred title, half a block for
    /// one aligned left. It scales and turns with the clip.
    pub offset_x: f64,
    /// The same down the frame, a fraction of its height.
    pub offset_y: f64,
}

/// One of the sounds the app carries, or a Music library track.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SoundInfo {
    /// What [`Request::SoundsPlace`] names it by; stable.
    pub id: String,
    /// What the Audio page's card says: a built-in sound's in Vietnamese,
    /// a track's own title.
    pub name: String,
    /// A built-in sound's: one of Whoosh, Impact, Riser, Pop, Ding, Fun,
    /// Ambience and Music. A Music library track's mood: Upbeat, Playful,
    /// Electronic or Groove - instrumental, without words.
    pub category: String,
    /// Seconds.
    pub duration: f64,
}

/// One card on the Stickers page.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShapeCard {
    /// The card's id, stable: what `ShapeStyle` names as a preset.
    pub id: String,
    /// The look the card places, for `addShapeClip`'s `style`.
    pub style: concat_project::model::ShapeStyle,
}

/// A sound's loudness outline: one slice each `1 / per_second` seconds.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeaksInfo {
    /// The lowest sample in each slice, in -1..0.
    pub min: Vec<f32>,
    /// The highest sample in each slice, in 0..1.
    pub max: Vec<f32>,
    /// Slices a second.
    pub per_second: f32,
}

/// The speech models and voices on offer.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelsInfo {
    /// Models that hear speech, for captions.
    pub transcribers: Vec<ModelInfo>,
    /// Models that read text aloud.
    pub speech: Vec<ModelInfo>,
    /// The voices the speech models read with.
    pub voices: Vec<VoiceItem>,
}

/// One speech model.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    /// The id to download, delete and run it by.
    pub id: String,
    /// Its name, for a person.
    pub label: String,
    /// One line on what it trades away.
    pub blurb: String,
    /// The family of voices it reads with: "chatterbox", "system", "vits"
    /// (the Vietnamese voices, each with one voice of its own) or
    /// "orpheus" (Orpheus Mongolian, Bataa, on this machine) or
    /// "elevenlabs" (ElevenLabs' Mongolian voices, online with the
    /// person's API key); empty for a transcriber.
    pub family: String,
    /// Whether it understands English alone (transcribers).
    pub english_only: bool,
    /// About how much it downloads, in bytes.
    pub size_bytes: u64,
    /// Whether it is on this machine and ready.
    pub downloaded: bool,
}

/// One voice a speech model reads with.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceItem {
    /// The id [`Request::SpeechSpeak`] takes.
    pub id: i32,
    /// Its name.
    pub name: String,
    /// The family of models that read with it.
    pub family: String,
}

/// The build and the contract it speaks.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionInfo {
    /// [`API_VERSION`].
    pub api_version: String,
    /// The build's version.
    pub concat: String,
    /// Where this machine keeps recents, templates and models.
    pub dirs: Dirs,
    /// What this build serves, as names a caller tests for membership:
    /// what the API itself provides in every build, `events`, and what
    /// only some builds do, `gpu` when frames composite on one; then what
    /// the transport around it adds, `json-rpc`, `unix-socket` and `grpc`
    /// for each of the socket transports listening; `project.live` from a
    /// window that can lend the project it has open, when its Automation
    /// page lets scripts edit it; and `project.liveOnly` from a server
    /// that edits that project and nothing else. A name absent from
    /// the list is not served, whatever the build; a name added later is
    /// not a version bump, so a caller ignores names it does not know.
    pub capabilities: Vec<String>,
}

/// The app's directories, as paths.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Dirs {
    /// Small state: recents, settings, the template library.
    pub config: String,
    /// Large state: downloaded models, painted titles.
    pub data: String,
}

impl From<&AppDirs> for Dirs {
    fn from(dirs: &AppDirs) -> Self {
        Dirs {
            config: dirs.config.to_string_lossy().into_owned(),
            data: dirs.data.to_string_lossy().into_owned(),
        }
    }
}

/// A file the API wrote.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Written {
    /// The file's path.
    pub path: String,
    /// Its picture size.
    pub width: u32,
    /// Its picture size.
    pub height: u32,
}

/// A job the API has begun. Every event about it carries `job`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Started {
    /// The job's name, unique for the life of the API: "j1", "j2", ...
    pub job: String,
    /// The project it works on.
    pub path: String,
    /// The file it will write.
    pub output: String,
}

/// One stretch of speech heard in a clip: seconds into the clip's own
/// sound, and the words.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptionSegment {
    /// Seconds into the clip's sound where it starts.
    pub start: f64,
    /// Seconds into the clip's sound where it ends.
    pub end: f64,
    /// What was said.
    pub text: String,
    /// Its words, each with when it was said: what short captions and a
    /// word effect are keyed to. Taken while they are the text's words in
    /// number and lie in order inside the stretch, spelled as the text
    /// spells them - a word corrected in the text keeps its time; without
    /// them, or otherwise, the stretch's span is shared among the text's
    /// words by their length.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<CaptionWord>,
}

/// One caption written out whole: its words, and when it is up, in
/// seconds on the timeline.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WrittenCaption {
    /// When it appears.
    pub start: f64,
    /// When it goes; after it appears.
    pub end: f64,
    /// The words. A newline breaks the line.
    pub text: String,
}

/// One word heard in a clip, and when: seconds into the clip's own sound,
/// like the stretch it was said in.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptionWord {
    /// Seconds into the clip's sound where it starts.
    pub start: f64,
    /// Seconds into the clip's sound where it ends.
    pub end: f64,
    /// The word, with any punctuation that follows it.
    pub text: String,
}

/// One read placed on the timeline: what it voices, where, how long it
/// lasts, how it was fitted to its title, and the voice that read it.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadPlaced {
    /// The title it reads; absent for a script.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip_id: Option<String>,
    /// Where its sound clip starts, in seconds on the timeline.
    pub start: f64,
    /// How long it lasts, in seconds.
    pub duration: f64,
    /// How many times the pace asked for it was read at to fit its title:
    /// 1 when it fitted as it was, 1.3 at most.
    pub rate: f32,
    /// Seconds it runs past its title's end even so; 0 when it fits.
    pub overflow: f64,
    /// The sound file written, in the project's audio folder.
    pub file: String,
    /// The speech model that read it, as the models list names it: the one
    /// asked for, or the Vietnamese voice chosen when none was.
    pub model: String,
}

/// Where a job is in its life.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum JobState {
    /// Still working.
    Running,
    /// Wrote its file.
    Done,
    /// Stopped by [`Request::ExportCancel`].
    Cancelled,
    /// Ended without its file; `error` says why.
    Failed,
}

/// How one job stands: [`Request::ExportStatus`]'s reply.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobStatus {
    /// The job's name.
    pub job: String,
    /// The project it works on.
    pub path: String,
    /// The file it writes.
    pub output: String,
    /// What a transcription heard, once done: [`Event::CaptionsDone`]'s
    /// segments, for a caller that was not listening. Absent for any other
    /// job, and when nothing was said.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub segments: Vec<CaptionSegment>,
    /// What a reading of titles or of a script placed, once done; empty
    /// for any other job.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reads: Vec<ReadPlaced>,
    /// Running, or how it ended.
    pub state: JobState,
    /// What it is doing: "cutout" while masks are found, "stabilize" while
    /// shake is measured, then "rendering", "mixing audio" and "muxing";
    /// "rendering in software" when the hardware encoder stopped part way
    /// and the video is rendered again from its first frame on the CPU.
    /// Absent until it has said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    /// Frames rendered, in the video stage.
    pub frame: i64,
    /// Frames in all, in the video stage; 0 until known.
    pub total: i64,
    /// How far along the current stage is, `0..=1`; 1 once done.
    pub fraction: f64,
    /// The written file's picture size, once done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    /// The written file's picture size, once done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// Why it failed, or that it was cancelled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ApiError>,
}

impl JobStatus {
    /// A job that has just begun.
    pub fn running(job: &str, path: &str, output: &str) -> JobStatus {
        JobStatus {
            job: job.to_owned(),
            path: path.to_owned(),
            output: output.to_owned(),
            segments: Vec::new(),
            reads: Vec::new(),
            state: JobState::Running,
            stage: None,
            frame: 0,
            total: 0,
            fraction: 0.0,
            width: None,
            height: None,
            error: None,
        }
    }
}

/// A frame handed back without touching the disk.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Picture {
    /// Its picture size.
    pub width: u32,
    /// Its picture size.
    pub height: u32,
    /// The PNG, base64 in the standard alphabet with padding.
    pub png: String,
}

/// The empty reply, an object so every reply is one.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Done {}

/// One effect package, as a caller building a chain needs it.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageInfo {
    /// The id a clip's chain stores, `author.name`.
    pub id: String,
    /// What the catalogue card says.
    pub name: String,
    /// "effect", "filter", "audio", "transition" or "generator".
    pub kind: String,
    /// The shelf the card sits on.
    pub category: String,
    /// A sentence about it.
    pub description: String,
    /// The parameter the simple view shows as the one slider, if any.
    pub intensity: Option<String>,
    /// The knobs, in the order the inspector shows them.
    pub params: Vec<ParamInfo>,
}

/// One parameter of a package.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParamInfo {
    /// The key a chain entry's `params` stores it under.
    pub key: String,
    /// What the control is labelled.
    pub label: String,
    /// "float", "int", "bool", "enum", "color" or "point".
    #[serde(rename = "type")]
    pub kind: String,
    /// Lowest value.
    pub min: f64,
    /// Highest value.
    pub max: f64,
    /// The value an untouched control means.
    pub default: f64,
    /// Slider increment; 0 means continuous.
    pub step: f64,
    /// Displayed after the number.
    pub unit: String,
    /// Whether the control can carry keyframes.
    pub animate: bool,
    /// For "enum": the values the document may hold.
    pub values: Vec<f64>,
    /// For "enum": what each value is called, in `values` order.
    pub labels: Vec<String>,
}

/// Why a request has no reply, as a program reads it. The JSON-RPC number
/// each maps to is [`ErrorCode::number`].
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ErrorCode {
    /// The line was not JSON.
    Parse,
    /// The JSON was not a request: an unknown method, a missing or
    /// ill-typed field, a value out of range.
    Invalid,
    /// The project named is not open; open it first.
    NotOpen,
    /// A job, template or package named does not exist.
    NotFound,
    /// The edit layer said no. The message is the sentence the window
    /// would show, and the state is as it was.
    Refused,
    /// A one-at-a-time job is already running.
    Busy,
    /// The job was stopped by [`Request::ExportCancel`].
    Cancelled,
    /// The transport wanted a token and did not get the right one. Never
    /// raised by the API itself.
    Unauthorized,
    /// Everything else: a file that could not be read or written, a decode
    /// that failed, a model that did not download.
    Failed,
}

impl ErrorCode {
    /// The code's JSON-RPC 2.0 number: the standard ones for the standard
    /// meanings, and server-defined ones (-32000 downwards) for the rest.
    pub fn number(self) -> i64 {
        match self {
            ErrorCode::Parse => -32700,
            ErrorCode::Invalid => -32600,
            ErrorCode::Failed => -32000,
            ErrorCode::NotOpen => -32001,
            ErrorCode::NotFound => -32002,
            ErrorCode::Refused => -32003,
            ErrorCode::Busy => -32004,
            ErrorCode::Cancelled => -32005,
            ErrorCode::Unauthorized => -32006,
        }
    }
}

/// A refusal: what kind, and the sentence a person would be shown.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiError {
    /// What kind of refusal.
    pub code: ErrorCode,
    /// The sentence.
    pub message: String,
}

impl ApiError {
    /// An error of `code` saying `message`.
    pub fn new(code: ErrorCode, message: impl Into<String>) -> ApiError {
        ApiError {
            code,
            message: message.into(),
        }
    }

    /// [`ErrorCode::Invalid`].
    pub fn invalid(message: impl Into<String>) -> ApiError {
        ApiError::new(ErrorCode::Invalid, message)
    }

    /// [`ErrorCode::Failed`].
    pub fn failed(message: impl Into<String>) -> ApiError {
        ApiError::new(ErrorCode::Failed, message)
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ApiError {}

/// A request's outcome. `{"result": ...}` when it worked, `{"error":
/// {"code": ..., "message": ...}}` when it did not.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::large_enum_variant)]
pub enum Response {
    /// The reply.
    Result(Reply),
    /// Why there is none.
    Error(ApiError),
}

impl From<Result<Reply, ApiError>> for Response {
    fn from(result: Result<Reply, ApiError>) -> Self {
        match result {
            Ok(reply) => Response::Result(reply),
            Err(error) => Response::Error(error),
        }
    }
}

/// Something that happened to a job. A transport forwards these to every
/// caller as they come; each names its job and its project, so a caller
/// keeps the ones it asked for and ignores the rest.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(tag = "event", rename_all_fields = "camelCase")]
pub enum Event {
    /// A cutout's masks are being found ahead of an export.
    #[serde(rename = "cutout.progress")]
    CutoutProgress {
        /// The job.
        job: String,
        /// The project folder.
        path: String,
        /// The media being analysed.
        media_id: String,
        /// True while a model downloads, false while it runs.
        fetching: bool,
        /// How far along, `0..=1`.
        fraction: f32,
    },
    /// A stabilized clip's media is being measured ahead of an export.
    #[serde(rename = "stabilize.progress")]
    StabilizeProgress {
        /// The job.
        job: String,
        /// The project folder.
        path: String,
        /// The media being measured.
        media_id: String,
        /// How far along, `0..=1`.
        fraction: f32,
    },
    /// The export moved on.
    #[serde(rename = "export.progress")]
    ExportProgress {
        /// The job.
        job: String,
        /// The project folder.
        path: String,
        /// Frames done.
        frame: i64,
        /// Frames in total.
        total: i64,
        /// "video", "audio" or "mux".
        stage: String,
    },
    /// The export wrote its file. The job is over.
    #[serde(rename = "export.done")]
    ExportDone {
        /// The job.
        job: String,
        /// The project folder.
        path: String,
        /// The file written.
        output: String,
        /// Its picture size.
        width: u32,
        /// Its picture size.
        height: u32,
    },
    /// The export did not write its file. The job is over.
    #[serde(rename = "export.failed")]
    ExportFailed {
        /// The job.
        job: String,
        /// The project folder.
        path: String,
        /// Why: [`ErrorCode::Cancelled`] when asked to stop, otherwise what
        /// went wrong.
        error: ApiError,
    },
    /// A transcription moved on.
    #[serde(rename = "captions.progress")]
    CaptionsProgress {
        /// The job.
        job: String,
        /// The project folder.
        path: String,
        /// "reading" the sound, "loading" the model, or "hearing".
        stage: String,
        /// How far the hearing is, `0..=1`; 0 in the stages before it.
        fraction: f32,
    },
    /// A transcription finished: what was heard, ready for
    /// [`Request::CaptionsPlace`]. The job is over.
    #[serde(rename = "captions.done")]
    CaptionsDone {
        /// The job.
        job: String,
        /// The project folder.
        path: String,
        /// The clip that was heard.
        clip_id: String,
        /// What was heard, in order, each stretch with its words' times;
        /// empty when nothing was said.
        segments: Vec<CaptionSegment>,
    },
    /// A transcription did not finish. The job is over.
    #[serde(rename = "captions.failed")]
    CaptionsFailed {
        /// The job.
        job: String,
        /// The project folder.
        path: String,
        /// Why: [`ErrorCode::Cancelled`] when asked to stop, otherwise what
        /// went wrong.
        error: ApiError,
    },
    /// A model's download moved on.
    #[serde(rename = "models.progress")]
    ModelsProgress {
        /// The job.
        job: String,
        /// The model.
        id: String,
        /// Bytes received.
        received: u64,
        /// Bytes in all, as the server said or the table estimates.
        total: u64,
        /// True while an archive is unpacked after its bytes are in.
        unpacking: bool,
    },
    /// A model is downloaded and ready. The job is over.
    #[serde(rename = "models.done")]
    ModelsDone {
        /// The job.
        job: String,
        /// The model.
        id: String,
    },
    /// A model did not download. The job is over.
    #[serde(rename = "models.failed")]
    ModelsFailed {
        /// The job.
        job: String,
        /// The model.
        id: String,
        /// Why.
        error: ApiError,
    },
    /// A reading aloud moved on.
    #[serde(rename = "speech.progress")]
    SpeechProgress {
        /// The job.
        job: String,
        /// The project folder.
        path: String,
        /// "loading" the model or "reading".
        stage: String,
        /// How far the reading is, `0..=1`.
        fraction: f32,
    },
    /// The text was read into a file. The job is over.
    #[serde(rename = "speech.done")]
    SpeechDone {
        /// The job.
        job: String,
        /// The project folder.
        path: String,
        /// The sound file written, ready for `media.import`.
        file: String,
        /// Its length in seconds.
        duration: f64,
    },
    /// Titles or a script were read aloud and placed on the timeline, in
    /// one undo step. The job is over.
    #[serde(rename = "speech.placed")]
    SpeechPlaced {
        /// The job.
        job: String,
        /// The project folder.
        path: String,
        /// Each read placed, in timeline order.
        reads: Vec<ReadPlaced>,
    },
    /// The reading did not finish. The job is over.
    #[serde(rename = "speech.failed")]
    SpeechFailed {
        /// The job.
        job: String,
        /// The project folder.
        path: String,
        /// Why.
        error: ApiError,
    },
    /// A reverse moved on.
    #[serde(rename = "reverse.progress")]
    ReverseProgress {
        /// The job.
        job: String,
        /// The project folder.
        path: String,
        /// The clip being reversed.
        clip_id: String,
        /// How far the copy is, `0..=1`.
        fraction: f32,
    },
    /// The reversed copy is written. The job is over; pass these fields to
    /// `clips.useReversed` to show it.
    #[serde(rename = "reverse.done")]
    ReverseDone {
        /// The job.
        job: String,
        /// The project folder.
        path: String,
        /// The clip it was asked for.
        clip_id: String,
        /// The copy.
        file: String,
        /// The in-point it was written from.
        source_start: f64,
        /// The seconds of file it covers.
        covered: f64,
    },
    /// The reverse did not finish. The job is over.
    #[serde(rename = "reverse.failed")]
    ReverseFailed {
        /// The job.
        job: String,
        /// The project folder.
        path: String,
        /// Why.
        error: ApiError,
    },
}

impl Event {
    /// [`Event::ExportProgress`] for one report from the renderer.
    pub fn progress(job: &str, path: &str, progress: Progress) -> Event {
        Event::ExportProgress {
            job: job.to_owned(),
            path: path.to_owned(),
            frame: progress.frame,
            total: progress.total,
            stage: progress.stage.to_owned(),
        }
    }

    /// The job this event is about.
    pub fn job(&self) -> &str {
        match self {
            Event::CutoutProgress { job, .. }
            | Event::StabilizeProgress { job, .. }
            | Event::ExportProgress { job, .. }
            | Event::ExportDone { job, .. }
            | Event::ExportFailed { job, .. }
            | Event::CaptionsProgress { job, .. }
            | Event::CaptionsDone { job, .. }
            | Event::CaptionsFailed { job, .. }
            | Event::ModelsProgress { job, .. }
            | Event::ModelsDone { job, .. }
            | Event::ModelsFailed { job, .. }
            | Event::SpeechProgress { job, .. }
            | Event::SpeechDone { job, .. }
            | Event::SpeechPlaced { job, .. }
            | Event::SpeechFailed { job, .. }
            | Event::ReverseProgress { job, .. }
            | Event::ReverseDone { job, .. }
            | Event::ReverseFailed { job, .. } => job,
        }
    }
}
