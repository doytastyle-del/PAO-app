// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors
//! Fonts, and the styled words of a title.

use super::*;

impl Studio {
    // ── fonts ──

    /// The families a title can be set in, in the order the picker shows
    /// them: the bundled face; then the user's own - the project's fonts
    /// and the app's installed ones, once each, in alphabetical order; then
    /// the system's, likewise, less any already listed.
    pub fn font_families(&self) -> Vec<String> {
        let mut out = vec![concat_text::BUNDLED_FAMILY.to_owned()];
        let mut own: Vec<String> = self
            .installed_fonts
            .iter()
            .map(|(family, _)| family.clone())
            .chain(
                self.session
                    .as_ref()
                    .map(|session| session.project().fonts.clone())
                    .unwrap_or_default()
                    .into_iter()
                    .map(|font| font.family),
            )
            .filter(|family| !family.is_empty())
            .collect();
        own.sort_by_cached_key(|family| family.to_lowercase());
        own.dedup();
        let mut held: std::collections::HashSet<String> = out
            .iter()
            .map(|family| family.to_ascii_lowercase())
            .collect();
        for family in own.into_iter().chain(self.system_fonts.iter().cloned()) {
            if held.insert(family.to_ascii_lowercase()) {
                out.push(family);
            }
        }
        out
    }

