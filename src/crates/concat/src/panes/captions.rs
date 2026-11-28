// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! The captions sheet: the tray's Captions tool, as a form and then as a
//! progress report.
//!
//! One switch says what it captions: "Use Sample Voice", on, takes
//! the words from a clip with sound, chosen in the sheet from the clips on
//! the timeline that have any; off, from a script typed in it. It opens on
//! when a clip with sound is selected, or when a clip's menu opened it on
//! that clip, and off otherwise. Either lands as one batch of title clips,
//! one undo step.
//! The transcriber runs on a worker and reports as
//! [`CaptionsMsg::Progress`], ending as [`CaptionsMsg::Finished`].
//!
//! The sheet also reads a SubRip file in as captions, with the same look,
//! and writes the timeline's captions out as one.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use concat_core::Halt;
use concat_host::captions::{
    CAPTION_OFFSETS, CAPTION_SIZES, Heard, Length, WordEffect, caption_look,
    effects_shared_by_length, heard_cues, place_captions,
};
use concat_project::Command;
use concat_project::model::CaptionCue;
use concat_project::model::{ClipKind, TextStyle};
use concat_project::srt;
use concat_speech::JobStage;
use concat_speech::transcribe::Segment;

use crate::host::{on_ui_in_project, spawn_long_in_project};
use crate::i18n::{t, tf};
use crate::panes::Msg;
use crate::panes::pace::{Pace, Stage, Timings};
use crate::panes::settings::installed;
use crate::studio::Studio;
use crate::ui::CaptionsSheetData;

/// A rough speaking rate, for a script's timing and the speech sheet's
/// estimate.
pub const CHARS_PER_SECOND: f32 = 14.0;

/// Everything that can happen to the captions sheet.
#[derive(Clone, Debug)]
pub enum CaptionsMsg {
    /// The tray's Captions tool: the selected clip's voice when it has
    /// sound, the script otherwise.
    Open,
    /// A clip's menu: the sheet on that clip's voice.
    OpenOnClip(String),
    Close,
    /// The library's Captions page came into view, or left it: a desk's
    /// home for what the phone's sheet shows.
    Shown(bool),
    /// The "Use Sample Voice" switch.
    VoiceToggled(bool),
    /// Row in the list of clips with sound.
    SourceChanged(i32),
    TextEdited(String),
    ModelChanged(i32),
    /// Row in the language list: 0 is "Auto-detect", then
    /// [`concat_speech::transcribe::LANGUAGES`] in its order.
    LanguageChanged(i32),
    PlacementChanged(i32),
    SizeChanged(i32),
    /// Row in Length: 0 a whole line, 1 a short run of words, 2 one word.
    LengthChanged(i32),
    /// Row in Word effect, as [`WordEffect::ALL`] lists them.
    EffectChanged(i32),
    /// The switch that picks out each caption's sales words and prices.
    KeywordsToggled(bool),
    /// Run the pass the sheet describes.
    Begin,
    Cancel,
    /// The transcriber's worker reporting the stage it is in.
    Progress(JobStage),
    /// The transcriber's worker is done: what was said, or why not.
    Finished(Result<Vec<Segment>, Halt>),
    /// Asks for a SubRip file to read in.
    ImportSrt,
    /// The SubRip file chosen: its cues as captions.
    ImportSrtFrom(PathBuf),
    /// Asks where to write the captions as SubRip.
    ExportSrt,
    /// Where they go.
    ExportSrtTo(PathBuf),
}

/// The clip a transcription is running over, as the finished segments
/// need it: where it starts on the timeline and how fast it plays.
#[derive(Clone, Debug)]
struct Subject {
    start: f64,
    speed: f64,
    /// The look chosen when the run began.
    look: (f64, f64),
    /// The transcriber model, and the thirty-second windows whisper reads
    /// the sound in: what the run's timing is kept by.
    model: String,
    windows: f32,
}

/// Seconds whisper takes over one thirty-second window, per megabyte of
/// model, before a run on the model has been timed: about a second for
/// base and ten for medium on eight cores of a recent CPU.
const WINDOW_SECONDS_PER_MB: f32 = 1.0 / 160.0;

/// The captions sheet's state.
#[derive(Default)]
pub struct CaptionsPane {
    /// The sheet is up: a phone's, or a window too narrow for the library.
    pub open: bool,
    /// The library's Captions page is up, on a desk.
    pub shown: bool,
    /// "Use Sample Voice": the words come from [`Self::clip`]'s sound
    /// when on, from [`Self::text`] when off.
    pub from_voice: bool,
    /// The clip whose voice is transcribed: one with sound, chosen from the
    /// timeline's. Kept while the switch is off, so turning it back on
    /// returns to the same clip. The panel floats over a live editor, so
    /// a clip with sound selected since is the one shown and run instead;
    /// see [`Self::subject_clip`].
    pub clip: Option<String>,
    /// The sole selection when [`Self::clip`] was chosen - opened on, or
    /// picked from the list - so a later selection can be told from it.
    chosen_with: Option<String>,
    /// The script's words.
    pub text: String,
    /// Row in the installed transcriber list.
    pub model: usize,
    /// The language the voice speaks, by whisper's code; `None` is
    /// whisper's to hear. Remembered across runs as
    /// `Preferences::caption_language`, so a person who captions in
    /// Indonesian says so once. An English-only model ignores it.
    pub language: Option<String>,
    /// 0 bottom, 1 centre, 2 top.
    pub placement: usize,
    /// 0 small, 1 medium, 2 large.
    pub size: usize,
    /// How much each caption holds, as Length's row: 0 a whole line, 1 a
    /// short run of words (the first time, as short videos caption
    /// speech), 2 one word. Kept from one opening of the sheet to the next.
    pub length: Option<usize>,
    /// What each caption does with its words as they are said, as Word
    /// effect's row: see [`WordEffect::ALL`]. Kept from one opening of
    /// the sheet to the next.
    pub effect: usize,
    /// Each caption's sales words and prices picked out in a colour of
    /// their own, as sellers caption their videos: see
    /// [`concat_host::captions::sales_word_runs`]. Kept from one opening of
    /// the sheet to the next.
    pub keywords: bool,
    pub running: bool,
    /// The running transcription's own stop flag: raised by Cancel, it
    /// stops the run still waiting its turn, hearing in this process or
    /// in a worker of its own, which is handed the flag; and it drops what
    /// the run heard should it end anyway, and every report of it still on
    /// its way - never a hearing of a server's sharing the transcriber.
    stop: Arc<AtomicBool>,
    /// How far the running transcription looks.
    pub pace: Pace,
    /// Why the last run failed, when it did.
    pub message: String,
    /// The clip under the running transcription.
    subject: Option<Subject>,
    /// How long each model took this session, for the next run's bar.
    timings: Timings,
    /// What the style picker's search holds.
    pub style_query: String,
}

