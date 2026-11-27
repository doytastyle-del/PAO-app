// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! The live-mode run (`--smoke-live`): a project open in the window, and a
//! caller on a server of the window's own editing it the way an agent does
//! (#337) - through `crate::live`, the window's event loop and its
//! `Studio`, which no test without a window reaches.
//!
//! The server is made as an assistant inside the window would make one:
//! on loopback with a minted token, listed nowhere, writing only under the
//! run's folder, and lending the project on screen and nothing else. The
//! caller, on a thread of its own, attaches to the project, adds a lane,
//! undoes it, is refused an undo of the person's edit, adds a lane again,
//! is refused an undo once the person has undone that lane with the
//! window's own Undo (⌘Z), and saves it; after each step the window's own
//! state is looked at here, on the event loop.
//! Status 0 with "smoke: live mode ok" in the log, 1 with the reason. The
//! run's project is removed from Recents and from the disk at the end.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use concat_api::live::Lease;
use concat_api::{ApiError, ErrorCode, Request};
use concat_host::projects;
use concat_project::Command;
use serde_json::Value;

use crate::host::Shell;
use crate::studio::Studio;

/// How long one step may take before the run fails on it.
const STEP_LIMIT: Duration = Duration::from_secs(60);

/// Where the run is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Step {
    /// The project made and opened, the server and the caller started.
    Make,
    /// Waiting for the caller's lane to land.
    Edit,
    /// Waiting for the caller's undo.
    Undo,
    /// The person has edited: waiting for the caller's undo to be refused.
    Refuse,
    /// Waiting for the caller's second lane to land.
    Again,
    /// The person undid that lane: waiting for the caller's undo to be
    /// refused.
    RefuseAfterUndo,
    /// Waiting for the caller's save and let-go.
    Close,
}

/// What the caller heard, in order.
enum Heard {
    Opened(Result<Value, ApiError>),
    Edited(Result<Value, ApiError>),
    Undone(Result<Value, ApiError>),
    Refused(Result<Value, ApiError>),
    EditedAgain(Result<Value, ApiError>),
    RefusedAfterUndo(Result<Value, ApiError>),
    Closed(Result<Value, ApiError>),
}

/// What the run holds between steps.
struct Run {
    folder: PathBuf,
    path: String,
    tracks: usize,
    server: Option<concat_server::Server>,
    lease: Lease,
    heard: Receiver<Heard>,
    go: Sender<()>,
}

/// Starts the run's steps on a timer of the window's event loop; the timer
/// is held for as long as the loop runs.
pub(crate) fn drive() -> slint::Timer {
    let folder = std::env::temp_dir().join(format!("concat-smoke-live-{}", std::process::id()));
    log::info!("smoke: live mode, in {}", folder.display());
    let step = Cell::new(Step::Make);
    let since = Cell::new(Instant::now());
    let run: RefCell<Option<Run>> = RefCell::new(None);
    let timer = slint::Timer::default();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(100),
        move || {
            Shell::with(|shell, app| {
                let Ok(mut studio) = shell.studio.try_borrow_mut() else {
                    return;
                };
                let now = step.get();
                let next = match now {
                    Step::Make => Some(make(&mut studio, &folder, &run)),
                    _ => {
                        let mut held = run.borrow_mut();
                        let Some(run) = held.as_mut() else {
                            fail("the run lost its state")
                        };
                        match run.heard.try_recv() {
                            Ok(heard) => Some(check(&mut studio, run, now, heard)),
                            Err(mpsc::TryRecvError::Empty) => None,
                            Err(mpsc::TryRecvError::Disconnected) => {
                                fail("the caller stopped before the run ended")
                            }
                        }
                    }
                };
                match next {
                    Some(next) if next != now => {
                        step.set(next);
                        since.set(Instant::now());
                    }
                    Some(_) => {}
                    None if since.get().elapsed() > STEP_LIMIT => {
                        fail(&format!("waited {} s at {now:?}", STEP_LIMIT.as_secs()))
                    }
                    None => {}
                }
                drop(studio);
                shell.studio.borrow().publish(&app, &shell.models);
            });
        },
    );
    timer
}