    /// What [`Studio::font_families`] is made of, hashed: the same number
    /// for the same list, without building it.
    pub(super) fn fonts_fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.installed_fonts.hash(&mut hasher);
        if let Some(session) = &self.session {
            for font in &session.project().fonts {
                font.family.hash(&mut hasher);
            }
        }
        self.system_fonts.hash(&mut hasher);
        hasher.finish()
    }

    /// The machine's families have been read; see `system_fonts`.
    pub fn system_fonts_known(&mut self, families: Vec<String>) {
        self.system_fonts = families;
    }

    /// Font files the user picked: each is copied to the app's own folder,
    /// so it is there next session and for every project, and registered
    /// on this project; the selected title is set in the first of them.
    pub fn import_fonts(&mut self, paths: Vec<std::path::PathBuf>) {
        log::debug!("fonts: importing {} file(s)", paths.len());
        let mut first: Option<String> = None;
        for path in paths {
            let families = concat_text::families_in(&path);
            let file_name = crate::studio::file_name_of(&path.to_string_lossy());
            if families.is_empty() {
                log::warn!(
                    "fonts: {file_name} was picked as a font and holds none; it is not imported"
                );
                self.notify(&tf("studio.notAFont", &[&path.display()]), true);
                continue;
            }
            let Some(installed) = presets::install_font_file(&self.host.dirs, &path) else {
                log::warn!(
                    "fonts: {file_name} could not be copied into Concat's fonts; it is not imported"
                );
                self.notify(&tf("studio.notAFont", &[&path.display()]), true);
                continue;
            };
            log::info!("fonts: imported {file_name} · {}", families.join(", "));
            let file = installed.to_string_lossy().into_owned();
            for family in families {
                if !self.installed_fonts.iter().any(|(held, _)| *held == family) {
                    self.installed_fonts.push((family.clone(), file.clone()));
                }
                self.ensure_font(&family);
                first.get_or_insert(family);
            }
        }
        if let Some(family) = first {
            self.notify(&tf("studio.fontImported", &[&family]), false);
            if self.sole_selection().is_some() {
                self.clip_set_text(ClipTextField::FontFamily, &family);
                self.clip_commit();
            }
        }
    }

    /// Registers the file behind one of the app's installed families on the
    /// project, once, so the painter - which reads a project's fonts and
    /// the system's, and nothing else - finds it. Nothing for a family the
    /// project already carries, or one that is not the app's to register.
    pub(super) fn ensure_font(&mut self, family: &str) {
        let family = family.trim().trim_matches('"');
        let carried = self.session.as_ref().is_some_and(|session| {
            session
                .project()
                .fonts
                .iter()
                .any(|font| font.family == family)
        });
        if carried {
            return;
        }
        let Some((_, path)) = self.installed_fonts.iter().find(|(held, _)| held == family) else {
            return;
        };
        let (family, path) = (family.to_owned(), path.clone());
        self.apply(Command::AddFont { family, path });
    }

    pub fn clip_set_colour(&mut self, field: ClipTextField, value: slint::Color) {
        if field == ClipTextField::Color
            && let Some((id, start, end)) = self.styled_words()
        {
            let patch = model::RunStyle {
                color: Some(hex_of(value)),
                ..model::RunStyle::default()
            };
            self.style_words(&id, start, end, &patch);
            return;
        }
        // A caption's colours are its lane's: every caption's.
        let ids = self.style_targets();
        if ids.is_empty() {
            return;
        }
        self.commit_targets = ids.clone();
        self.begin_echo();
        for id in ids {
            let Some(clip) = self.echo_clip_mut(&id) else {
                continue;
            };
            if clip.kind != model::ClipKind::Text {
                continue;
            }
            let text = clip.text.get_or_insert_with(TextStyle::default);
            match field {
                ClipTextField::Color => text.color = hex_of(value),
                ClipTextField::StrokeColor => text.stroke_color = hex_rgba(value),
                ClipTextField::Background => text.background = hex_with_alpha(value),
                _ => {}
            }
        }
    }

    /// One of a shape's colours from the Shape section: 0 the fill, 1 the
    /// blend's second colour, 2 the outline - a line's own colour - and 3
    /// the shadow. Each keeps its alpha.
    pub fn clip_shape_colour(&mut self, which: i32, value: slint::Color) {
        let ids = self.edit_targets();
        if ids.is_empty() {
            return;
        }
        self.commit_targets = ids.clone();
        self.begin_echo();
        let hex = crate::format::hex_rgba(value);
        for id in ids {
            let Some(clip) = self.echo_clip_mut(&id) else {
                continue;
            };
            if clip.kind != model::ClipKind::Shape {
                continue;
            }
            let shape = clip.shape.get_or_insert_with(model::ShapeStyle::default);
            match which {
                0 => shape.fill = hex.clone(),
                1 => {
                    shape
                        .gradient
                        .get_or_insert_with(model::ShapeGradient::default)
                        .color = hex.clone();
                }
                2 => shape.stroke = hex.clone(),
                3 => {
                    shape
                        .shadow
                        .get_or_insert_with(model::ShapeShadow::default)
                        .color = hex.clone()
                }
                _ => {}
            }
        }
    }

    // ── styled words ──
    //
    // A title is one look, and over it some of its words can wear their
    // own: drag over them in the Text tab's box and the colour, B/I/U/S
    // and size go on those words alone, the way After Effects recolours
    // a dragged-over word. They are runs on the title's style, kept
    // with the words as they are typed; see `concat_project::runs`.

    /// The text box's selection, from the box: where its anchor and its
    /// cursor are, as bytes into its words. A selection with nothing in it
    /// - a caret - styles the whole title again.
    pub fn select_words(&mut self, anchor: i32, cursor: i32) {
        let Some(id) = self.sole_selection() else {
            self.words = None;
            return;
        };
        let Some(content) = self
            .clip(&id)
            .filter(|clip| clip.kind == model::ClipKind::Text)
            .and_then(|clip| clip.text.as_ref())
            .map(|text| text.content.clone())
        else {
            self.words = None;
            return;
        };
        let (anchor, cursor) = (char_at(&content, anchor), char_at(&content, cursor));
        let (start, end) = (anchor.min(cursor), anchor.max(cursor));
        self.words = (start < end).then_some((id, start, end));
    }

    /// The selected words the styling controls are aimed at, while there
    /// are some on the title still selected alone: (clip, start, end) in
    /// characters, clamped to its words.
    pub(super) fn styled_words(&self) -> Option<(String, usize, usize)> {
        let (id, start, end) = self.words.as_ref()?;
        if self.sole_selection().as_deref() != Some(id.as_str()) {
            return None;
        }
        let text = self
            .clip(id)
            .filter(|clip| clip.kind == model::ClipKind::Text)?
            .text
            .as_ref()?;
        let count = text.char_count();
        let (start, end) = ((*start).min(count), (*end).min(count));
        (start < end).then(|| (id.clone(), start, end))
    }

    /// What a typography control means for some words: the override it
    /// lays on them, or none for a control that is the whole title's -
    /// its outline, its box, its alignment. A size is kept relative to the
    /// title's, so the words stay bigger by as much when the title grows.
    pub(super) fn word_patch(
        &self,
        id: &str,
        field: ClipField,
        value: f64,
    ) -> Option<model::RunStyle> {
        let mut patch = model::RunStyle::default();
        match field {
            ClipField::FontSize => {
                let size = self.clip(id)?.text.as_ref()?.font_size.max(0.005);
                patch.font_scale = Some(value.clamp(0.01, 0.5) / size);
            }
            ClipField::FontWeight => patch.font_weight = Some(value.clamp(100.0, 900.0)),
            ClipField::Italic => patch.italic = Some(value != 0.0),
            ClipField::Underline => patch.underline = Some(value != 0.0),
            ClipField::Strikethrough => patch.strikethrough = Some(value != 0.0),
            _ => return None,
        }
        Some(patch)
    }

    /// Lays `patch` over the characters `start..end` of a title, on the
    /// echo, for the inspector's commit to land as one step.
    pub(super) fn style_words(
        &mut self,
        id: &str,
        start: usize,
        end: usize,
        patch: &model::RunStyle,
    ) {
        self.commit_targets = vec![id.to_owned()];
        self.begin_echo();
        if let Some(text) = self.echo_clip_mut(id).and_then(|clip| clip.text.as_mut()) {
            text.style_range(start, end, patch);
        }
    }

    /// The selected words back in the title's own look.
    pub fn reset_words(&mut self) {
        let Some((id, start, end)) = self.styled_words() else {
            return;
        };
        self.commit_targets = vec![id.clone()];
        self.begin_echo();
        if let Some(text) = self.echo_clip_mut(&id).and_then(|clip| clip.text.as_mut()) {
            text.clear_range(start, end);
        }
        self.clip_commit();
    }

    /// The selected title's look becomes the one new titles start from,
    /// and the one generated captions are set in: its family, weight,
    /// colours, stroke, shadow and background, never its words. Kept in
    /// the preferences, so it outlives the project.
    /// https://github.com/jub0t/Concat/issues/224
    pub fn use_title_style_for_new(&mut self) {
        let Some(mut style) = self
            .edit_targets()
            .first()
            .and_then(|id| self.clip(id))
            .filter(|clip| clip.kind == model::ClipKind::Text)
            .and_then(|clip| clip.text.clone())
        else {
            return;
        };
        // The words are this title's own, and so are the looks of some of
        // them: a run says nothing about another title's words.
        style.content.clear();
        style.runs.clear();
        self.prefs.title_style = Some(style);
        self.prefs.save(&self.host.dirs);
        // Captions in the plain look are set in it, an agent's too.
        crate::panes::captions::share_captioning(self, None);
        self.notify(&t("textPanel.newTitlesUseThisStyle"), false);
    }

    /// The inspector's gesture is over: what differs between the echo and
    /// the session becomes commands, as one batch.
    /// An inspector control changed something on the echo and wants it
    /// committed. Held, not applied: a knob commits on every move, and the
    /// command, the mix and the publish happen once the moves pause. The
    /// monitor follows the echo in the meantime.
    pub fn clip_commit(&mut self) {
        self.commit_pending = true;
        self.request_preview();
        self.commit_timer.start(
            slint::TimerMode::SingleShot,
            std::time::Duration::from_millis(120),
            || {
                crate::host::Shell::with(|shell, app| {
                    shell.studio.borrow_mut().flush_commit();
                    shell.studio.borrow().publish(&app, &shell.models);
                });
            },
        );
    }

    /// Lands the held commit now, if there is one. Called before anything
    /// that would drop the echo it lives on - a command from elsewhere, an
    /// undo, a gesture on the lanes or the stage.
    pub fn flush_commit(&mut self) {
        if !self.commit_pending {
            return;
        }
        self.commit_pending = false;
        self.commit_timer.stop();
        self.commit_now();
    }

    pub(super) fn commit_now(&mut self) {
        // The clips the echo was written for, whatever is selected now; see
        // `commit_targets`. The selection is the fallback for a commit asked
        // for with nothing written, which has nothing to land anyway.
        let mut ids = std::mem::take(&mut self.commit_targets);
        if ids.is_empty() {
            ids = self.sole_selection().into_iter().collect();
        }
        let Some(echo) = self.echo.take() else {
            return;
        };
        let mut commands = Vec::new();
        for id in &ids {
            let (Some(after), Some(before)) = (
                echo.active().clip(id),
                self.session
                    .as_ref()
                    .and_then(|session| session.project().active().clip(id)),
            ) else {
                continue;
            };
            commands.extend(clip_edit_commands(id, before, after, self.prefs.magnetic()));
        }
        if commands.is_empty() {
            return;
        }
        commands.extend(lane_looks_follow(&ids, self.timeline(), echo.active()));
        // One undo step per gesture, not per pointer move: a commit that
        // changes the same things on the same clips as the last, within a
        // moment of it, folds into the last one's step. The editor does the
        // folding; this decides when a pause is long enough to be a new
        // gesture on the same knob.
        let key = format!("{}:{}", ids.join("+"), commit_key(&commands));
        let now = std::time::Instant::now();
        let continues = self
            .last_commit
            .as_ref()
            .is_some_and(|(last, at)| *last == key && now.duration_since(*at).as_millis() < 900);
        if !continues && let Some(session) = self.session.as_mut() {
            session.end_gesture();
        }
        let command = match commands.len() {
            1 => commands.remove(0),
            _ => Command::Batch { commands },
        };
        self.apply_within(&key, command);
        self.last_commit = Some((key, now));
    }
}