impl CaptionsPane {
    /// Applies one message. The studio is the rest of the window; while
    /// this runs the studio's copy of the pane is a blank it must not read.
    pub fn update(&mut self, msg: CaptionsMsg, studio: &mut Studio) {
        match msg {
            // A run in progress is shown as it is, however the panel is
            // asked for again: closing it never stopped the run.
            CaptionsMsg::Open | CaptionsMsg::OpenOnClip(_) if self.running => {
                self.open = true;
                self.show_in_library(studio);
            }
            CaptionsMsg::Open => {
                let selected = studio.sole_selection();
                self.open_on(studio, selected, false);
                self.show_in_library(studio);
            }
            CaptionsMsg::OpenOnClip(id) => {
                self.open_on(studio, Some(id), true);
                self.show_in_library(studio);
            }
            CaptionsMsg::Close => self.open = false,
            CaptionsMsg::Shown(shown) => {
                // First shown with nothing asked for yet: the panel as the
                // tray's button would set it up, without the sheet.
                if shown
                    && !self.shown
                    && !self.open
                    && !self.running
                    && self.clip.is_none()
                    && self.text.is_empty()
                {
                    let selected = studio.sole_selection();
                    self.open_on(studio, selected, false);
                    self.open = false;
                }
                self.shown = shown;
            }
            CaptionsMsg::VoiceToggled(on) => {
                self.from_voice = on;
                self.message.clear();
                let sources = sources(studio);
                if on
                    && !self
                        .clip
                        .as_ref()
                        .is_some_and(|id| sources.iter().any(|s| &s.id == id))
                {
                    self.clip = sources.first().map(|source| source.id.clone());
                    self.chosen_with = studio.sole_selection();
                }
            }
            CaptionsMsg::SourceChanged(index) => {
                if let Some(source) = usize::try_from(index)
                    .ok()
                    .and_then(|index| sources(studio).into_iter().nth(index))
                {
                    self.clip = Some(source.id);
                    self.chosen_with = studio.sole_selection();
                    self.message.clear();
                }
            }
            CaptionsMsg::TextEdited(text) => self.text = text,
            CaptionsMsg::ModelChanged(index) => self.model = index.max(0) as usize,
            CaptionsMsg::LanguageChanged(index) => {
                self.language = language_at(index);
                studio.prefs.caption_language = self.language.clone();
                studio.prefs.caption_language_chosen = true;
                studio.prefs.save(&studio.host.dirs);
                share_hearing(studio);
            }
            CaptionsMsg::PlacementChanged(index) => {
                self.placement = (index.max(0) as usize).min(2);
                share_captioning(studio, Some(self));
            }
            CaptionsMsg::SizeChanged(index) => {
                self.size = (index.max(0) as usize).min(2);
                share_captioning(studio, Some(self));
            }
            CaptionsMsg::LengthChanged(index) => {
                self.length = Some((index.max(0) as usize).min(2));
                share_captioning(studio, Some(self));
            }
            CaptionsMsg::EffectChanged(index) => {
                self.effect = (index.max(0) as usize).min(WordEffect::ALL.len() - 1);
                share_captioning(studio, Some(self));
            }
            CaptionsMsg::KeywordsToggled(on) => {
                self.keywords = on;
                share_captioning(studio, Some(self));
            }
            CaptionsMsg::Begin => {
                if self.from_voice {
                    self.run_sound(studio);
                } else {
                    self.run_script(studio);
                }
            }
            CaptionsMsg::Cancel => {
                // The transcriber is shared with the API's servers: only a
                // run of the sheet's own is stopped, by its own flag -
                // wherever it runs, since a worker is handed the flag too.
                if self.running {
                    self.stop.store(true, Ordering::Release);
                }
                self.running = false;
                self.open = false;
            }
            CaptionsMsg::Progress(stage) => self.pace.report(stage),
            CaptionsMsg::Finished(result) => {
                self.running = false;
                let subject = self.subject.take();
                if let (Ok(_), Some(subject)) = (&result, &subject) {
                    self.timings
                        .keep(&subject.model, self.pace.learned(subject.windows));
                }
                match result {
                    Ok(segments) => {
                        let Some(subject) = subject else {
                            return;
                        };
                        let look = subject.look;
                        let (base, font) = caption_base(studio);
                        let length = Length::from_row(self.length.unwrap_or(SHORT_RUNS));
                        let effect = WordEffect::from_row(self.effect);
                        let style = caption_look(look, base.as_ref()).style;
                        let heard: Vec<Heard> = segments
                            .into_iter()
                            .map(|segment| Heard {
                                start: segment.start,
                                end: segment.end,
                                text: segment.text,
                                words: segment.words,
                            })
                            .collect();
                        let cues = heard_cues(
                            &heard,
                            subject.start,
                            subject.speed,
                            length,
                            effect,
                            &style,
                            self.keywords,
                        );
                        let count = cues.len();
                        let commands: Vec<Command> = place_captions(cues, look, base.as_ref())
                            .into_iter()
                            .collect();
                        self.open = false;
                        if count == 0 {
                            log::info!("captions: placed none · nothing was said in the clip");
                            studio.notify(&t("captions.nothingSaidClip"), true);
                        } else {
                            log::info!(
                                "captions: placed {count} captions from {:.2} s",
                                subject.start
                            );
                            let _told = crate::studio::Asked::told();
                            studio.apply(Command::Batch {
                                commands: font.into_iter().chain(commands).collect(),
                            });
                            studio.notify(&tf("captions.addedCaptions", &[&count]), false);
                        }
                    }
                    // Asked for: the sheet is already on its way down.
                    Err(Halt::Cancelled) => self.open = false,
                    // Closed while it ran: the panel is not there to say
                    // it, so the notice does, and the panel too next time.
                    Err(Halt::Failed(error)) => {
                        self.message = tf("captions.couldNotMakeCaptions", &[&error]);
                        if !self.open {
                            studio.notify(&self.message, true);
                        }
                    }
                }
            }
            // Asked with the studio unborrowed, on a turn of its own; see
            // `host::after_dialog`.
            CaptionsMsg::ImportSrt => crate::host::pick_files_then(
                t("captions.importSrt"),
                Some((t("captions.subRipSubtitles"), &["srt"])),
                |studio, _, _, paths| {
                    if let Some(path) = paths.into_iter().next() {
                        studio.handle(Msg::Captions(CaptionsMsg::ImportSrtFrom(path)));
                    }
                },
            ),
            CaptionsMsg::ImportSrtFrom(path) => self.import_srt(studio, &path),
            CaptionsMsg::ExportSrt => self.ask_export_srt(studio),
            CaptionsMsg::ExportSrtTo(path) => self.export_srt(studio, &path),
        }
    }

    /// A SubRip file's cues as captions where the file times them, with
    /// the sheet's look: one batch, one undo step. A file that is not
    /// UTF-8 is read as best it can be.
    fn import_srt(&mut self, studio: &mut Studio, path: &Path) {
        let cues = std::fs::read(path)
            .map_err(|error| error.to_string())
            .and_then(|bytes| {
                srt::parse(&String::from_utf8_lossy(&bytes)).map_err(|error| error.to_string())
            });
        let cues = match cues {
            Ok(cues) => cues,
            Err(error) => {
                log::warn!(
                    "captions: reading the subtitles in {} failed: {error}; no captions were placed",
                    crate::studio::file_name_of(&path.to_string_lossy())
                );
                self.message = tf("captions.couldNotReadSubtitles", &[&error]);
                return;
            }
        };
        let look = self.look();
        let (base, font) = caption_base(studio);
        let count = cues
            .iter()
            .filter(|cue| !cue.text.trim().is_empty())
            .count();
        let effect = WordEffect::from_row(self.effect);
        let commands = srt_commands(cues, look, base.as_ref(), effect, self.keywords);
        if commands.is_empty() {
            self.message = t("captions.noSubtitlesInFile");
            return;
        }
        self.open = false;
        log::info!(
            "captions: placed {count} captions from the subtitles in {}",
            crate::studio::file_name_of(&path.to_string_lossy())
        );
        let _told = crate::studio::Asked::told();
        studio.apply(Command::Batch {
            commands: font.into_iter().chain(commands).collect(),
        });
        studio.notify(&tf("captions.addedCaptions", &[&count]), false);
    }

