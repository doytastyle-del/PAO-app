// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah

//! An export that stops part way is taken up where it stopped, and the
//! file it then writes is the file an export that never stopped writes:
//! every frame once, in order (#846, #764).

use super::consolidate::{counting, number_of};
use super::*;

use concat_core::Halt;
use concat_export::{ExportClip, ExportRequest};
use concat_project::model::Project;

/// Each frame's number, or None for one showing no footage.
fn numbers(file: &Exported) -> Vec<Option<u32>> {
    file.frames.iter().map(number_of).collect()
}

/// A timeline of the counting clip, the spec of its export to `name`, and
/// the file that export writes.
fn counting_timeline(scratch: &Scratch, name: &str) -> (Studio, ExportSpec, PathBuf) {
    let source = scratch.path().join("count.mp4");
    counting(&source);
    let mut studio = Studio::new(scratch.path(), name, video(WIDTH, HEIGHT, 30, 1));
    let media_id = studio.import(&source);
    let track_id = studio.project().active().tracks[0].id.clone();
    studio
        .apply(Command::AddClip {
            media_id,
            track_id,
            start: 0.0,
            ripple: false,
        })
        .expect("a clip");
    let output = studio.exports.join(format!("{name}.mp4"));
    let spec = ExportSpec {
        output: output.to_string_lossy().into_owned(),
        crf: 8,
        preset: "fast".into(),
        ..Default::default()
    };
    (studio, spec, output)
}

/// A timeline of the counting clip, its export request to `name`, and the
/// file the same export writes whole.
fn counted(scratch: &Scratch, name: &str) -> (Studio, ExportRequest, PathBuf) {
    let (studio, spec, output) = counting_timeline(scratch, name);
    let request = export::request(&studio.session, &spec, Vec::new());
    (studio, request, output)
}

/// [`counting_timeline`] with a title over the whole count: small and at
/// the top, clear of the middle row a frame's number is read from.
fn titled(scratch: &Scratch, name: &str) -> (Studio, ExportSpec, PathBuf) {
    let (mut studio, spec, output) = counting_timeline(scratch, name);
    studio.apply(Command::AddTextClip {
        track_id: None,
        above: true,
        start: 0.0,
        style: Some(TextStyle {
            content: "Sale".to_owned(),
            font_size: 0.05,
            shadow: false,
            ..TextStyle::default()
        }),
        duration: Some(1.6),
        offset_y: Some(-0.4),
    });
    (studio, spec, output)
}

/// The export of `studio` to `spec` with its titles painted as the
/// window's export paints them, by a painter whose app data folder is
/// `data`.
fn painted_in(studio: &Studio, spec: &ExportSpec, data: &Path) -> ExportRequest {
    let settings = studio.session.settings();
    let titles = Titles::new(&AppDirs::under(data))
        .clips(studio.project(), settings.width, settings.height)
        .into_iter()
        .map(|title| title.clip)
        .collect();
    export::request(&studio.session, spec, titles)
}

/// The painting the request's one title is drawn from.
fn painting(request: &ExportRequest) -> PathBuf {
    let paintings: Vec<&str> = request
        .clips
        .iter()
        .map(|clip| clip.path.as_str())
        .filter(|path| path.ends_with(".png"))
        .collect();
    assert_eq!(paintings.len(), 1, "one title: {paintings:?}");
    PathBuf::from(paintings[0])
}

/// The key the builds before titles were keyed by their paintings' names
/// gave an edit: the project as saved, then each file its clips read -
/// its titles' paintings among them - once, by its whole path, its size
/// and its time of change.
fn key_by_whole_paths(project: &Project, clips: &[ExportClip]) -> String {
    let mut text = serde_json::to_string(project).expect("the project writes");
    let mut paths: Vec<&str> = clips.iter().map(|clip| clip.path.as_str()).collect();
    paths.sort_unstable();
    paths.dedup();
    for path in paths {
        let stamp = std::fs::metadata(path)
            .map(|meta| (meta.len(), meta.modified().ok()))
            .ok();
        text.push_str(&format!("\n{path} {stamp:?}"));
    }
    concat_export::parts::digest(&text)
}

