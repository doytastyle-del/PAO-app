// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! Live mode as the real window met it (tested against 6d66da06): a
//! window stand-in lending its project to an API that shares its register,
//! and what a caller of that API is told and can do.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use concat_api::{
    Api, ApiError, AppDirs, ErrorCode, Holder, OpenProjects, Reply, Request, Response, WindowLink,
};
use concat_host::Session;
use concat_host::projects;
use concat_host::session::EditorView;
use concat_project::Command;
use concat_project::model::VideoSettings;

/// The window, lending its project while `live` is on.
struct Window {
    session: Mutex<Session>,
    live: AtomicBool,
    edits: AtomicUsize,
}

impl Window {
    fn with<T>(
        &self,
        body: impl FnOnce(&mut Session) -> Result<T, ApiError>,
    ) -> Result<T, ApiError> {
        body(&mut self.session.lock().expect("session"))
    }
}

impl WindowLink for Window {
    fn live(&self) -> bool {
        self.live.load(Ordering::SeqCst)
    }
    fn view(&self, _: &str) -> Result<EditorView, ApiError> {
        self.with(|s| Ok(s.view()))
    }
    fn snapshot(&self, _: &str) -> Result<Session, ApiError> {
        self.with(|s| Ok(s.snapshot()))
    }
    fn apply(&self, _: &str, command: Command) -> Result<EditorView, ApiError> {
        self.edits.fetch_add(1, Ordering::SeqCst);
        self.with(|s| {
            s.apply(command)
                .map_err(|e| ApiError::new(ErrorCode::Refused, e))
        })
    }
    fn set_video(&self, _: &str, video: VideoSettings) -> Result<EditorView, ApiError> {
        self.with(|s| {
            s.set_video(video)
                .map_err(|e| ApiError::new(ErrorCode::Refused, e))
        })
    }
    fn undo(&self, _: &str) -> Result<EditorView, ApiError> {
        self.with(|s| Ok(s.undo()))
    }
    fn redo(&self, _: &str) -> Result<EditorView, ApiError> {
        self.with(|s| Ok(s.redo()))
    }
    fn save(&self, _: &str) -> Result<(), ApiError> {
        self.with(|s| s.save(None).map_err(ApiError::failed))
    }
}

/// An API whose window has a project open, its switch `live`.
fn setup(live: bool) -> (Api, tempfile::TempDir, String, Arc<Window>) {
    let scratch = tempfile::tempdir().expect("scratch");
    let dirs = AppDirs {
        config: scratch.path().join("config"),
        data: scratch.path().join("data"),
    };
    let mut api = Api::with_dirs(dirs, Arc::new(|_| {}));
    let location = scratch.path().to_string_lossy().into_owned();
    ok(api.dispatch(Request::ProjectCreate {
        location,
        name: "Live".to_owned(),
        video: None,
    }));
    let path = scratch.path().join("Live").to_string_lossy().into_owned();
    ok(api.dispatch(Request::ProjectClose {
        path: path.clone(),
        save: false,
    }));
    let open = OpenProjects::default();
    api.share_open_projects(open.clone());
    open.claim(&path, Holder::Window)
        .expect("the window has it");
    let info = projects::open(&path).expect("a project");
    let window = Arc::new(Window {
        session: Mutex::new(Session::open_info(&info).expect("opens")),
        live: AtomicBool::new(live),
        edits: AtomicUsize::new(0),
    });
    api.share_window(Arc::clone(&window) as Arc<dyn WindowLink>);
    (api, scratch, path, window)
}

fn ok(response: Response) -> Reply {
    match response {
        Response::Result(reply) => reply,
        Response::Error(error) => panic!("refused: {error}"),
    }
}

fn add_track(path: &str) -> Request {
    Request::EditApply {
        path: path.to_owned(),
        command: Box::new(Command::AddTrack { bottom: false }),
    }
}

/// docs/MCP.md and the `project_open` tool description: `project.live` is
/// among `version`'s capabilities only while the window lets scripts edit.
/// At 6d66da06 `share_window` adds it unconditionally, so a caller is told
/// live mode is on while the switch is off (seen against the real window).
#[test]
fn version_does_not_claim_project_live_while_the_switch_is_off() {
    let (api, _scratch, _path, window) = setup(false);
    assert!(
        !api.version()
            .capabilities
            .contains(&"project.live".to_owned()),
        "switch off, yet version says project.live"
    );
    window.live.store(true, Ordering::SeqCst);
    assert!(
        api.version()
            .capabilities
            .contains(&"project.live".to_owned())
    );
}

/// The behaviour chosen for the project open in the window, while it is
/// lent: the API serves every connection alike and has no caller to let
/// go of, so every call naming the project runs in the window - with no
/// `project.open` first, and after a `project.close` as before it - and
/// `project.close` saves it with `save` and does nothing else. The switch
/// is what stops scripts editing it.
#[test]
fn every_call_naming_the_lent_project_runs_in_the_window_open_or_closed() {
    let (mut api, _scratch, path, window) = setup(true);
    // Never opened: it runs in the window all the same.
    ok(api.dispatch(add_track(&path)));
    assert_eq!(window.edits.load(Ordering::SeqCst), 1);
    ok(api.dispatch(Request::ProjectOpen { path: path.clone() }));
    ok(api.dispatch(Request::ProjectClose {
        path: path.clone(),
        save: false,
    }));
    // Closed: still the window's, still edited there.
    ok(api.dispatch(add_track(&path)));
    assert_eq!(window.edits.load(Ordering::SeqCst), 2);
    let tracks = || {
        window
            .with(|session| Ok(session.project().active().tracks.len()))
            .expect("tracks")
    };
    let before = tracks();
    // A read after the close is answered by the window.
    ok(api.dispatch(Request::ProjectGet { path: path.clone() }));
    // The switch off is what stops it.
    window.live.store(false, Ordering::SeqCst);
    match api.dispatch(add_track(&path)) {
        Response::Error(error) => assert_eq!(error.code, ErrorCode::NotOpen, "{error}"),
        Response::Result(_) => panic!("an edit landed with the switch off"),
    }
    assert_eq!(window.edits.load(Ordering::SeqCst), 2);
    assert_eq!(tracks(), before);
}