    /// Asks where to write the captions, offering the project's folder
    /// and its name. A phone has no such dialog: the file is written
    /// beside the project under a name nothing there has, and handed to
    /// the phone to put where its file manager shows it.
    fn ask_export_srt(&mut self, studio: &mut Studio) {
        if export_lane(studio).is_none() {
            self.message = t("captions.noCaptionsToExport");
            return;
        }
        let name = format!("{}.srt", file_stem(studio));
        // No project, no project folder: Documents, as anywhere else a
        // file is written with nothing better to offer.
        let folder = studio
            .session
            .as_ref()
            .map(|session| PathBuf::from(session.path()))
            .unwrap_or_else(|| PathBuf::from(crate::studio::home_folder("Documents")));
        if cfg!(target_os = "ios") {
            let path = unique_path(&folder, &name);
            self.export_srt(studio, &path);
            return;
        }
        let title = t("captions.exportSrt");
        let family = t("captions.subRipSubtitles");
        crate::host::after_dialog(
            move || {
                let chosen = crate::platform::save_file(
                    &title,
                    &folder,
                    &name,
                    (family.as_str(), &["srt"]),
                )?;
                Some(
                    if chosen
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("srt"))
                    {
                        chosen
                    } else {
                        chosen.with_extension("srt")
                    },
                )
            },
            |studio, _, _, path| studio.handle(Msg::Captions(CaptionsMsg::ExportSrtTo(path))),
        );
    }

    /// Writes the captions to `path` as SubRip, and says how many and
    /// where - on a phone, once the phone has put the file where it shows
    /// it.
    fn export_srt(&mut self, studio: &mut Studio, path: &Path) {
        let Some(lane) = export_lane(studio) else {
            self.message = t("captions.noCaptionsToExport");
            return;
        };
        let cues = srt::title_cues(studio.timeline(), Some(&lane.track_id));
        if let Err(error) = std::fs::write(path, srt::write(&cues)) {
            log::warn!(
                "captions: writing the subtitles to {} failed: {error}; nothing was exported",
                crate::studio::file_name_of(&path.to_string_lossy())
            );
            self.message = tf("captions.couldNotWriteSubtitles", &[&error]);
            return;
        }
        log::info!(
            "captions: exported {} captions to {}",
            cues.len(),
            crate::studio::file_name_of(&path.to_string_lossy())
        );
        self.open = false;
        let count = cues.len();
        // Which lane was written goes without saying when it was the
        // selected title's, or the only lane with titles; otherwise the
        // notice says it was the busiest, and how to pick another.
        let busiest = lane.busiest && srt::title_lanes(studio.timeline()) > 1;
        let say = move |studio: &mut Studio, place: &str| {
            // Each key spelled out where it is used: scripts/locales.py
            // finds the strings the source asks for by reading it.
            let said = if busiest {
                tf("captions.exportedBusiestLane", &[&count, &place])
            } else {
                tf("captions.exportedCaptions", &[&count, &place])
            };
            studio.notify(&said, false);
        };
        let written = path.to_path_buf();
        let handed = crate::platform::publish_document(
            path.to_path_buf(),
            "application/x-subrip",
            move |result| {
                crate::host::on_ui(move |studio, _, _| match result {
                    Ok(place) => say(studio, &place),
                    Err(error) => {
                        log::warn!(
                            "captions: wanted {} handed to the phone's files and it was not: {error}; it stays in the project's folder",
                            crate::studio::file_name_of(&written.to_string_lossy())
                        );
                        studio.notify(
                            &tf(
                                "captions.couldNotPublishSubtitles",
                                &[&written.display(), &error],
                            ),
                            true,
                        );
                    }
                });
            },
        );
        if !handed {
            say(studio, &path.display().to_string());
        }
    }

    /// The sheet opened afresh. `clip` is the clip it was opened on, if
    /// any: the switch starts on when that clip has sound, or when a clip's
    /// menu asked for its voice (`voice`), in which case a clip without
    /// sound falls to the first clip that has some.
    /// On a desk the panel is the library's Captions page, not a sheet:
    /// the library is put in the dock if it was taken out, and turned to
    /// that page. A phone, or a window too narrow for the library beside
    /// the work, keeps the sheet.
    fn show_in_library(&mut self, studio: &mut Studio) {
        if studio.meters.phone || studio.compact {
            return;
        }
        self.open = false;
        if !studio.dock.contains(crate::ui::PaneKind::Media) {
            crate::add_pane(studio, crate::ui::PaneKind::Media);
            studio.remember_layout_soon();
        }
        studio.captions_jump += 1;
    }

    fn open_on(&mut self, studio: &Studio, clip: Option<String>, voice: bool) {
        let installed = installed(&studio.settings.transcribers);
        let model = installed.iter().position(|model| model.active).unwrap_or(0);
        let sources = sources(studio);
        let sounding = clip.filter(|id| sources.iter().any(|source| &source.id == id));
        let from_voice = voice || sounding.is_some();
        let clip = sounding.or_else(|| {
            from_voice
                .then(|| sources.first().map(|source| source.id.clone()))
                .flatten()
        });
        *self = CaptionsPane {
            open: true,
            from_voice,
            clip,
            chosen_with: studio.sole_selection(),
            model,
            language: opening_language(
                studio.prefs.caption_language.as_deref(),
                studio.prefs.caption_language_chosen,
                &crate::i18n::current(),
            ),
            placement: 0,
            size: 1,
            length: self.length,
            effect: self.effect,
            keywords: self.keywords,
            timings: std::mem::take(&mut self.timings),
            shown: self.shown,
            ..CaptionsPane::default()
        };
        // Its rows back to where it opens, for an agent's captions too.
        share_captioning(studio, Some(self));
    }

    /// The clip the panel transcribes, and the one its list shows - the
    /// same answer for both, so it never runs a clip it is not showing.
    /// The editor stays live under the panel: a clip with sound selected
    /// since the panel's clip was chosen is the one meant now, and is
    /// taken. Otherwise the chosen clip while it is still on the timeline
    /// with sound, and none - nothing to run - when it is not.
    fn subject_clip(&self, studio: &Studio, sources: &[Source]) -> Option<String> {
        follow_selection(
            studio.sole_selection(),
            self.chosen_with.as_deref(),
            self.clip.as_deref(),
            |id| sources.iter().any(|source| source.id == id),
        )
    }

    /// A caption's look, by the sheet's rows: where it sits and its size.
    fn look(&self) -> (f64, f64) {
        (
            CAPTION_OFFSETS[self.placement.min(2)],
            CAPTION_SIZES[self.size.min(2)],
        )
    }

    /// The script as titles, one after another from the playhead.
    fn run_script(&mut self, studio: &mut Studio) {
        let sentences = script_captions(&self.text);
        if sentences.is_empty() {
            self.message = t("captions.nothingToCaptionYet");
            return;
        }
        let look = self.look();
        let at = f64::from(studio.playhead);
        let (base, font) = caption_base(studio);
        let effect = WordEffect::from_row(self.effect);
        let style = caption_look(look, base.as_ref()).style;
        let cues = script_cues(sentences, at, effect, &style, self.keywords);
        let count = cues.len();
        let commands: Vec<Command> = place_captions(cues, look, base.as_ref())
            .into_iter()
            .collect();
        self.open = false;
        log::info!(
            "captions: placed {count} captions from a script, from {:.2} s",
            studio.playhead
        );
        let _told = crate::studio::Asked::told();
        studio.apply(Command::Batch {
            commands: font.into_iter().chain(commands).collect(),
        });
        studio.notify(&tf("captions.addedCaptions", &[&count]), false);
    }

    /// The project closed: a run still waiting was dropped with it; one
    /// under way is told to stop by its own flag - in its worker too - so
    /// it does not hear on for minutes, holding a worker and the shared
    /// transcriber, for a result dropped as the project's anyway.
    pub(crate) fn project_closed(&mut self) {
        if self.running {
            self.stop.store(true, Ordering::Release);
        }
        self.running = false;
        self.pace = Pace::default();
        self.subject = None;
    }

    /// The sheet's clip through the transcriber on a worker, reporting into
    /// the sheet as it goes.
    fn run_sound(&mut self, studio: &mut Studio) {
        // The clip the panel shows, and no other: see `subject_clip`.
        let Some(clip) = self
            .subject_clip(studio, &sources(studio))
            .and_then(|id| studio.clip(&id))
            .cloned()
        else {
            self.message = t("captions.clipNoLongerTimeline");
            return;
        };
        let Some(media) = studio.project().media_by_id(&clip.media_id).cloned() else {
            self.message = t("captions.clipHasNoFile");
            return;
        };
        let Some((model, megabytes)) = installed(&studio.settings.transcribers)
            .get(self.model)
            .map(|model| (model.id.clone(), model.megabytes))
        else {
            self.message = t("captions.downloadTranscriberModelFirst");
            return;
        };
        let request = concat_speech::transcribe::TranscribeRequest {
            path: media.path.clone(),
            audio_stream: clip.audio_stream,
            source_start: clip.source_start,
            window: clip.duration * clip.speed,
            model_id: model.clone(),
            language: (!concat_speech::transcribe::english_only(&model))
                .then(|| self.language.clone())
                .flatten(),
        };
        let dirs = studio.host.dirs.clone();
        let transcriber = Arc::clone(&studio.host.transcriber);
        // The run as the bar lays it out: the sound read in at a few
        // hundred times its length, the model loaded unless it still is,
        // and whisper a window at a time - at the pace the last run on
        // this model measured, or the estimate by its size.
        let windows = (request.window / 30.0).ceil().max(1.0) as f32;
        let learned = self.timings.get(&model);
        let loaded = studio.host.transcriber.loaded_model().as_deref() == Some(model.as_str());
        let load = if loaded {
            0.0
        } else {
            learned.load.unwrap_or(0.5 + megabytes / 400.0)
        };
        let per_window = learned
            .per_unit
            .unwrap_or(0.3 + megabytes * WINDOW_SECONDS_PER_MB);
        self.pace = Pace::new(vec![
            (Stage::Reading, 0.2 + request.window as f32 / 400.0),
            (Stage::Loading, load),
            (Stage::Working, windows * per_window),
        ]);
        self.subject = Some(Subject {
            start: clip.start,
            speed: clip.speed,
            look: self.look(),
            model,
            windows,
        });
        self.running = true;
        self.message.clear();
        let epoch = crate::host::project_epoch();
        let stop = Arc::new(AtomicBool::new(false));
        self.stop = Arc::clone(&stop);
        let stopped = Arc::clone(&stop);
        spawn_long_in_project(
            move || {
                // Cancelled while it waited its turn on the lane.
                if stop.load(Ordering::Acquire) {
                    return Err(Halt::Cancelled);
                }
                // A report lands, on the window's thread, only while this
                // run has not been stopped: after a Cancel the sheet's bar
                // may be a newer run's.
                let halted = Arc::clone(&stop);
                let report = move |stage: JobStage| {
                    let halted = Arc::clone(&halted);
                    on_ui_in_project(epoch, move |studio, _, _| {
                        if halted.load(Ordering::Acquire) {
                            return;
                        }
                        studio.handle(Msg::Captions(CaptionsMsg::Progress(stage)));
                    });
                };
                // In a process of its own where the machine can start one:
                // whisper failing there costs the captions one run and never
                // the editor (#673, #736, #715). CONCAT_TRANSCRIBE_IN_PROCESS
                // keeps it here, as it always was, and so does a phone. The
                // worker is stopped by this run's flag, as a run here is.
                #[cfg(not(target_os = "ios"))]
                if std::env::var_os("CONCAT_TRANSCRIBE_IN_PROCESS").is_none()
                    && let Ok(program) = std::env::current_exe()
                    && let Some(heard) = concat_speech::apart::transcribe(
                        &program,
                        &dirs,
                        &request,
                        &stop,
                        report.clone(),
                    )
                {
                    return heard;
                }
                // No worker: here, through the shared transcriber, stopped
                // by this run's flag alone.
                transcriber.transcribe_stopped_by(&dirs, &request, stop, report)
            },
            move |studio, _, _, result| {
                // A run Cancel stopped, ended anyway or ended after a newer
                // one began: nothing of it lands, and the newer run's state
                // is not touched.
                if stopped.load(Ordering::Acquire) {
                    return;
                }
                studio.handle(Msg::Captions(CaptionsMsg::Finished(result)))
            },
        );
    }

    /// Whether the model the sheet has chosen hears only English.
    fn english_only(&self, studio: &Studio) -> bool {
        installed(&studio.settings.transcribers)
            .get(self.model)
            .is_some_and(|model| concat_speech::transcribe::english_only(&model.id))
    }

    /// The sheet's language list: "Auto-detect", then every language
    /// whisper knows by its own name. An English-only model hears English
    /// and nothing else, so its list is English alone, and is not a choice.
    /// Empty while the sheet is closed, which is most of the time.
    pub fn language_rows(&self, studio: &Studio) -> Vec<slint::SharedString> {
        if !self.open && !self.shown {
            return Vec::new();
        }
        if self.english_only(studio) {
            return vec![ENGLISH.into()];
        }
        std::iter::once(t("captions.autoDetect").into())
            .chain(
                concat_speech::transcribe::LANGUAGES
                    .iter()
                    .map(|(_, name)| (*name).into()),
            )
            .collect()
    }

    /// The sheet as Slint shows it.
    pub fn data(&self, studio: &Studio) -> CaptionsSheetData {
        let sources = if self.open || self.shown {
            sources(studio)
        } else {
            Vec::new()
        };
        let source = self
            .subject_clip(studio, &sources)
            .and_then(|id| sources.iter().position(|source| source.id == id))
            .map_or(-1, |index| index as i32);
        let labels: Vec<slint::SharedString> = sources
            .into_iter()
            .map(|source| source.label.into())
            .collect();
        let english_only = self.english_only(studio);
        CaptionsSheetData {
            open: self.open,
            from_voice: self.from_voice,
            sources: std::rc::Rc::new(slint::VecModel::from(labels)).into(),
            source,
            text: self.text.as_str().into(),
            model: self.model as i32,
            language: if english_only {
                0
            } else {
                language_row(self.language.as_deref()) as i32
            },
            language_fixed: english_only,
            placement: self.placement as i32,
            size: self.size as i32,
            length: self.length.unwrap_or(SHORT_RUNS) as i32,
            effect: self.effect as i32,
            keywords: self.keywords,
            running: self.running,
            progress: self.pace.floor,
            ceiling: self.pace.ceiling,
            step: self.pace.step,
            left: self.pace.left,
            stage: match self.pace.stage() {
                Some(Stage::Loading) => t("captions.loadingTheModel"),
                Some(Stage::Working) => t("captions.transcribing"),
                _ => t("captions.readingTheSound"),
            }
            .into(),
            ready: !installed(&studio.settings.transcribers).is_empty(),
            message: crate::messages::localize(&self.message).into(),
        }
    }
}