/// The caption lanes' looks following a restyle of their captions, from
/// the timeline as it stands (`before`) to the echo's (`after`). A lane
/// follows when this edit changed the style of any of its captions among
/// `ids` - not their words, runs or place - and the edit is the lane's: the
/// batch `style_targets` makes of it, a selection of several, or a lane's
/// one caption; one caption of several edited alone leaves the look be.
/// The look then takes that caption's style, so the lane keeps one look,
/// captions laid on it later take this one, and `SetCaptionLook` suits the
/// highlight's colours and the sales words picked out to it again.
/// SetCaptionLook puts every caption of the lane at the look's height: the
/// look takes the height a lane's captions all stand at - its one caption,
/// or all of them moved together - and a caption placed elsewhere is put
/// back where it was, so a restyle moves none. Nothing for a lane whose
/// style did not change.
fn lane_looks_follow(ids: &[String], before: &Timeline, after: &Timeline) -> Vec<Command> {
    // A style as a lane's look holds it: without words or runs.
    let bare = |style: &TextStyle| TextStyle {
        content: String::new(),
        runs: Vec::new(),
        ..style.clone()
    };
    let mut lanes: Vec<&str> = Vec::new();
    let mut commands = Vec::new();
    for id in ids {
        let Some(clip) = after.clip(id) else {
            continue;
        };
        if lanes.contains(&clip.track_id.as_str()) {
            continue;
        }
        lanes.push(&clip.track_id);
        let (Some(style), Some(look)) = (
            clip.text.as_ref(),
            before
                .track(&clip.track_id)
                .and_then(|track| track.captions.as_ref()),
        ) else {
            continue;
        };
        let next_style = bare(style);
        // Restyled by this edit: any of its captions on the lane, since one
        // may have had the new style already.
        let restyled = ids.iter().any(|id| {
            let now = after
                .clip(id)
                .filter(|now| now.track_id == clip.track_id)
                .and_then(|now| now.text.as_ref());
            let was = before.clip(id).and_then(|was| was.text.as_ref());
            match (was, now) {
                (Some(was), Some(now)) => bare(was) != bare(now),
                (None, Some(_)) => true,
                _ => false,
            }
        });
        if !restyled {
            continue;
        }
        let heights: Vec<(&str, f64)> = after
            .clips
            .iter()
            .filter(|other| other.track_id == clip.track_id && other.kind == model::ClipKind::Text)
            .map(|other| (other.id.as_str(), other.offset_y))
            .collect();
        if ids.len() < 2 && heights.len() > 1 {
            continue;
        }
        // The lane's height as its captions show it: the one they all stand
        // at - a lane of one, or a lane moved as a whole, which leaves the
        // look's own behind - else the look's.
        let shared = heights.first().map(|(_, height)| *height).filter(|first| {
            heights
                .iter()
                .all(|(_, height)| (height - first).abs() < 1e-9)
        });
        let next = model::CaptionLook {
            style: next_style,
            offset_y: shared.unwrap_or(look.offset_y),
        };
        if next.style != look.style {
            let lane_height = next.offset_y;
            commands.push(Command::SetCaptionLook {
                track_id: clip.track_id.clone(),
                look: Some(next),
            });
            // SetCaptionLook puts every caption at the look's height, and a
            // restyle moves none: each caption placed elsewhere goes back
            // where it was, in the same step.
            for (id, height) in heights {
                if (height - lane_height).abs() > 1e-9 {
                    commands.push(Command::SetClipTransform {
                        clip_id: id.to_owned(),
                        scale: None,
                        offset_x: None,
                        offset_y: Some(height),
                        rotation: None,
                        stretch_x: None,
                        stretch_y: None,
                    });
                }
            }
        }
    }
    commands
}

