// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah

//! A project as an agent reads it: the active timeline's lanes and clips
//! in time order, the bin, and what the last edit made - a page of JSON
//! where the editor's view is the whole document.
//!
//! Read from the view's JSON, not its Rust types, so it reads a view from
//! the window's server exactly as one from this process. It decides
//! nothing about the edit; it only leaves out what an agent rarely needs:
//! a field at its default, a title's whole style, which `project_get`
//! still returns in full, and the captions of a long caption lane one by
//! one, which [`lane`] lists a lane at a time.

use serde_json::{Map, Value, json};

/// How many captions a caption lane may hold and still have each listed
/// among the summary's clips: a title sequence, a short script. A lane
/// past it - a long clip captioned word by word holds hundreds - is summed
/// up on the lane instead, so it does not fill an agent's context on every
/// call after.
pub const LISTED_CAPTIONS: usize = 30;

/// How many of a summed-up lane's first captions its summary shows, and
/// how many of its last.
const ENDS: usize = 3;

/// The summary of an editor view (`project.get`'s reply, and every
/// edit's).
pub fn view(view: &Value) -> Value {
    let project = &view["project"];
    let settings = &view["settings"];
    let timelines = project["timelines"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let timeline = active_timeline(view);

    let clips = in_time_order(timeline["clips"].as_array().into_iter().flatten());
    let length = clips
        .iter()
        .map(|clip| {
            clip["start"].as_f64().unwrap_or(0.0) + clip["duration"].as_f64().unwrap_or(0.0)
        })
        .fold(0.0_f64, f64::max);

    // Each caption lane with its captions; a lane past LISTED_CAPTIONS is
    // summed up on its lane, and its captions left out of the clips.
    let tracks = timeline["tracks"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let captioned: Vec<(&Value, Vec<&Value>)> = tracks
        .iter()
        .filter(|track| is_caption_lane(track))
        .map(|track| (&track["id"], captions_on(&clips, &track["id"])))
        .collect();
    let summed_up = |clip: &Value| {
        is_title(clip)
            && captioned.iter().any(|(lane, captions)| {
                captions.len() > LISTED_CAPTIONS && clip["trackId"] == **lane
            })
    };

    let rate_num = settings["rateNum"].as_f64().unwrap_or(0.0);
    let rate_den = settings["rateDen"].as_f64().unwrap_or(1.0).max(1.0);
    let mut summary = json!({
        "project": {
            "name": settings["name"],
            "width": settings["width"],
            "height": settings["height"],
            "fps": round(rate_num / rate_den, 3),
        },
        "canUndo": view["canUndo"],
        "canRedo": view["canRedo"],
        "timeline": {
            "id": timeline["id"],
            "name": timeline["name"],
            "duration": round(length, 3),
            "tracks": tracks
                .iter()
                .enumerate()
                .map(|(index, track)| {
                    let captions = captioned
                        .iter()
                        .find(|(lane, _)| track["id"] == **lane)
                        .map(|(_, captions)| captions.as_slice());
                    track_of(index, track, captions)
                })
                .collect::<Vec<_>>(),
            "clips": clips
                .iter()
                .filter(|clip| !summed_up(clip))
                .map(|clip| clip_of(clip))
                .collect::<Vec<_>>(),
        },
        "media": project["media"]
            .as_array()
            .map(|media| media.iter().map(media_of).collect::<Vec<_>>())
            .unwrap_or_default(),
    });
    if timelines.len() > 1 {
        summary["timelines"] = timelines
            .iter()
            .map(|timeline| json!({ "id": timeline["id"], "name": timeline["name"] }))
            .collect();
    }
    if let Some(created) = view.get("createdId").filter(|id| !id.is_null()) {
        summary["createdId"] = created.clone();
    }
    summary
}

/// What placing captions made, from the edit's view: the caption lane
/// `createdId` names, how many captions it holds, and its first and last
/// with their ids - not every caption, which a long clip heard word by
/// word makes hundreds of. `timeline_read` with the lane lists them all.
pub fn placed_captions(edit: &Value) -> Value {
    let lane = edit.get("createdId").cloned().unwrap_or(Value::Null);
    let clips = in_time_order(
        active_timeline(edit)["clips"]
            .as_array()
            .into_iter()
            .flatten(),
    );
    let captions = captions_on(&clips, &lane);
    json!({
        "createdId": lane,
        "captions": captions.len(),
        "first": captions.first().map(|caption| said(caption)),
        "last": captions.last().map(|caption| said(caption)),
        "canUndo": edit["canUndo"],
    })
}

/// Every clip on the lane `lane` of the view's active timeline, in time
/// order, each as the summary lists a clip but for the lane it is on: how
/// an agent reads a caption lane the summary sums up, a page at a time.
/// `None` when the timeline has no such lane.
pub fn lane(view: &Value, lane: &str) -> Option<Vec<Value>> {
    let timeline = active_timeline(view);
    timeline["tracks"]
        .as_array()?
        .iter()
        .find(|track| track["id"].as_str() == Some(lane))?;
    let clips = in_time_order(
        timeline["clips"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|clip| clip["trackId"].as_str() == Some(lane)),
    );
    Some(
        clips
            .into_iter()
            .map(|clip| {
                let mut out = clip_of(clip);
                if let Some(fields) = out.as_object_mut() {
                    fields.remove("track");
                }
                out
            })
            .collect(),
    )
}

/// The view's active timeline, or its first; null when it has none.
fn active_timeline(view: &Value) -> &Value {
    static NONE: Value = Value::Null;
    let project = &view["project"];
    let active = project["activeTimelineId"].as_str().unwrap_or_default();
    let timelines = project["timelines"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    timelines
        .iter()
        .find(|timeline| timeline["id"].as_str() == Some(active))
        .or_else(|| timelines.first())
        .unwrap_or(&NONE)
}

/// `clips` by where they start, those starting together as they came.
fn in_time_order<'a>(clips: impl Iterator<Item = &'a Value>) -> Vec<&'a Value> {
    let mut clips: Vec<&Value> = clips.collect();
    clips.sort_by(|left, right| {
        let start = |clip: &Value| clip["start"].as_f64().unwrap_or(0.0);
        start(left).total_cmp(&start(right))
    });
    clips
}

/// Whether `track` is a caption lane: one whose captions share a look,
/// which a restyle of the lane changes for all of them.
fn is_caption_lane(track: &Value) -> bool {
    track.get("captions").is_some_and(Value::is_object)
}

/// Whether `clip` is a title, as every caption is.
fn is_title(clip: &Value) -> bool {
    clip["kind"] == json!("text")
}

/// The captions on the lane `lane` - its titles - of `clips`, in their
/// order.
fn captions_on<'a>(clips: &[&'a Value], lane: &Value) -> Vec<&'a Value> {
    clips
        .iter()
        .copied()
        .filter(|clip| is_title(clip) && clip["trackId"] == *lane)
        .collect()
}