/// English, as the language list names it.
const ENGLISH: &str = "English";

/// The language list's row for `code`: 0, "Auto-detect", for none and
/// for a code the list does not have.
fn language_row(code: Option<&str>) -> usize {
    code.and_then(|code| {
        concat_speech::transcribe::LANGUAGES
            .iter()
            .position(|(known, _)| *known == code)
    })
    .map_or(0, |index| index + 1)
}

/// The language the sheet opens on, given the one `remembered` from the
/// last pick, whether a pick was ever made (`chosen`, Auto-detect counts)
/// and the `interface`'s locale code: the remembered language while the
/// list still has it, whisper's own ear after Auto-detect or a code the
/// list has lost, and before any pick at all Vietnamese in a Vietnamese
/// window, so its first captions are asked for in Vietnamese rather than
/// left to whisper to guess.
fn opening_language(remembered: Option<&str>, chosen: bool, interface: &str) -> Option<String> {
    if let Some(code) = remembered {
        return (language_row(Some(code)) > 0).then(|| code.to_owned());
    }
    (!chosen && vietnamese(interface)).then(|| "vi".to_owned())
}

/// Whether the `interface`'s locale code is Vietnamese.
fn vietnamese(interface: &str) -> bool {
    interface
        .split(['-', '_'])
        .next()
        .is_some_and(|language| language.eq_ignore_ascii_case("vi"))
}