#[cfg(test)]
mod tests {
    use super::*;
    use concat_project::model::CaptionCue;

    /// A caption lane of `texts`, one caption a second, and its id.
    fn lane(texts: &[&str]) -> (Timeline, String) {
        let cues = texts
            .iter()
            .enumerate()
            .map(|(index, text)| CaptionCue {
                start: index as f64,
                duration: 1.0,
                text: (*text).to_owned(),
                effects: Vec::new(),
                runs: Vec::new(),
            })
            .collect();
        let look = (
            concat_host::captions::CAPTION_OFFSETS[0],
            concat_host::captions::CAPTION_SIZES[1],
        );
        let place =
            concat_host::captions::place_captions(cues, look, None).expect("words to place");
        let mut editor = concat_project::Editor::new();
        editor.apply(place).expect("placed");
        let timeline = editor.project().active().clone();
        let id = timeline
            .tracks
            .iter()
            .find(|track| track.captions.is_some())
            .expect("a caption lane")
            .id
            .clone();
        (timeline, id)
    }

    /// `timeline` with caption `id` in `color`, moved to `offset_y`.
    fn restyled(timeline: &Timeline, id: &str, color: &str, offset_y: f64) -> Timeline {
        let mut after = timeline.clone();
        let clip = after.clip_mut(id).expect("the caption");
        clip.text.as_mut().expect("words").color = color.to_owned();
        clip.offset_y = offset_y;
        after
    }