/// The same request whole, to a file of its own beside `output`, and
/// that file read back.
fn whole(request: &ExportRequest, output: &Path) -> Exported {
    let mut whole = request.clone();
    whole.resume = None;
    whole.output = output
        .with_file_name("whole.mp4")
        .to_string_lossy()
        .into_owned();
    export::run(&whole, &AtomicBool::new(false), |_| {}).expect("the whole export");
    Exported::read("whole", Path::new(&whole.output), (30, 1))
}

/// `request` in parts of ten frames, stopping after `stop_after` of them
/// as a crash would.
fn in_parts(request: &ExportRequest, stop_after: Option<usize>) -> ExportRequest {
    let mut request = request.clone();
    let resume = request
        .resume
        .as_mut()
        .expect("the host says what the edit is");
    resume.part_frames = Some(10);
    resume.stop_after = stop_after;
    request
}

/// Runs `request`: the first frame it said it was rendering, and how it
/// ended.
fn rendered_from(request: &ExportRequest) -> (i64, Result<String, Halt>) {
    let mut first = None;
    let ended = export::run(request, &AtomicBool::new(false), |progress| {
        if progress.stage == "rendering" && first.is_none() {
            first = Some(progress.frame);
        }
    });
    (first.unwrap_or(-1), ended)
}

/// Runs `request`; the first frame it said it was rendering.
fn first_rendered(request: &ExportRequest) -> Result<i64, Halt> {
    let (first, ended) = rendered_from(request);
    ended.map(|_| first)
}

/// Dates `path` an hour back, and everything in it when it is a folder:
/// what an export under the former names left long enough ago to be over.
/// Written within ten minutes, it may be Concat's export still running
/// beside PAO, and an export leaves it alone.
fn age(path: &Path) {
    if let Ok(entries) = std::fs::read_dir(path) {
        for entry in entries {
            age(&entry.expect("an entry").path());
        }
    }
    let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(60 * 60);
    // On Windows a folder opens only with FILE_FLAG_BACKUP_SEMANTICS, and a
    // time is set through write access.
    #[cfg(windows)]
    let file = {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::File::options()
            .write(true)
            .custom_flags(0x0200_0000)
            .open(path)
    };
    #[cfg(not(windows))]
    let file = std::fs::File::open(path);
    file.and_then(|file| file.set_modified(hour_ago))
        .unwrap_or_else(|error| panic!("could not date {}: {error}", path.display()));
}

#[test]
fn an_export_that_stopped_is_taken_up_at_the_part_it_stopped_in() {
    let scratch = Scratch::new("resume-taken-up");
    let (_studio, request, output) = counted(&scratch, "Resumed");

    let reference = whole(&request, &output);
    assert_eq!(reference.frames.len(), 48, "the counting clip's 48 frames");

    let folder = output.with_file_name(".Resumed.pao-parts");
    match first_rendered(&in_parts(&request, Some(2))) {
        Err(Halt::Failed(why)) => assert!(why.contains("after 2 parts"), "{why}"),
        other => panic!("the export should have stopped after two parts: {other:?}"),
    }
    assert!(!output.exists(), "a stopped export writes no file");
    assert!(folder.is_dir(), "a stopped export keeps its parts");

    let first = first_rendered(&in_parts(&request, None)).expect("taken up");
    assert_eq!(first, 20, "taken up at the third part, not the first frame");
    assert!(!folder.exists(), "a finished export leaves no parts behind");
    let resumed = Exported::read("resumed", &output, (30, 1));
    assert_eq!(
        numbers(&resumed),
        numbers(&reference),
        "the taken-up file shows every frame once, in order, as the whole one does"
    );
}