/// The language an agent's clip is heard in when its caller names none,
/// given what the sheet `remembered`, whether a pick was ever made and the
/// `interface`'s locale code: Vietnamese in a Vietnamese window whatever
/// the sheet last asked for - a clip there is Vietnamese unless the person
/// says otherwise, and an agent told so names the language - and in any
/// other window the language the sheet would open on.
fn agents_language(remembered: Option<&str>, chosen: bool, interface: &str) -> Option<String> {
    if vietnamese(interface) {
        return Some("vi".to_owned());
    }
    opening_language(remembered, chosen, interface)
}

/// Brings what the window's servers hear a clip with, when their caller
/// names no speech model or no language, up to date: the transcriber
/// chosen in Settings, and [`agents_language`]. Called as a server starts
/// and wherever one of the choices it is made of changes, so a server
/// started long before hears with the window's choices of the moment.
pub fn share_hearing(studio: &Studio) {
    studio.host.hearing.set(concat_api::Hearing {
        model: studio.prefs.transcriber_model.clone(),
        language: agents_language(
            studio.prefs.caption_language.as_deref(),
            studio.prefs.caption_language_chosen,
            &crate::i18n::current(),
        ),
    });
}

/// Brings what the window's servers place an agent's captions in up to
/// date with the sheet: the look it sets captions in ([`caption_base`]),
/// the font a preset brings installed only once captions are placed in
/// it; and with `sheet`, whose rows only the sheet knows and so only the
/// sheet passes, where it places them, how large, how much each holds,
/// their word effect and whether sales words are picked out. The rest of
/// the window passes `None` and leaves those as the sheet last said -
/// until it says, the rows it opens on, which are the API's own. Called as
/// a server starts and wherever one of the choices changes, so a server
/// started long before places captions as the sheet would at the moment;
/// what the caller names still wins.
pub fn share_captioning(studio: &Studio, sheet: Option<&CaptionsPane>) {
    let mut captioning = studio.host.captioning.get();
    if let Some(sheet) = sheet {
        let (offset_y, font_size) = sheet.look();
        captioning.offset_y = Some(offset_y);
        captioning.font_size = Some(font_size);
        captioning.length = Some(Length::from_row(sheet.length.unwrap_or(SHORT_RUNS)));
        captioning.effect = Some(WordEffect::from_row(sheet.effect));
        captioning.keywords = Some(sheet.keywords);
    }
    (captioning.style, captioning.font) = base_look(studio);
    studio.host.captioning.set(captioning);
}

/// Length's row for a short run of words: what the sheet opens on the
/// first time.
const SHORT_RUNS: usize = 1;

/// What the sheet's switch for sales words picks out of `captions`, cut in
/// order from one line, while it is `on`: each one's sales words and
/// prices, found in the whole line (see
/// [`concat_host::captions::sales_words_across`]). Nothing while it is off.
fn picked_out(on: bool, captions: &[&str]) -> Vec<Vec<std::ops::Range<usize>>> {
    if on {
        concat_host::captions::sales_words_across(captions)
    } else {
        vec![Vec::new(); captions.len()]
    }
}

/// The language at row `index` of the list; `None` for "Auto-detect" and
/// for a row past its end.
fn language_at(index: i32) -> Option<String> {
    usize::try_from(index)
        .ok()
        .and_then(|row| row.checked_sub(1))
        .and_then(|row| concat_speech::transcribe::LANGUAGES.get(row))
        .map(|(code, _)| (*code).to_owned())
}

/// Imported cues keep the file's timing, including captions shorter than
/// generated speech segments. The title command applies the engine's minimum
/// clip duration where needed. `keywords` picks out each caption's sales
/// words and prices, as the sheet's switch says.
fn srt_commands(
    cues: Vec<srt::Cue>,
    look: (f64, f64),
    base: Option<&TextStyle>,
    effect: WordEffect,
    keywords: bool,
) -> Vec<Command> {
    let style = caption_look(look, base).style;
    let cues = cues
        .into_iter()
        .filter(|cue| !cue.text.trim().is_empty())
        .map(|cue| {
            let text = cue.text.trim().to_owned();
            let duration = cue.end - cue.start;
            let effects = effects_shared_by_length(effect, &style, &text, cue.start, duration);
            // A subtitle is a line of its own.
            let found = picked_out(keywords, &[text.as_str()])
                .pop()
                .unwrap_or_default();
            CaptionCue {
                start: cue.start,
                duration,
                runs: concat_host::captions::sales_word_runs(&style, &effects, &found),
                effects,
                text,
            }
        })
        .collect();
    place_captions(cues, look, base).into_iter().collect()
}

/// The lane an SRT export writes out.
struct ExportLane {
    track_id: String,
    /// Chosen as the lane with the most titles, not by a selected title.
    busiest: bool,
}

/// The lane whose titles are written out as captions: the selected
/// title's; or with no title selected, the lane with the most titles -
/// captions come many to a lane, a title card one or two, and nothing
/// else in the document tells them apart (see `srt::busiest_title_lane`).
/// None when the timeline has no title.
fn export_lane(studio: &Studio) -> Option<ExportLane> {
    let selected = studio
        .sole_selection()
        .and_then(|id| studio.clip(&id))
        .filter(|clip| clip.kind == ClipKind::Text)
        .map(|clip| clip.track_id.clone());
    match selected {
        Some(track_id) => Some(ExportLane {
            track_id,
            busiest: false,
        }),
        None => srt::busiest_title_lane(studio.timeline()).map(|track_id| ExportLane {
            track_id,
            busiest: true,
        }),
    }
}

/// The name an export is offered under: the project's, as one file name,
/// or "captions" with no project or no usable name.
fn file_stem(studio: &Studio) -> String {
    let name = studio
        .session
        .as_ref()
        .map(|session| session.settings().name)
        .unwrap_or_default();
    let stem: String = name
        .trim()
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let stem = stem.trim_matches(|c: char| c == '.' || c.is_whitespace());
    if stem.is_empty() {
        "captions".to_owned()
    } else {
        stem.to_owned()
    }
}

/// `name` in `dir`, or `name (2)`, `name (3)`... until nothing there is
/// written over.
fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(dot) if dot > 0 => (&name[..dot], &name[dot..]),
        _ => (name, ""),
    };
    (2..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|path| !path.exists())
        .unwrap_or(first)
}

/// [`CaptionsPane::subject_clip`] with the studio taken out: `selected`
/// the sole selection, `chosen_with` the selection when `clip` was chosen,
/// and `sounds` whether a clip is on the timeline with sound.
fn follow_selection(
    selected: Option<String>,
    chosen_with: Option<&str>,
    clip: Option<&str>,
    sounds: impl Fn(&str) -> bool,
) -> Option<String> {
    if let Some(selected) = selected.filter(|id| sounds(id))
        && Some(selected.as_str()) != chosen_with
    {
        return Some(selected);
    }
    clip.filter(|id| sounds(id)).map(str::to_owned)
}