    fn captions_on(timeline: &Timeline, lane: &str) -> Vec<String> {
        timeline
            .clips
            .iter()
            .filter(|clip| clip.track_id == lane)
            .map(|clip| clip.id.clone())
            .collect()
    }

    /// A lane of one caption restyled through it takes its look, so its
    /// picked-out words and its highlight are suited again; the caption
    /// stays at the height it was dragged to.
    #[test]
    fn a_lane_of_one_caption_follows_its_restyle() {
        let (before, lane_id) = lane(&["Giảm giá 50% hôm nay"]);
        let only = captions_on(&before, &lane_id).remove(0);
        let after = restyled(&before, &only, "#ffd60a", 0.12);
        let followed = lane_looks_follow(std::slice::from_ref(&only), &before, &after);
        let [
            Command::SetCaptionLook {
                track_id,
                look: Some(look),
            },
        ] = followed.as_slice()
        else {
            panic!("the lane's look does not follow");
        };
        assert_eq!(*track_id, lane_id);
        assert_eq!(look.style.color, "#ffd60a");
        assert!((look.offset_y - 0.12).abs() < 1e-9, "the caption stays put");
        assert!(look.style.content.is_empty() && look.style.runs.is_empty());
    }

    /// One caption of several restyled alone keeps its own look and leaves
    /// the lane's; the batch of them all moves the lane's, at the look's
    /// height where its captions stand at different ones.
    #[test]
    fn one_caption_of_several_keeps_the_lanes_look() {
        let (before, lane_id) = lane(&["Giảm giá", "mua ngay"]);
        let ids = captions_on(&before, &lane_id);
        let after = restyled(&before, &ids[0], "#ffd60a", 0.12);
        assert!(lane_looks_follow(&ids[..1], &before, &after).is_empty());
        let after = restyled(&after, &ids[1], "#ffd60a", 0.2);
        let lane_height = before
            .track(&lane_id)
            .and_then(|track| track.captions.as_ref())
            .expect("a look")
            .offset_y;
        let followed = lane_looks_follow(&ids, &before, &after);
        let Some(Command::SetCaptionLook {
            look: Some(look), ..
        }) = followed.first()
        else {
            panic!("the lane's look does not follow its batch");
        };
        assert!((look.offset_y - lane_height).abs() < 1e-9);
        let kept: Vec<(String, f64)> = lane_looks_follow(&ids, &before, &after)
            .into_iter()
            .filter_map(|command| match command {
                Command::SetClipTransform {
                    clip_id,
                    offset_y: Some(height),
                    ..
                } => Some((clip_id, height)),
                _ => None,
            })
            .collect();
        assert_eq!(
            kept,
            [(ids[0].clone(), 0.12), (ids[1].clone(), 0.2)],
            "each caption stays where it was put"
        );
        assert!(
            lane_looks_follow(&ids, &before, &before).is_empty(),
            "nothing changed"
        );
    }

