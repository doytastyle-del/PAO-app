// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! Rendering the session to a file.
//!
//! The rendering is `concat-export`'s; what is here is the seam the window
//! uses: the session flattens itself, the window adds the destination and
//! the quality, and the one export that can run at a time reports through a
//! callback and stops through a flag.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use concat_core::Halt;
use concat_export::{ExportClip, ExportRequest, Reporter, render_on};
pub use concat_media::{ColorRange, RateMode, VideoCodec};
pub use concat_render::WgpuCompositor;

use crate::jobs::{Job, SingleFlight};
use crate::session::Session;

/// What the window decides about an export: where it goes, how good it is,
/// and any rasterised titles rejoining as image clips.
#[derive(Clone, Debug, Default)]
pub struct ExportSpec {
    /// The file to write.
    pub output: String,
    /// Constant rate factor; lower is better quality and a bigger file.
    pub crf: u8,
    /// The x264 speed/size preset name, e.g. "medium".
    pub preset: String,
    /// What to encode to.
    pub codec: VideoCodec,
    /// Ten bits a channel rather than eight.
    pub ten_bit: bool,
    /// VBR (the CRF carries the quality) or CBR (the bitrate is the
    /// target). VBR by default, so the sheet's Advanced section being off
    /// means the file is what it always was.
    pub rate_mode: concat_media::RateMode,
    /// Target bitrate in kbps, used when `rate_mode` is CBR.
    pub bitrate_kbps: u32,
    /// The levels the file is written in and tagged with. Video range,
    /// 16-235, unless the sheet's Advanced section says full.
    /// https://github.com/jub0t/Concat/issues/103
    pub color_range: ColorRange,
    /// An HDR timeline written as HDR, its own HLG or PQ, rather than
    /// tone-mapped to SDR. Nothing for an SDR timeline.
    pub hdr: bool,
}

/// One progress report: which frame of how many, in which stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    /// Frames done.
    pub frame: i64,
    /// Frames in total.
    pub total: i64,
    /// What the exporter is doing: "rendering", "mixing audio", "muxing";
    /// "rendering in software" ([`concat_export::RENDERING_IN_SOFTWARE`])
    /// when the hardware encoder stopped part way and the video is being
    /// rendered again from its first frame on the CPU, the frame count
    /// back at nothing.
    pub stage: &'static str,
}

/// The session flattened into a request the engine can render.
pub fn request(session: &Session, spec: &ExportSpec, titles: Vec<ExportClip>) -> ExportRequest {
    request_for(session.project(), Path::new(session.path()), spec, titles)
}

/// [`request`] from a copy of the edit and its folder rather than the
/// session, for a thread of the export's own: the window hands over a
/// snapshot and goes on answering while the flattening is done. The
/// active timeline's frame and rate, as the session's settings are.
pub fn request_for(
    project: &concat_project::model::Project,
    project_dir: &Path,
    spec: &ExportSpec,
    titles: Vec<ExportClip>,
) -> ExportRequest {
    let video = project.active().video;
    let mut clips = concat_export::flatten::flatten_timeline_in(project, None, Some(project_dir));
    let resume = resume_for(project, &clips, &titles);
    clips.extend(titles);
    ExportRequest {
        output: spec.output.clone(),
        width: video.width,
        height: video.height,
        rate_num: video.rate_num,
        rate_den: video.rate_den,
        crf: spec.crf,
        preset: spec.preset.clone(),
        codec: spec.codec,
        ten_bit: spec.ten_bit,
        rate_mode: spec.rate_mode,
        bitrate_kbps: spec.bitrate_kbps,
        color_range: spec.color_range,
        color_space: video.color_space,
        hdr: spec.hdr,
        effect_time_offset: 0.0,
        canvas: video.canvas,
        clips,
        resume,
    }
}