/// A clip on the timeline whose voice can be captioned, as the sheet's
/// list shows it.
struct Source {
    id: String,
    label: String,
}

/// The clips on the current timeline that have sound, in the order they
/// play: an audio clip, or a video whose file has an audio stream.
fn sources(studio: &Studio) -> Vec<Source> {
    let project = studio.project();
    let mut clips: Vec<_> = studio
        .timeline()
        .clips
        .iter()
        .filter(|clip| studio.clip_has_sound(clip))
        .map(|clip| {
            let name = project
                .media_by_id(&clip.media_id)
                .map_or(clip.name.as_str(), |media| media.name.as_str());
            (clip.start, clip.id.clone(), name.to_owned())
        })
        .collect();
    clips.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    clips
        .into_iter()
        .map(|(start, id, name)| Source {
            id,
            label: source_label(&name, start),
        })
        .collect()
}

/// A clip as the list names it: its file and where it starts on the
/// timeline, so two clips of one file are told apart.
fn source_label(name: &str, start: f64) -> String {
    let seconds = start.max(0.0).floor() as u64;
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{name} · {hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{name} · {minutes}:{seconds:02}")
    }
}

/// The look captions are set in, before their own size and place: the
/// text preset picked on the sheet (`Preferences::caption_style`), with
/// the font it brings registered on the project in the same undo step;
/// or, for the plain preset or none, the look a title was kept as.
fn caption_base(studio: &Studio) -> (Option<TextStyle>, Option<Command>) {
    let (style, font) = base_look(studio);
    (style, font.and_then(|font| font.install()))
}

/// [`caption_base`] with its font not yet installed: what an agent's
/// captions are set in, the font put in place only when they are placed.
fn base_look(studio: &Studio) -> (Option<TextStyle>, Option<concat_api::CaptionFont>) {
    let picked = studio
        .prefs
        .caption_style
        .as_deref()
        .filter(|id| *id != "default")
        .and_then(|id| studio.text_presets.iter().find(|preset| preset.id == id));
    look_of(&studio.host.dirs, picked, studio.prefs.title_style.as_ref())
}

/// The look of the preset `picked` for captions, with the font it brings,
/// installed under `dirs` once it is asked for; or, with none picked, the
/// look a title was `kept` as.
fn look_of(
    dirs: &concat_host::AppDirs,
    picked: Option<&crate::presets::TextPreset>,
    kept: Option<&TextStyle>,
) -> (Option<TextStyle>, Option<concat_api::CaptionFont>) {
    match picked {
        Some(preset) => {
            let font = preset.font.is_some().then(|| {
                let (dirs, preset) = (dirs.clone(), preset.clone());
                concat_api::CaptionFont::new(move || crate::presets::install_font(&dirs, &preset))
            });
            (Some(preset.style.clone()), font)
        }
        None => (kept.cloned(), None),
    }
}

/// The preset the sheet shows as picked: the one remembered, while it is
/// still on the list, else the plain one.
pub fn caption_style_id(studio: &Studio) -> &str {
    studio
        .prefs
        .caption_style
        .as_deref()
        .filter(|id| studio.text_presets.iter().any(|preset| preset.id == *id))
        .unwrap_or("default")
}

/// Longest a caption line gets before it is wrapped: about what two lines
/// of broadcast subtitle hold, and what a reader takes in at a glance.
const CAPTION_CHARS: usize = 42;

/// A script as caption lines, sentence by sentence, each line with how
/// long it stays up: its reading time at [`CHARS_PER_SECOND`], held to one
/// second at least so a short word is not a flicker, and seven at most so
/// a long line does not hang. A line break in the script is a break the
/// author asked for; within a paragraph a sentence is a caption, and a
/// long sentence wraps at its words.
fn script_captions(text: &str) -> Vec<Vec<(String, f64)>> {
    text.lines()
        .flat_map(sentences)
        .map(|sentence| {
            wrap_caption(&sentence)
                .into_iter()
                .map(|line| {
                    let seconds =
                        (line.chars().count() as f64 / f64::from(CHARS_PER_SECOND)).clamp(1.0, 7.0);
                    (line, seconds)
                })
                .collect()
        })
        .collect()
}

/// The captions a script's `sentences` become (see [`script_captions`]),
/// one after another from `at`: in `style`, their words lit by `effect`
/// in turn, and while `keywords` is on their sales words and prices picked
/// out - found in the whole sentence, so a phrase its wrapping cuts in two
/// is picked out on both lines.
fn script_cues(
    sentences: Vec<Vec<(String, f64)>>,
    mut at: f64,
    effect: WordEffect,
    style: &TextStyle,
    keywords: bool,
) -> Vec<CaptionCue> {
    sentences
        .into_iter()
        .flat_map(|lines| {
            let texts: Vec<&str> = lines.iter().map(|(text, _)| text.as_str()).collect();
            let found = picked_out(keywords, &texts);
            lines.into_iter().zip(found)
        })
        .map(|((text, seconds), found)| {
            let effects = effects_shared_by_length(effect, style, &text, at, seconds);
            let cue = CaptionCue {
                start: at,
                duration: seconds,
                runs: concat_host::captions::sales_word_runs(style, &effects, &found),
                effects,
                text,
            };
            at += seconds;
            cue
        })
        .collect()
}

/// A paragraph's sentences. A full stop, question or exclamation mark ends
/// one when it is followed by space or by the end - so "3.5" and "e.g." hold
/// together - and the CJK marks end one on their own.
fn sentences(paragraph: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut chars = paragraph.chars().peekable();
    while let Some(ch) = chars.next() {
        current.push(ch);
        let ends = match ch {
            '。' | '！' | '？' => true,
            '.' | '!' | '?' => chars.peek().is_none_or(|next| next.is_whitespace()),
            _ => false,
        };
        if ends {
            let sentence = current.trim();
            if !sentence.is_empty() {
                out.push(sentence.to_owned());
            }
            current.clear();
        }
    }
    let rest = current.trim();
    if !rest.is_empty() {
        out.push(rest.to_owned());
    }
    out
}