    /// Captions of three lanes selected together and restyled: each lane
    /// takes the look, a lane of one caption with the caption where it was
    /// put, a lane of several at its look's height.
    #[test]
    fn lanes_restyled_together_each_follow() {
        let mut editor = concat_project::Editor::new();
        let look = (
            concat_host::captions::CAPTION_OFFSETS[0],
            concat_host::captions::CAPTION_SIZES[1],
        );
        for texts in [
            vec!["Giảm giá"],
            vec!["mua ngay"],
            vec!["Hôm nay", "chỉ 199k"],
        ] {
            let cues = texts
                .iter()
                .map(|text| CaptionCue {
                    start: 0.0,
                    duration: 1.0,
                    text: (*text).to_owned(),
                    effects: Vec::new(),
                    runs: Vec::new(),
                })
                .collect();
            let place = concat_host::captions::place_captions(cues, look, None).expect("words");
            editor.apply(place).expect("placed");
        }
        let before = editor.project().active().clone();
        let lanes: Vec<String> = before
            .tracks
            .iter()
            .filter(|track| track.captions.is_some())
            .map(|track| track.id.clone())
            .collect();
        assert_eq!(lanes.len(), 3, "a lane a placing");
        let first = captions_on(&before, &lanes[0]).remove(0);
        let second = captions_on(&before, &lanes[1]).remove(0);
        let partly = captions_on(&before, &lanes[2]).remove(0);
        let after = restyled(&before, &first, "#ffd60a", -0.3);
        let after = restyled(&after, &second, "#ffd60a", 0.2);
        let after = restyled(&after, &partly, "#ffd60a", 0.25);
        let ids = [first, second, partly];
        let followed: Vec<(String, f64)> = lane_looks_follow(&ids, &before, &after)
            .into_iter()
            .filter_map(|command| match command {
                Command::SetCaptionLook {
                    track_id,
                    look: Some(look),
                } => Some((track_id, look.offset_y)),
                _ => None,
            })
            .collect();
        assert_eq!(followed.len(), 3, "{followed:?}");
        assert_eq!(followed[0].0, lanes[0]);
        assert!((followed[0].1 + 0.3).abs() < 1e-9);
        assert_eq!(followed[1].0, lanes[1]);
        assert!((followed[1].1 - 0.2).abs() < 1e-9);
        let third_height = before
            .track(&lanes[2])
            .and_then(|track| track.captions.as_ref())
            .expect("a look")
            .offset_y;
        assert_eq!(followed[2].0, lanes[2]);
        assert!((followed[2].1 - third_height).abs() < 1e-9);
    }