/// What the edit is, so an export of it that stops is taken up where it
/// stopped (see `concat_export::parts`): the project as it would be saved,
/// every file its `clips` read by size and time of change, so a file
/// replaced under the same name is not taken for the one already drawn,
/// and its `titles` and shapes by their paintings' names. A painting's
/// name is a digest of everything that changes its pixels (see
/// `crate::titles`), so it says what a size and a time would, and nothing
/// of where the app keeps its paintings: under the app's data folder,
/// which moved once (to PAO's own) and must not cost a stopped export
/// with a title its parts again. None when the project will not write,
/// and the export starts over.
fn resume_for(
    project: &concat_project::model::Project,
    clips: &[ExportClip],
    titles: &[ExportClip],
) -> Option<concat_export::parts::Resume> {
    let project = serde_json::to_string(project).ok()?;
    let files: Vec<&str> = clips.iter().map(|clip| clip.path.as_str()).collect();
    let mut text = with_files(&project, &files);
    let mut names: Vec<&str> = titles
        .iter()
        .map(|title| {
            Path::new(&title.path)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(&title.path)
        })
        .collect();
    names.sort_unstable();
    names.dedup();
    for name in names {
        text.push_str(&format!("\npainted {name}"));
    }
    Some(concat_export::parts::Resume {
        key: concat_export::parts::digest(&text),
        former: former_keys(&project, &files, titles),
        ..Default::default()
    })
}

/// `project`, then each of `files` once, in order, with its size and time
/// of change: the edit as its key has always read it.
fn with_files(project: &str, files: &[&str]) -> String {
    let mut text = project.to_owned();
    let mut files = files.to_vec();
    files.sort_unstable();
    files.dedup();
    for path in files {
        let stamp = std::fs::metadata(path)
            .map(|meta| (meta.len(), meta.modified().ok()))
            .ok();
        text.push_str(&format!("\n{path} {stamp:?}"));
    }
    text
}

/// The keys the builds before this one gave the same edit, which an
/// export they stopped kept its parts under (see
/// `concat_export::parts::Resume::former`): its titles' and shapes'
/// paintings read as files beside the rest, by their whole paths, sizes
/// and times - where they are now, and where they were before PAO had a
/// data folder of its own: the same names in Concat's, which the first
/// run under PAO's copied PAO's from and left where it was. So an export
/// stopped just before the update is taken up once, and its parts are
/// kept under the new key from then on. Nothing to try for an edit with
/// no titles or shapes, whose key never changed.
fn former_keys(project: &str, files: &[&str], titles: &[ExportClip]) -> Vec<String> {
    if titles.is_empty() {
        return Vec::new();
    }
    let key = |paintings: &[&str]| {
        concat_export::parts::digest(&with_files(project, &[files, paintings].concat()))
    };
    let here: Vec<&str> = titles.iter().map(|title| title.path.as_str()).collect();
    let mut keys = vec![key(&here)];
    let before: Option<Vec<String>> = titles
        .iter()
        .map(|title| before_the_move(Path::new(&title.path)))
        .collect();
    if let Some(before) = before {
        let before: Vec<&str> = before.iter().map(String::as_str).collect();
        keys.push(key(&before));
    }
    keys
}

/// The name the app's data folder had before PAO had one of its own:
/// Concat's identifier, the newest of those `crate::dirs` copies a first
/// run's folder from (see `crate::dirs::IDENTIFIER`).
const DATA_BEFORE_THE_MOVE: &str = "app.concat.editor";

/// Where the builds before PAO's own data folder kept the painting at
/// `path`, in PAO's: the same name in the same folder of Concat's data
/// folder beside it. None for a painting kept anywhere else - a portable
/// build's, whose folder never moved.
fn before_the_move(path: &Path) -> Option<String> {
    let folder = path.parent()?;
    let data = folder.parent()?;
    if data.file_name()? != crate::dirs::IDENTIFIER {
        return None;
    }
    let before = data
        .parent()?
        .join(DATA_BEFORE_THE_MOVE)
        .join(folder.file_name()?)
        .join(path.file_name()?);
    Some(before.to_string_lossy().into_owned())
}