/// A sentence in lines of at most [`CAPTION_CHARS`], broken between words;
/// a word longer than a line, or a run of CJK with no spaces, is broken
/// where it must be.
fn wrap_caption(sentence: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut line_chars = 0;
    for word in sentence.split_whitespace() {
        let word_chars = word.chars().count();
        if line_chars > 0 && line_chars + 1 + word_chars > CAPTION_CHARS {
            lines.push(std::mem::take(&mut line));
            line_chars = 0;
        }
        if word_chars > CAPTION_CHARS {
            let mut piece = String::new();
            for ch in word.chars() {
                piece.push(ch);
                if piece.chars().count() == CAPTION_CHARS {
                    lines.push(std::mem::take(&mut piece));
                }
            }
            line = piece;
            line_chars = line.chars().count();
            continue;
        }
        if line_chars > 0 {
            line.push(' ');
            line_chars += 1;
        }
        line.push_str(word);
        line_chars += word_chars;
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::{script_captions, source_label};

    #[test]
    fn imported_srt_preserves_short_cues_and_multiline_text() {
        let cues = concat_project::srt::parse(
            "1\n00:00:01,000 --> 00:00:01,100\nOlá\nAção\n\n2\n00:00:02,000 --> 00:00:03,000\nFim\n",
        ).unwrap();
        let commands = super::srt_commands(
            cues.clone(),
            (0.35, 0.04),
            None,
            super::WordEffect::None,
            false,
        );
        let mut editor = concat_project::Editor::new();
        editor
            .apply(concat_project::Command::Batch { commands })
            .unwrap();
        let exported = concat_project::srt::write(&concat_project::srt::title_cues(
            editor.project().active(),
            None,
        ));
        assert_eq!(concat_project::srt::parse(&exported).unwrap(), cues);
        assert!(editor.undo());
        assert!(editor.project().active().clips.is_empty());
        assert!(editor.redo());
        assert_eq!(
            concat_project::srt::title_cues(editor.project().active(), None).len(),
            2
        );
    }

    /// An agent's captions are set in the look the sheet sets its own in:
    /// the preset picked, else the look a title was kept as, else the plain
    /// one. The font a preset brings is put where the app keeps fonts only
    /// once captions are placed in it, never as the look is shared, and is
    /// registered then; a preset with no font brings none to register.
    #[test]
    fn an_agents_captions_take_the_sheets_look_and_its_font_once_placed() {
        use concat_project::model::TextStyle;
        let root = std::env::temp_dir().join(format!("concat-captioning-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dirs = concat_host::AppDirs::under(&root);
        // A preset of the person's own, as it travels: a folder with its
        // font inside.
        let folder = crate::presets::dir(&dirs).join("brand");
        std::fs::create_dir_all(&folder).expect("a preset's folder");
        std::fs::write(folder.join("Brand.ttf"), b"a font").expect("its font");
        std::fs::write(
            folder.join("preset.toml"),
            "id = \"studio.brand\"\nname = \"Brand\"\nfont = \"Brand.ttf\"\n\n\
             [style]\nfontFamily = \"Brand Sans\"\ncolor = \"#ffd400\"\n",
        )
        .expect("its file");
        let preset = crate::presets::user(&dirs)
            .into_iter()
            .next()
            .expect("the preset reads");
        let kept = TextStyle {
            font_family: "Kept Serif".to_owned(),
            ..TextStyle::default()
        };

        let (look, font) = super::look_of(&dirs, Some(&preset), Some(&kept));
        assert_eq!(look.as_ref(), Some(&preset.style), "the preset's look");
        assert_eq!(preset.style.font_family, "Brand Sans");
        let installed = crate::presets::fonts_dir(&dirs).join("Brand.ttf");
        assert!(!installed.exists(), "not installed as it is shared");
        let Some(concat_project::Command::AddFont { family, path }) =
            font.expect("the preset brings a font").install()
        else {
            panic!("its font installs");
        };
        assert_eq!(family, "Brand Sans");
        assert_eq!(std::path::Path::new(&path), installed);
        assert!(installed.is_file(), "installed once captions are placed");

        let fontless = crate::presets::TextPreset {
            font: None,
            ..preset.clone()
        };
        assert!(
            super::look_of(&dirs, Some(&fontless), Some(&kept))
                .1
                .is_none()
        );
        let (look, font) = super::look_of(&dirs, None, Some(&kept));
        assert_eq!(look, Some(kept), "the look a title was kept as");
        assert!(font.is_none());
        assert!(
            super::look_of(&dirs, None, None).0.is_none(),
            "the plain look"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The panel floats over a live editor: a clip with sound selected
    /// since the panel's clip was chosen is the one it shows and runs; a
    /// pick from its list holds until the selection moves again; and a
    /// chosen clip gone from the timeline is not run unseen.
    #[test]
    fn the_captioned_clip_follows_a_new_selection_of_a_clip_with_sound() {
        let sounds = |id: &str| ["a", "b", "c"].contains(&id);
        let follow = |selected: Option<&str>, chosen_with: Option<&str>, clip: Option<&str>| {
            super::follow_selection(selected.map(str::to_owned), chosen_with, clip, sounds)
        };
        // Opened on A, A still selected: A.
        assert_eq!(
            follow(Some("a"), Some("a"), Some("a")).as_deref(),
            Some("a")
        );
        // B selected on the timeline since: B.
        assert_eq!(
            follow(Some("b"), Some("a"), Some("a")).as_deref(),
            Some("b")
        );
        // C picked from the list with B selected: C, until the selection moves.
        assert_eq!(
            follow(Some("b"), Some("b"), Some("c")).as_deref(),
            Some("c")
        );
        // A title selected - no sound - leaves the choice alone.
        assert_eq!(
            follow(Some("t"), Some("b"), Some("c")).as_deref(),
            Some("c")
        );
        // The chosen clip deleted: nothing to run, rather than a clip unseen.
        assert_eq!(follow(None, None, Some("gone")), None);
    }

    /// Row 0 is "Auto-detect", and a language's row reads back as the
    /// same language; a code the list lacks, or a row past it, is heard.
    #[test]
    fn a_language_row_reads_back_as_its_code() {
        assert_eq!(super::language_row(None), 0);
        assert_eq!(super::language_row(Some("klingon")), 0);
        assert_eq!(super::language_at(0), None);
        assert_eq!(super::language_at(-1), None);
        assert_eq!(super::language_at(100_000), None);
        let row = super::language_row(Some("id"));
        assert!(row > 0);
        assert_eq!(super::language_at(row as i32).as_deref(), Some("id"));
        assert_eq!(
            concat_speech::transcribe::LANGUAGES[row - 1].1,
            "Bahasa Indonesia"
        );
    }

    /// A Vietnamese window opens the sheet on Vietnamese until a language
    /// is picked; a pick, Auto-detect included, is kept in any window, and
    /// any other window leaves an unpicked language to whisper.
    #[test]
    fn a_vietnamese_window_opens_on_vietnamese_until_a_language_is_picked() {
        use super::opening_language;
        assert_eq!(opening_language(None, false, "vi").as_deref(), Some("vi"));
        assert_eq!(
            opening_language(Some("en"), true, "vi").as_deref(),
            Some("en")
        );
        assert_eq!(
            opening_language(Some("en"), false, "vi").as_deref(),
            Some("en")
        );
        assert_eq!(opening_language(None, false, "en"), None);
        assert_eq!(opening_language(None, false, "pt-BR"), None);
        // Auto-detect picked in a Vietnamese window stays Auto-detect.
        assert_eq!(opening_language(None, true, "vi"), None);
        // A code whisper's list has lost is heard, not swapped for the
        // window's language.
        assert_eq!(opening_language(Some("klingon"), true, "vi"), None);
        assert_eq!(
            opening_language(Some("id"), true, "en").as_deref(),
            Some("id")
        );
    }

    /// An agent's clip is heard in Vietnamese in a Vietnamese window
    /// whatever the sheet last asked for, Auto-detect included; any other
    /// window hears it in the language the sheet would open on.
    #[test]
    fn an_agents_clip_is_heard_in_vietnamese_in_a_vietnamese_window() {
        use super::agents_language;
        for (remembered, chosen) in [(None, false), (Some("en"), true), (None, true)] {
            assert_eq!(
                agents_language(remembered, chosen, "vi").as_deref(),
                Some("vi"),
                "{remembered:?}"
            );
        }
        assert_eq!(agents_language(None, false, "vi_VN").as_deref(), Some("vi"));
        assert_eq!(
            agents_language(Some("id"), true, "en").as_deref(),
            Some("id")
        );
        assert_eq!(agents_language(None, false, "en"), None);
    }

    /// A subtitle file read in with a word effect chosen gives each caption
    /// the effect, keyed over its own words; with none, no effect.
    #[test]
    fn imported_subtitles_carry_the_word_effect_chosen() {
        use concat_project::Command;
        let cues = vec![concat_project::srt::Cue {
            start: 2.0,
            end: 4.0,
            text: "Mua ngay hôm nay".to_owned(),
        }];
        let placed = |effect| {
            let commands = super::srt_commands(cues.clone(), (0.35, 0.04), None, effect, false);
            match commands.first() {
                Some(Command::PlaceCaptions { cues, .. }) => cues[0].effects.clone(),
                other => panic!("captions placed: {other:?}"),
            }
        };
        let lit = placed(super::WordEffect::Highlight);
        assert_eq!(lit.len(), 1);
        assert_eq!(lit[0].id, concat_host::captions::WORD_HIGHLIGHT);
        assert_eq!(lit[0].keys["word"].len(), 5, "four words and the end");
        assert!(placed(super::WordEffect::None).is_empty());
    }

    /// A subtitle file read in with the sales words switch on picks out
    /// each caption's sales words and prices, in a colour apart from the
    /// one its word effect lights words in; with the switch off, none.
    #[test]
    fn imported_subtitles_pick_out_sales_words_when_asked() {
        use concat_project::Command;
        use concat_project::word_look::accent;
        let cues = vec![concat_project::srt::Cue {
            start: 2.0,
            end: 4.0,
            text: " Giảm giá 50% hôm nay ".to_owned(),
        }];
        let placed = |effect, keywords| {
            let commands = super::srt_commands(cues.clone(), (0.35, 0.04), None, effect, keywords);
            match commands.first() {
                Some(Command::PlaceCaptions { cues, .. }) => cues[0].clone(),
                other => panic!("captions placed: {other:?}"),
            }
        };
        let plain = placed(super::WordEffect::None, true);
        let spans: Vec<(usize, usize)> =
            plain.runs.iter().map(|run| (run.start, run.end)).collect();
        assert_eq!(spans, [(0, 8), (9, 12), (13, 20)], "over the trimmed words");
        let style = super::caption_look((0.35, 0.04), None).style;
        assert!(
            plain
                .runs
                .iter()
                .all(|run| run.style == accent(&style, &[]))
        );
        let lit = placed(super::WordEffect::Karaoke, true);
        assert_eq!(lit.runs[0].style, accent(&style, &lit.effects));
        assert_ne!(lit.runs[0].style.color, plain.runs[0].style.color);
        assert!(placed(super::WordEffect::None, false).runs.is_empty());
    }

    /// Each caption's picked-out words, as the text they run over.
    fn picked_parts(cues: &[concat_project::model::CaptionCue]) -> Vec<Vec<String>> {
        cues.iter()
            .map(|cue| {
                cue.runs
                    .iter()
                    .map(|run| {
                        cue.text
                            .chars()
                            .skip(run.start)
                            .take(run.end - run.start)
                            .collect()
                    })
                    .collect()
            })
            .collect()
    }

    /// Voice captions with the sales words switch on pick out a phrase
    /// Length cuts between captions in every caption that holds a part of
    /// it - one word a caption, or short runs - as a whole line does, each
    /// in the accent its own word effect leaves; with the switch off, none.
    #[test]
    fn voice_captions_pick_out_a_sales_phrase_length_cuts_in_two() {
        use concat_project::word_look::accent;
        let style = super::caption_look((0.35, 0.04), None).style;
        let placed = |text: &str, length: usize, effect, keywords| {
            let line = super::Heard {
                start: 0.0,
                end: 4.0,
                text: text.to_owned(),
                words: Vec::new(),
            };
            let length = super::Length::from_row(length);
            super::heard_cues(&[line], 10.0, 1.0, length, effect, &style, keywords)
        };
        let texts = |cues: &[concat_project::model::CaptionCue]| -> Vec<String> {
            cues.iter().map(|cue| cue.text.clone()).collect()
        };

        let words = placed("Giảm giá 50%, mua ngay", 2, super::WordEffect::None, true);
        assert_eq!(texts(&words), ["Giảm", "giá", "50%,", "mua", "ngay"]);
        assert_eq!(
            picked_parts(&words),
            [["Giảm"], ["giá"], ["50%"], ["mua"], ["ngay"]]
        );

        let line = "Hôm nay shop giảm giá cực sốc";
        let short = placed(line, 1, super::WordEffect::Karaoke, true);
        assert_eq!(texts(&short), ["Hôm nay shop giảm", "giá cực sốc"]);
        assert_eq!(picked_parts(&short), [vec!["Hôm nay", "giảm"], vec!["giá"]]);
        for cue in &short {
            assert!(
                cue.runs
                    .iter()
                    .all(|run| run.style == accent(&style, &cue.effects))
            );
        }
        let whole = placed(line, 0, super::WordEffect::None, true);
        assert_eq!(picked_parts(&whole), [["Hôm nay", "giảm giá"]]);

        let off = placed(line, 2, super::WordEffect::None, false);
        assert!(off.iter().all(|cue| cue.runs.is_empty()));
    }

    /// A script's sentence wrapped onto two lines picks out a sales phrase
    /// the wrap cuts in two on both lines, with the switch on; with it off,
    /// none.
    #[test]
    fn a_script_picks_out_a_sales_phrase_its_wrap_cuts_in_two() {
        let style = super::caption_look((0.35, 0.04), None).style;
        let script = "Cả nhà ơi hôm nay shop mình xả kho, giảm giá cực sốc cho mọi người.";
        let placed = |keywords| {
            super::script_cues(
                script_captions(script),
                2.0,
                super::WordEffect::None,
                &style,
                keywords,
            )
        };
        let cues = placed(true);
        let texts: Vec<&str> = cues.iter().map(|cue| cue.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "Cả nhà ơi hôm nay shop mình xả kho, giảm",
                "giá cực sốc cho mọi người."
            ]
        );
        assert_eq!(
            picked_parts(&cues),
            [vec!["hôm nay", "xả kho", "giảm"], vec!["giá"]]
        );
        assert_eq!(cues[1].start, 2.0 + cues[0].duration, "one after another");
        assert!(placed(false).iter().all(|cue| cue.runs.is_empty()));
    }

    #[test]
    fn imported_srt_ignores_empty_captions() {
        let cues = vec![concat_project::srt::Cue {
            start: 0.0,
            end: 1.0,
            text: "  ".into(),
        }];
        assert!(
            super::srt_commands(cues, (0.35, 0.04), None, super::WordEffect::None, false)
                .is_empty()
        );
    }

    /// A clip in the voice list is its file and where it starts, in
    /// minutes and seconds, with hours once there are any.
    #[test]
    fn a_voice_is_named_by_its_file_and_where_it_starts() {
        assert_eq!(source_label("Interview.mp4", 0.0), "Interview.mp4 · 0:00");
        assert_eq!(source_label("Interview.mp4", 72.9), "Interview.mp4 · 1:12");
        assert_eq!(source_label("Talk.wav", 3_725.0), "Talk.wav · 1:02:05");
        assert_eq!(source_label("Talk.wav", -1.0), "Talk.wav · 0:00");
    }

    /// A script becomes one caption per sentence, a hand line break is
    /// kept, a long sentence wraps at its words, and each line is held for
    /// its reading time within one to seven seconds.
    #[test]
    fn a_script_is_cut_into_readable_lines() {
        let lines = script_captions(
            "Hello there. This is version 3.5, mind!\n\nA sentence that runs on for far \
             longer than a caption line has any business running on for. Ok?",
        )
        .concat();
        let text: Vec<&str> = lines.iter().map(|(line, _)| line.as_str()).collect();
        assert_eq!(
            text,
            [
                "Hello there.",
                "This is version 3.5, mind!",
                "A sentence that runs on for far longer",
                "than a caption line has any business",
                "running on for.",
                "Ok?",
            ]
        );
        assert!(
            lines
                .iter()
                .all(|(_, seconds)| (1.0..=7.0).contains(seconds))
        );
        assert_eq!(lines[0].1, 1.0);
        assert!(lines[2].1 > lines[0].1);
        assert!(script_captions("  \n ").is_empty());
        assert_eq!(script_captions("你好。再见！").len(), 2);
    }
}