    /// A colour set across a lane where its first caption had it already
    /// still moves the look: the others took it.
    #[test]
    fn a_lane_follows_when_any_of_its_captions_was_restyled() {
        let (placed, lane_id) = lane(&["Giảm giá", "mua ngay", "hôm nay"]);
        let ids = captions_on(&placed, &lane_id);
        let height = placed
            .track(&lane_id)
            .and_then(|track| track.captions.as_ref())
            .expect("a look")
            .offset_y;
        let before = restyled(&placed, &ids[0], "#ffd60a", height);
        let after = restyled(&before, &ids[1], "#ffd60a", height);
        let after = restyled(&after, &ids[2], "#ffd60a", height);
        let followed = lane_looks_follow(&ids, &before, &after);
        let [
            Command::SetCaptionLook {
                look: Some(look), ..
            },
        ] = followed.as_slice()
        else {
            panic!("the lane's look does not follow: {followed:?}");
        };
        assert_eq!(look.style.color, "#ffd60a");
    }

    /// A lane moved as a whole and later restyled stays where it was
    /// moved: the move left the look's height behind.
    #[test]
    fn a_lane_moved_as_a_whole_keeps_its_height_when_restyled() {
        let (placed, lane_id) = lane(&["Giảm giá", "mua ngay", "hôm nay"]);
        let ids = captions_on(&placed, &lane_id);
        let mut before = placed.clone();
        for id in &ids {
            before.clip_mut(id).expect("a caption").offset_y = 0.1;
        }
        let mut after = before.clone();
        for id in &ids {
            after = restyled(&after, id, "#ffd60a", 0.1);
        }
        let followed = lane_looks_follow(&ids, &before, &after);
        let [
            Command::SetCaptionLook {
                look: Some(look), ..
            },
        ] = followed.as_slice()
        else {
            panic!("the lane's look does not follow: {followed:?}");
        };
        assert!((look.offset_y - 0.1).abs() < 1e-9, "{}", look.offset_y);
    }

    /// An edit of a whole lane that is not a restyle - its captions moved,
    /// their words changed - never sets the look, even where the captions'
    /// style already parts from it.
    #[test]
    fn a_lane_edited_but_not_restyled_keeps_its_look() {
        let (placed, lane_id) = lane(&["Giảm giá", "mua ngay"]);
        let ids = captions_on(&placed, &lane_id);
        // Captions a build before this one restyled apart from their look.
        let before = restyled(&placed, &ids[0], "#ffd60a", 0.35);
        let before = restyled(&before, &ids[1], "#ffd60a", 0.35);
        let mut after = before.clone();
        for id in &ids {
            after.clip_mut(id).expect("a caption").offset_y = -0.2;
        }
        after
            .clip_mut(&ids[0])
            .expect("a caption")
            .text
            .as_mut()
            .expect("words")
            .content = "Giảm giá sốc".to_owned();
        assert!(lane_looks_follow(&ids, &before, &after).is_empty());
    }
}