/// The project, the server lending it, and the caller.
fn make(studio: &mut Studio, folder: &std::path::Path, run: &RefCell<Option<Run>>) -> Step {
    let _ = std::fs::remove_dir_all(folder);
    if let Err(error) = std::fs::create_dir_all(folder) {
        fail(&format!("could not make {}: {error}", folder.display()));
    }
    let info = projects::create(
        &folder.to_string_lossy(),
        "Live",
        1280,
        720,
        30,
        1,
        [0, 0, 0, 255],
    )
    .unwrap_or_else(|error| fail(&format!("making the project failed: {error}")));
    let path = info.path.clone();
    if let Err(error) = studio.open_project(info) {
        fail(&format!("opening the project failed: {error}"));
    }
    let tracks = tracks(studio);

    let lease = Lease::new();
    let open_projects = studio.host.open_projects.clone();
    let link = Arc::new(crate::live::Live::new(
        Arc::new(AtomicBool::new(true)),
        lease.clone(),
    ));
    let config = concat_server::Config {
        json: Some("127.0.0.1:0".parse().expect("an address")),
        roots: vec![folder.to_path_buf()],
        discovery: None,
        ..concat_server::Config::default()
    };
    let server = concat_server::Server::start(config, move |events| {
        let mut api = concat_api::Api::new(events)?;
        api.share_open_projects(open_projects);
        api.share_window(link);
        api.live_only();
        Ok(api)
    })
    .unwrap_or_else(|error| fail(&format!("the server did not start: {error}")));
    let address = server
        .json_addr()
        .unwrap_or_else(|| fail("the server is not listening"));
    let token = server.token();

    let (tell, heard) = mpsc::channel();
    let (go, wait) = mpsc::channel();
    let asked = path.clone();
    let spawned = std::thread::Builder::new()
        .name("concat smoke caller".to_owned())
        .spawn(move || caller(address, &token, &asked, &tell, &wait));
    if let Err(error) = spawned {
        fail(&format!("the caller did not start: {error}"));
    }
    *run.borrow_mut() = Some(Run {
        folder: folder.to_path_buf(),
        path,
        tracks,
        server: Some(server),
        lease,
        heard,
        go,
    });
    Step::Edit
}

/// The caller: an agent's calls, each told to the window's side, waiting
/// for it to look before the next where the window's state matters.
fn caller(
    address: std::net::SocketAddr,
    token: &str,
    path: &str,
    tell: &Sender<Heard>,
    wait: &Receiver<()>,
) {
    let mut client =
        match concat_server::client::Client::connect(address, token, Duration::from_secs(5)) {
            Ok(client) => client,
            Err(error) => {
                let _ = tell.send(Heard::Opened(Err(ApiError::failed(error))));
                return;
            }
        };
    let path = path.to_owned();
    let mut call = |request: Request| client.call(&request);
    let _ = tell.send(Heard::Opened(call(Request::ProjectOpen {
        path: path.clone(),
    })));
    let _ = tell.send(Heard::Edited(call(Request::EditApply {
        path: path.clone(),
        command: Box::new(Command::AddTrack { bottom: false }),
    })));
    if wait.recv().is_err() {
        return;
    }
    let _ = tell.send(Heard::Undone(call(Request::EditUndo {
        path: path.clone(),
    })));
    if wait.recv().is_err() {
        return;
    }
    let _ = tell.send(Heard::Refused(call(Request::EditUndo {
        path: path.clone(),
    })));
    if wait.recv().is_err() {
        return;
    }
    let _ = tell.send(Heard::EditedAgain(call(Request::EditApply {
        path: path.clone(),
        command: Box::new(Command::AddTrack { bottom: false }),
    })));
    if wait.recv().is_err() {
        return;
    }
    let _ = tell.send(Heard::RefusedAfterUndo(call(Request::EditUndo {
        path: path.clone(),
    })));
    let _ = tell.send(Heard::Closed(call(Request::ProjectClose {
        path,
        save: true,
    })));
}