/// An export that stopped under a build that named the parts folder
/// `.{stem}.concat-parts` is taken up at the part it stopped in: the
/// folder is moved to its new name before the parts are counted. The
/// working files that build named `.{stem}.concat-*`, which it left when
/// it died, are cleared up with the export's own. It stopped an hour ago.
#[test]
fn an_export_stopped_with_its_parts_under_the_former_name_is_taken_up() {
    let scratch = Scratch::new("resume-former-name");
    let (_studio, request, output) = counted(&scratch, "Renamed");
    assert!(matches!(
        first_rendered(&in_parts(&request, Some(2))),
        Err(Halt::Failed(_))
    ));
    let folder = output.with_file_name(".Renamed.pao-parts");
    let former = output.with_file_name(".Renamed.concat-parts");
    std::fs::rename(&folder, &former).expect("the parts under the former name");
    let left: Vec<PathBuf> = [
        ".Renamed.concat-video.mp4",
        ".Renamed.concat-audio.m4a",
        ".Renamed.concat-muxed.mp4",
        ".Renamed.concat-video.mov",
    ]
    .iter()
    .map(|name| output.with_file_name(name))
    .collect();
    for file in &left {
        std::fs::write(file, b"left by a build that died").expect("a working file");
    }
    for path in left.iter().chain([&former]) {
        age(path);
    }

    let first = first_rendered(&in_parts(&request, None)).expect("taken up");
    assert_eq!(first, 20, "taken up at the third part, not the first frame");
    assert!(output.is_file(), "the export is written");
    assert!(
        !former.exists() && !folder.exists(),
        "a finished export leaves no parts behind under either name"
    );
    let still: Vec<&PathBuf> = left.iter().filter(|file| file.exists()).collect();
    assert!(still.is_empty(), "cleared up: {still:?}");
}

/// An edit with no titles or shapes is keyed as it always was, so an
/// export of one that an earlier build stopped is taken up as it stands.
#[test]
fn an_edit_with_no_titles_keeps_the_key_it_always_had() {
    let scratch = Scratch::new("resume-same-key");
    let (studio, request, _) = counted(&scratch, "Plain");
    let resume = request
        .resume
        .as_ref()
        .expect("the host says what the edit is");
    assert_eq!(
        resume.key,
        key_by_whole_paths(studio.project(), &request.clips)
    );
    assert!(resume.former.is_empty(), "{:?}", resume.former);
}

/// A title is known to the key by its painting's name, which says all
/// that changes its pixels, not by the folder the painting is kept in: an
/// export with a title that stopped is taken up at the part it stopped in
/// after the app's paintings have moved - painted again in another data
/// folder, newer and elsewhere - and its file shows every frame once, in
/// order, as the whole export's does.
#[test]
fn an_export_with_a_title_is_taken_up_wherever_its_paintings_are_kept() {
    let scratch = Scratch::new("resume-title");
    let (studio, spec, output) = titled(&scratch, "Titled");
    let first = painted_in(&studio, &spec, &scratch.path().join("data"));
    assert!(matches!(
        first_rendered(&in_parts(&first, Some(2))),
        Err(Halt::Failed(_))
    ));

    let moved = painted_in(&studio, &spec, &scratch.path().join("moved"));
    assert_ne!(
        painting(&moved),
        painting(&first),
        "painted again elsewhere"
    );
    assert_eq!(
        painting(&moved).file_name(),
        painting(&first).file_name(),
        "under the same name"
    );
    let key = |request: &ExportRequest| request.resume.as_ref().map(|resume| resume.key.clone());
    assert_eq!(key(&moved), key(&first), "the same edit, the same key");
    let taken = first_rendered(&in_parts(&moved, None)).expect("taken up");
    assert_eq!(taken, 20, "taken up at the third part, not the first frame");
    assert_eq!(
        numbers(&Exported::read("resumed", &output, (30, 1))),
        numbers(&whole(&moved, &output)),
        "the taken-up file shows every frame once, in order, as the whole one does"
    );
}