/// Renders `request` and returns the path written, reporting through
/// `progress` and stopping at the next frame once `cancel` is set, which
/// ends it with [`Halt::Cancelled`]. Blocks for the whole render: run it on
/// its own thread. Draws on a device of its own; [`run_on`] draws on one
/// the caller lends.
pub fn run(
    request: &ExportRequest,
    cancel: &AtomicBool,
    progress: impl FnMut(Progress),
) -> Result<String, Halt> {
    run_on(request, None, cancel, progress)
}

/// [`run`] drawing on `compositor` where the caller has one to lend: the
/// window's, a sibling of its monitor's (see `Monitor::sibling`), so the
/// export draws on the device that has drawn the monitor all along rather
/// than opening a second one through the drivers, which on Windows laptops
/// with NVIDIA chips took the app down at the first frame (issue #202).
/// `None` draws as [`run`] does.
pub fn run_on(
    request: &ExportRequest,
    compositor: Option<WgpuCompositor>,
    cancel: &AtomicBool,
    mut progress: impl FnMut(Progress),
) -> Result<String, Halt> {
    // What a death part way through needs to be read: what was asked for,
    // which stage it was in, and how far that stage had got. The stages
    // and every quarter of one are a handful of lines an export.
    let fps = request.rate_num as f64 / request.rate_den.max(1) as f64;
    log::info!(
        "export: {}x{} {fps:.3} fps · {}{} · {} kbps · {} clips",
        request.width,
        request.height,
        request.codec.name(),
        if request.ten_bit { " 10-bit" } else { "" },
        request.bitrate_kbps,
        request.clips.len(),
    );
    let mut stage_now = "";
    let mut quarter = 0;
    let mut reached = (0, 0);
    let mut report = |frame: i64, total: i64, stage: &'static str| {
        if stage != stage_now {
            log::info!("export: {stage} · {total} frames");
            stage_now = stage;
            quarter = 0;
        }
        let now = if total > 0 { frame * 4 / total } else { 0 };
        if (1..4).contains(&now) && now > quarter {
            log::info!("export: {stage} · frame {frame} of {total}");
            quarter = now;
        }
        reached = (frame, total);
        progress(Progress {
            frame,
            total,
            stage,
        });
    };
    let result = render_on(
        request,
        compositor,
        Reporter {
            progress: &mut report,
            cancel,
        },
    );
    // How it ended, and where its time went, is the engine's own line
    // (`render_on`); this adds only how far a stopped one had got.
    if result.is_err() {
        let (frame, total) = reached;
        log::info!("export: stopped in {stage_now} at frame {frame} of {total}");
    }
    result
}

/// The slot for the one export that can run at a time - enforced, not
/// documented: a second export while one runs is refused instead of racing
/// the first for its temp files and cancel flag.
#[derive(Clone, Default)]
pub struct Exporter {
    slot: Arc<SingleFlight>,
}

impl Exporter {
    /// An idle exporter.
    pub fn new() -> Self {
        Self::default()
    }

    /// Claims the slot for a new export, whose cancel flag the render polls.
    pub fn begin(&self) -> Result<Job, String> {
        self.slot.begin("export")
    }

    /// Asks the running export to stop at the next frame. Idle is a no-op.
    pub fn cancel(&self) {
        self.slot.cancel();
    }

    /// Whether an export is running.
    pub fn is_busy(&self) -> bool {
        self.slot.is_busy()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// A painting in PAO's data folder was, before PAO had one of its own,
    /// under the same name in the same folder of Concat's, beside it; one
    /// kept anywhere else - a portable build's - never moved.
    #[test]
    fn a_painting_before_the_move_was_in_concats_data_folder() {
        let base = Path::new("/home/someone/.local/share");
        let painting = base
            .join(crate::dirs::IDENTIFIER)
            .join("titles")
            .join("00c0ffee00c0ffee.png");
        assert_eq!(
            before_the_move(&painting).map(PathBuf::from),
            Some(
                base.join("app.concat.editor")
                    .join("titles")
                    .join("00c0ffee00c0ffee.png")
            )
        );
        let portable = Path::new("/apps/PAO/portable/titles/00c0ffee00c0ffee.png");
        assert_eq!(before_the_move(portable), None);
        assert_eq!(before_the_move(Path::new("00c0ffee00c0ffee.png")), None);
    }
}