/// Looks at the window after what the caller heard; the next step.
fn check(studio: &mut Studio, run: &mut Run, now: Step, heard: Heard) -> Step {
    match (now, heard) {
        (Step::Edit, Heard::Opened(result)) => {
            let opened = result.unwrap_or_else(|error| fail(&format!("attaching failed: {error}")));
            if opened["canUndo"] != false {
                fail(&format!("attached to a project with history: {opened}"));
            }
            Step::Edit
        }
        (Step::Edit, Heard::Edited(result)) => {
            let edited =
                result.unwrap_or_else(|error| fail(&format!("the lane was refused: {error}")));
            if tracks(studio) != run.tracks + 1 {
                fail("the caller's lane is not on the window's timeline");
            }
            let undoable = studio
                .session
                .as_ref()
                .is_some_and(|session| session.can_undo());
            if !undoable || edited["canUndo"] != true {
                fail("the caller's lane is not in the window's undo history");
            }
            if !studio.unsaved() {
                fail("the caller's lane did not mark the project unsaved");
            }
            log::info!("smoke: a caller's edit landed in the window, in its history");
            let _ = run.go.send(());
            Step::Undo
        }
        (Step::Undo, Heard::Undone(result)) => {
            result.unwrap_or_else(|error| fail(&format!("the caller's undo failed: {error}")));
            if tracks(studio) != run.tracks {
                fail("the caller's undo did not take its lane back");
            }
            // The person edits: the newest step is theirs now.
            studio.apply(Command::AddTrack { bottom: true });
            let _ = run.go.send(());
            Step::Refuse
        }
        (Step::Refuse, Heard::Refused(result)) => {
            match result {
                Err(error) if error.code == ErrorCode::Refused => {}
                other => fail(&format!(
                    "the caller's undo of the person's edit was not refused: {other:?}"
                )),
            }
            if tracks(studio) != run.tracks + 1 {
                fail("the person's edit did not survive the caller's undo");
            }
            log::info!("smoke: a caller's undo was refused the person's edit");
            let _ = run.go.send(());
            Step::Again
        }
        (Step::Again, Heard::EditedAgain(result)) => {
            result.unwrap_or_else(|error| fail(&format!("the second lane was refused: {error}")));
            if tracks(studio) != run.tracks + 2 {
                fail("the caller's second lane is not on the window's timeline");
            }
            // The person presses Undo: the window's own, which takes back
            // the newest step whoever made it - here the caller's lane.
            studio.undo();
            if tracks(studio) != run.tracks + 1 {
                fail("the person's undo did not take the caller's lane back");
            }
            let _ = run.go.send(());
            Step::RefuseAfterUndo
        }
        (Step::RefuseAfterUndo, Heard::RefusedAfterUndo(result)) => {
            match result {
                Err(error) if error.code == ErrorCode::Refused => {}
                other => fail(&format!(
                    "the caller's undo after the person's undo was not refused: {other:?}"
                )),
            }
            if tracks(studio) != run.tracks + 1 {
                fail("the caller's undo took back a step after the person's undo");
            }
            log::info!("smoke: a caller's undo was refused once the person had undone");
            Step::Close
        }
        (Step::Close, Heard::Closed(result)) => {
            result.unwrap_or_else(|error| fail(&format!("the caller's close failed: {error}")));
            let Some(session) = studio.session.as_ref() else {
                fail("the caller's close closed the window's project")
            };
            let saved = projects::read_document(&run.path)
                .ok()
                .flatten()
                .unwrap_or_else(|| fail("the caller's save wrote nothing"));
            if saved != session.document() {
                fail("the caller's save did not write the window's project");
            }
            finish(studio, run);
        }
        (step, _) => fail(&format!("the caller was heard out of turn at {step:?}")),
    }
}

/// Stops the server, closes and forgets the run's project, and exits 0.
fn finish(studio: &mut Studio, run: &mut Run) -> ! {
    run.lease.end();
    if let Some(server) = run.server.take() {
        server.stop_detached();
    }
    if let Err(error) = studio.close_project() {
        fail(&format!("closing the project failed: {error}"));
    }
    let _ = projects::forget(&studio.host.dirs.config, &run.path);
    let _ = std::fs::remove_dir_all(&run.folder);
    log::info!("smoke: live mode ok");
    crate::leave(0)
}

fn tracks(studio: &Studio) -> usize {
    studio
        .session
        .as_ref()
        .map_or(0, |session| session.project().active().tracks.len())
}

/// Ends the run as failed, with the reason in the log.
fn fail(why: &str) -> ! {
    log::error!("smoke: the live-mode run failed: {why}");
    crate::leave(1)
}