/// An export with a title that a build before this one stopped - its key
/// reading each painting as a file, by its whole path, size and time, in
/// the data folder Concat named, and its parts in `.{stem}.concat-parts` -
/// is taken up at the part it stopped in once the data folder is PAO's
/// own and the titles are painted again there, Concat's folder left as it
/// was. From then on its parts are this build's, taken up with no former
/// key to go by. It stopped an hour ago.
#[test]
fn an_export_with_a_title_stopped_before_the_data_folder_moved_is_taken_up() {
    let scratch = Scratch::new("resume-title-moved");
    let (studio, spec, output) = titled(&scratch, "Moved");
    let concat = painted_in(&studio, &spec, &scratch.path().join("app.concat.editor"));
    let mut stopped = in_parts(&concat, Some(2));
    if let Some(resume) = stopped.resume.as_mut() {
        resume.key = key_by_whole_paths(studio.project(), &concat.clips);
        resume.former.clear();
    }
    assert!(matches!(first_rendered(&stopped), Err(Halt::Failed(_))));
    std::fs::rename(
        output.with_file_name(".Moved.pao-parts"),
        output.with_file_name(".Moved.concat-parts"),
    )
    .expect("the parts where that build kept them");
    age(&output.with_file_name(".Moved.concat-parts"));

    let pao = painted_in(
        &studio,
        &spec,
        &scratch.path().join(concat_host::dirs::IDENTIFIER),
    );
    assert_ne!(painting(&pao), painting(&concat), "painted again in PAO's");
    let (taken, ended) = rendered_from(&in_parts(&pao, Some(1)));
    assert_eq!(taken, 20, "taken up at the third part, not the first frame");
    assert!(
        matches!(ended, Err(Halt::Failed(_))),
        "stopped again a part on"
    );

    let mut own = in_parts(&pao, None);
    if let Some(resume) = own.resume.as_mut() {
        resume.former.clear();
    }
    let taken = first_rendered(&own).expect("taken up");
    assert_eq!(taken, 30, "taken up under this build's key alone");
    assert!(
        !output.with_file_name(".Moved.pao-parts").exists(),
        "a finished export leaves no parts behind"
    );
    assert_eq!(
        numbers(&Exported::read("resumed", &output, (30, 1))),
        numbers(&whole(&pao, &output)),
        "the taken-up file shows every frame once, in order, as the whole one does"
    );
}

#[test]
fn the_parts_of_another_edit_are_not_taken_up() {
    let scratch = Scratch::new("resume-another-edit");
    let (mut studio, request, output) = counted(&scratch, "Edited");
    assert!(matches!(
        first_rendered(&in_parts(&request, Some(2))),
        Err(Halt::Failed(_))
    ));

    // The edit changes: the clip moves later, and the timeline with it.
    let clip = studio.clip_ids()[0].clone();
    let track_id = studio.project().active().tracks[0].id.clone();
    studio.apply(Command::MoveClips {
        moves: vec![ClipMove {
            clip_id: clip,
            start: 0.5,
            track_id,
        }],
    });
    let spec = ExportSpec {
        output: output.to_string_lossy().into_owned(),
        crf: 8,
        preset: "fast".into(),
        ..Default::default()
    };
    let edited = export::request(&studio.session, &spec, Vec::new());
    assert_ne!(
        edited.resume.as_ref().map(|resume| &resume.key),
        request.resume.as_ref().map(|resume| &resume.key),
        "another edit, another key"
    );
    let first = first_rendered(&in_parts(&edited, None)).expect("exported afresh");
    assert_eq!(first, 0, "nothing of the other edit's parts is used");
    let file = Exported::read("edited", &output, (30, 1));
    let shown = numbers(&file);
    assert_eq!(
        shown.len(),
        48 + 15,
        "half a second of nothing, then the clip"
    );
    assert!(shown[..15].iter().all(Option::is_none), "the gap is dark");
    assert_eq!(
        shown[15..].to_vec(),
        (0..48).map(Some).collect::<Vec<_>>(),
        "then every frame of the clip once"
    );
}