/// One caption in short: its id, when it is up, and its words.
fn said(caption: &Value) -> Value {
    let start = caption["start"].as_f64().unwrap_or(0.0);
    let duration = caption["duration"].as_f64().unwrap_or(0.0);
    json!({
        "id": caption["id"],
        "start": round(start, 4),
        "end": round(start + duration, 4),
        "text": caption.pointer("/text/content").cloned().unwrap_or(Value::Null),
    })
}

/// One lane: its id and place, whatever about it is not the default, and
/// for a caption lane how many `captions` it holds - and past
/// [`LISTED_CAPTIONS`], the span they cover and the first and last few,
/// in place of each one among the clips.
fn track_of(index: usize, track: &Value, captions: Option<&[&Value]>) -> Value {
    let mut out = json!({ "id": track["id"], "index": index });
    if track["visible"] == json!(false) {
        out["hidden"] = json!(true);
    }
    if track["muted"] == json!(true) {
        out["muted"] = json!(true);
    }
    if let Some(captions) = captions {
        out["captions"] = json!(captions.len());
        if captions.len() > LISTED_CAPTIONS {
            let starts = captions
                .iter()
                .map(|caption| caption["start"].as_f64().unwrap_or(0.0));
            let ends = captions.iter().map(|caption| {
                caption["start"].as_f64().unwrap_or(0.0)
                    + caption["duration"].as_f64().unwrap_or(0.0)
            });
            out["start"] = json!(round(starts.fold(f64::INFINITY, f64::min), 4));
            out["end"] = json!(round(ends.fold(0.0, f64::max), 4));
            out["first"] = captions[..ENDS]
                .iter()
                .map(|caption| said(caption))
                .collect();
            out["last"] = captions[captions.len() - ENDS..]
                .iter()
                .map(|caption| said(caption))
                .collect();
            out["note"] = json!(format!(
                "its captions are not among the clips: timeline_read with \"lane\": {} lists them",
                track["id"]
            ));
        }
    }
    out
}

/// One clip: where it is, what it is, and whatever about it is not the
/// default.
fn clip_of(clip: &Value) -> Value {
    let start = clip["start"].as_f64().unwrap_or(0.0);
    let duration = clip["duration"].as_f64().unwrap_or(0.0);
    let mut out = Map::new();
    out.insert("id".into(), clip["id"].clone());
    out.insert("kind".into(), clip["kind"].clone());
    out.insert("track".into(), clip["trackId"].clone());
    out.insert("start".into(), json!(round(start, 4)));
    out.insert("duration".into(), json!(round(duration, 4)));
    out.insert("end".into(), json!(round(start + duration, 4)));
    if let Some(name) = clip["name"].as_str().filter(|name| !name.is_empty()) {
        out.insert("name".into(), json!(name));
    }
    if let Some(media) = clip["mediaId"].as_str().filter(|media| !media.is_empty()) {
        out.insert("media".into(), json!(media));
        out.insert(
            "sourceStart".into(),
            json!(round(clip["sourceStart"].as_f64().unwrap_or(0.0), 4)),
        );
    }
    if let Some(text) = clip.pointer("/text/content") {
        out.insert("text".into(), text.clone());
    }
    // Words in a look of their own, as the document has them: characters
    // into the text, and only the fields each overrides.
    if let Some(runs) = clip
        .pointer("/text/runs")
        .filter(|runs| runs.as_array().is_some_and(|runs| !runs.is_empty()))
    {
        out.insert("textRuns".into(), runs.clone());
    }
    if let Some(shape) = clip.pointer("/shape/kind") {
        out.insert("shape".into(), shape.clone());
    }
    for (key, default) in [
        ("speed", 1.0),
        ("volume", 1.0),
        ("opacity", 1.0),
        ("scale", 1.0),
        ("offsetX", 0.0),
        ("offsetY", 0.0),
        ("rotation", 0.0),
        ("stretchX", 1.0),
        ("stretchY", 1.0),
        ("fadeIn", 0.0),
        ("fadeOut", 0.0),
    ] {
        if let Some(value) = clip[key].as_f64()
            && (value - default).abs() > 1e-9
        {
            out.insert(key.into(), json!(round(value, 4)));
        }
    }
    if clip["muted"] == json!(true) {
        out.insert("muted".into(), json!(true));
    }
    for (key, name) in [("videoEffects", "effects"), ("filters", "audioFilters")] {
        let ids: Vec<Value> = clip[key]
            .as_array()
            .map(|chain| chain.iter().map(|link| link["id"].clone()).collect())
            .unwrap_or_default();
        if !ids.is_empty() {
            out.insert(name.into(), Value::Array(ids));
        }
    }
    if let Some(transition) = clip.get("transitionIn").filter(|value| !value.is_null()) {
        out.insert("transitionIn".into(), transition.clone());
    }
    // How it comes on, goes off and moves all along, as `clip_animate`
    // names them.
    if let Some(motion) = clip.get("motion").filter(|value| !value.is_null()) {
        out.insert("motion".into(), motion.clone());
    }
    if let Some(keys) = clip["keys"].as_array().filter(|keys| !keys.is_empty()) {
        let mut properties: Vec<Value> = Vec::new();
        for key in keys {
            if !properties.contains(&key["property"]) {
                properties.push(key["property"].clone());
            }
        }
        out.insert("keyframed".into(), Value::Array(properties));
    }
    if clip.get("cutout").is_some_and(|cutout| !cutout.is_null()) {
        out.insert("cutout".into(), json!(true));
    }
    Value::Object(out)
}

fn media_of(item: &Value) -> Value {
    let mut out = json!({
        "id": item["id"],
        "name": item["name"],
        "kind": item["kind"],
        "path": item["path"],
    });
    if let Some(duration) = item["duration"].as_f64() {
        out["duration"] = json!(round(duration, 3));
    }
    if item["width"].is_number() {
        out["width"] = item["width"].clone();
        out["height"] = item["height"].clone();
    }
    if item["hasAudio"] == json!(true) {
        out["hasAudio"] = json!(true);
    }
    if item["placeholder"] == json!(true) {
        out["placeholder"] = json!(true);
    }
    out
}

pub(crate) fn round(value: f64, places: i32) -> f64 {
    let scale = 10f64.powi(places);
    (value * scale).round() / scale
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_reads_as_the_active_timeline_in_time_order() {
        let view = json!({
            "project": {
                "media": [{ "id": "m1", "name": "a.mp4", "kind": "video", "path": "/a.mp4",
                            "duration": 12.5, "width": 1920, "height": 1080, "hasAudio": true }],
                "activeTimelineId": "tl2",
                "timelines": [
                    { "id": "tl1", "name": "One", "tracks": [], "clips": [] },
                    { "id": "tl2", "name": "Two",
                      "tracks": [{ "id": "t1", "visible": true, "muted": false },
                                 { "id": "t2", "visible": false, "muted": true }],
                      "clips": [
                        { "id": "c2", "kind": "text", "trackId": "t1", "start": 4.0, "duration": 2.0,
                          "name": "Hi", "mediaId": "", "volume": 1.0, "opacity": 0.5, "speed": 1.0,
                          "text": { "content": "Hi" } },
                        { "id": "c1", "kind": "video", "trackId": "t2", "start": 0.0, "duration": 5.0,
                          "mediaId": "m1", "sourceStart": 1.0, "volume": 1.0, "opacity": 1.0, "speed": 2.0,
                          "videoEffects": [{ "id": "concat.warm" }],
                          "keys": [{ "property": "scale" }, { "property": "scale" }] }
                      ] }
                ]
            },
            "canUndo": true, "canRedo": false,
            "settings": { "name": "P", "width": 1920, "height": 1080, "rateNum": 30000, "rateDen": 1001 },
            "createdId": "c2"
        });
        let summary = super::view(&view);
        assert_eq!(summary["project"]["fps"], 29.97);
        assert_eq!(summary["timeline"]["id"], "tl2");
        assert_eq!(summary["timeline"]["duration"], 6.0);
        assert_eq!(summary["createdId"], "c2");
        assert_eq!(summary["timelines"].as_array().map(Vec::len), Some(2));
        let clips = summary["timeline"]["clips"].as_array().expect("clips");
        assert_eq!(clips[0]["id"], "c1", "time order");
        assert_eq!(clips[0]["speed"], 2.0);
        assert_eq!(clips[0]["effects"], json!(["concat.warm"]));
        assert_eq!(clips[0]["keyframed"], json!(["scale"]));
        assert!(clips[0].get("volume").is_none(), "a default is left out");
        assert_eq!(clips[1]["text"], "Hi");
        assert_eq!(clips[1]["opacity"], 0.5);
        assert!(clips[1].get("media").is_none());
        let tracks = summary["timeline"]["tracks"].as_array().expect("tracks");
        assert_eq!(
            tracks[1],
            json!({ "id": "t2", "index": 1, "hidden": true, "muted": true })
        );
        assert_eq!(summary["media"][0]["hasAudio"], true);
    }

    /// An editor view whose caption lane `t9` holds `count` captions, half
    /// a second each, over a video on `T1`, with a sound clip that sits on
    /// the caption lane but is no caption.
    fn captioned(count: usize) -> Value {
        let mut clips = vec![
            json!({ "id": "v1", "kind": "video", "trackId": "T1", "start": 0.0, "duration": 60.0 }),
            json!({ "id": "a1", "kind": "audio", "trackId": "t9", "start": 1.0, "duration": 2.0 }),
        ];
        // Out of time order, as a document may keep them.
        clips.extend((0..count).rev().map(|index| {
            json!({ "id": format!("c{index}"), "kind": "text", "trackId": "t9",
                    "start": 2.0 + index as f64 * 0.5, "duration": 0.5,
                    "text": { "content": format!("word {index}") } })
        }));
        json!({
            "project": { "media": [], "activeTimelineId": "tl1", "timelines": [{
                "id": "tl1", "name": "Main", "clips": clips,
                "tracks": [{ "id": "t9", "captions": { "style": {}, "offsetY": 0.35 } },
                           { "id": "T1" }] }] },
            "canUndo": true, "canRedo": false, "createdId": "t9",
            "settings": { "name": "P", "width": 1080, "height": 1920, "rateNum": 30, "rateDen": 1 },
        })
    }

    /// A caption lane says how many captions it holds, and up to
    /// LISTED_CAPTIONS each is listed among the clips as before; one more
    /// and none is: the lane sums them up - their span, the first and last
    /// few with their ids - and a clip on it that is no caption is still
    /// listed. The timeline's length counts the captions either way.
    #[test]
    fn a_caption_lane_is_listed_until_it_is_long_then_summed_up_on_its_lane() {
        let listed = super::view(&captioned(LISTED_CAPTIONS));
        let lane = &listed["timeline"]["tracks"][0];
        assert_eq!(
            lane,
            &json!({ "id": "t9", "index": 0, "captions": LISTED_CAPTIONS })
        );
        let clips = listed["timeline"]["clips"].as_array().expect("clips");
        assert_eq!(clips.len(), LISTED_CAPTIONS + 2, "every caption listed");
        assert_eq!(
            listed["timeline"]["tracks"][1],
            json!({ "id": "T1", "index": 1 })
        );

        let count = LISTED_CAPTIONS + 1;
        let summed = super::view(&captioned(count));
        let lane = &summed["timeline"]["tracks"][0];
        assert_eq!(lane["captions"], count);
        assert_eq!(lane["start"], 2.0);
        assert_eq!(lane["end"], 2.0 + count as f64 * 0.5);
        let ids = |key: &str| -> Vec<Value> {
            lane[key]
                .as_array()
                .expect("captions")
                .iter()
                .map(|caption| caption["id"].clone())
                .collect()
        };
        assert_eq!(
            ids("first"),
            [json!("c0"), json!("c1"), json!("c2")],
            "in time order"
        );
        let last = (count - ENDS..count).map(|index| json!(format!("c{index}")));
        assert_eq!(ids("last"), last.collect::<Vec<_>>());
        assert_eq!(
            lane["first"][1],
            json!({ "id": "c1", "start": 2.5, "end": 3.0, "text": "word 1" })
        );
        assert!(
            lane["note"]
                .as_str()
                .is_some_and(|note| note.contains("\"lane\": \"t9\""))
        );
        let clips: Vec<&Value> = summed["timeline"]["clips"]
            .as_array()
            .expect("clips")
            .iter()
            .map(|clip| &clip["id"])
            .collect();
        assert_eq!(clips, [&json!("v1"), &json!("a1")], "no caption listed");
        assert_eq!(summed["timeline"]["duration"], 60.0);
        assert_eq!(super::view(&captioned(400))["timeline"]["duration"], 202.0);
    }

    /// What placing captions made is told from the whole document, however
    /// long the lane: all of them counted, the first and last with their
    /// ids. A lane's own reading lists every clip on it, in time order,
    /// without the lane each is on; a lane the timeline has not is none.
    #[test]
    fn a_long_lane_is_counted_whole_and_read_on_its_own() {
        let edit = captioned(400);
        let placed = placed_captions(&edit);
        assert_eq!(placed["captions"], 400);
        assert_eq!(placed["first"]["id"], "c0");
        assert_eq!(
            placed["last"],
            json!({ "id": "c399", "start": 201.5, "end": 202.0, "text": "word 399" })
        );
        let clips = lane(&edit, "t9").expect("the lane");
        assert_eq!(clips.len(), 401, "every clip on it, the sound clip too");
        assert_eq!(clips[0]["id"], "a1", "where it starts among them");
        assert_eq!(clips[1]["id"], "c0");
        assert_eq!(clips[400]["id"], "c399");
        assert!(clips.iter().all(|clip| clip.get("track").is_none()));
        assert_eq!(clips[1]["text"], "word 0");
        assert!(lane(&edit, "t4").is_none());
    }

    #[test]
    fn a_clips_moves_are_in_its_summary_as_the_document_has_them() {
        let moves = json!({
            "in": { "kind": "pop", "seconds": 0.5 },
            "loop": { "kind": "pulse", "seconds": 1.0, "amount": 1.0 }
        });
        let title = json!({ "id": "c1", "kind": "text", "trackId": "t1", "start": 0.0,
                            "duration": 2.0, "motion": moves });
        assert_eq!(clip_of(&title)["motion"], moves);
        let still = json!({ "id": "c2", "kind": "video", "trackId": "t1", "start": 2.0,
                            "duration": 2.0 });
        assert!(
            clip_of(&still).get("motion").is_none(),
            "a clip that does not move says nothing of moves"
        );
    }
}
