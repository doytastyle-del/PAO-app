// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! Live mode through a real server: a caller on a socket edits the project
//! a window has open, and the window is a thread of its own that runs what
//! it is handed, the way the window's event loop does
//! ([`concat_api::live`]). What a stop does to a request still on its way,
//! and what a window that never answers costs, are the server's to get
//! right, so they are tried here.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use concat_api::live::{self, Lease, Patience};
use concat_api::{Api, ApiError, AppDirs, ErrorCode, Holder, OpenProjects, Request, WindowLink};
use concat_host::session::EditorView;
use concat_host::{Session, projects};
use concat_project::Command;
use concat_project::model::VideoSettings;

use crate::client::Client;
use crate::tests::TOKEN;
use crate::{Config, Server};

/// Short enough for a test, shaped like the window's.
const QUICK: Patience = Patience {
    start: Duration::from_millis(300),
    finish: Duration::from_millis(600),
    slice: Duration::from_millis(10),
};

/// What the window's thread is handed: a turn with its session.
type Job = Box<dyn FnOnce(&mut Session) + Send>;

/// The window: a session on a thread of its own, running what it is handed
/// in order, unless it is held - busy with something of its own.
struct Window {
    session: Arc<Mutex<Session>>,
    jobs: Mutex<Option<Sender<Job>>>,
    held: Arc<(Mutex<bool>, Condvar)>,
    /// How many turns reached the window's thread.
    seen: Arc<AtomicUsize>,
    /// How many requests the window ran.
    ran: Arc<AtomicUsize>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Window {
    fn open(path: &str) -> Arc<Window> {
        let info = projects::open(path).expect("a project");
        let session = Arc::new(Mutex::new(Session::open_info(&info).expect("opens")));
        let held = Arc::new((Mutex::new(false), Condvar::new()));
        let (jobs, queue) = mpsc::channel::<Job>();
        let seen = Arc::new(AtomicUsize::new(0));
        let thread = {
            let session = Arc::clone(&session);
            let held = Arc::clone(&held);
            let seen = Arc::clone(&seen);
            std::thread::spawn(move || {
                for job in queue {
                    seen.fetch_add(1, Ordering::SeqCst);
                    let (lock, ready) = &*held;
                    let mut busy = lock.lock().expect("held");
                    while *busy {
                        busy = ready.wait(busy).expect("held");
                    }
                    drop(busy);
                    job(&mut session.lock().expect("session"));
                }
            })
        };
        Arc::new(Window {
            session,
            jobs: Mutex::new(Some(jobs)),
            held,
            seen,
            ran: Arc::new(AtomicUsize::new(0)),
            thread: Mutex::new(Some(thread)),
        })
    }

    fn hold(&self, busy: bool) {
        let (lock, ready) = &*self.held;
        *lock.lock().expect("held") = busy;
        ready.notify_all();
    }

    fn tracks(&self) -> usize {
        self.session
            .lock()
            .expect("session")
            .project()
            .active()
            .tracks
            .len()
    }

    /// Waits until the window has run everything it was handed before now.
    fn settle(&self) {
        let (done, wait) = mpsc::channel();
        if let Some(jobs) = self.jobs.lock().expect("jobs").as_ref() {
            let _ = jobs.send(Box::new(move |_| {
                let _ = done.send(());
            }));
        }
        wait.recv_timeout(Duration::from_secs(5))
            .expect("the window settles");
    }

    /// Ends the window's thread.
    fn close(&self) {
        self.hold(false);
        self.jobs.lock().expect("jobs").take();
        if let Some(thread) = self.thread.lock().expect("thread").take() {
            thread.join().expect("the window's thread");
        }
    }
}

/// The server's way to the window, as the app's `crate::live` is: each
/// call an errand under the server's lease, run on the window's thread.
struct Link {
    window: Arc<Window>,
    lease: Lease,
}

impl Link {
    fn on_window<T: Send + 'static>(
        &self,
        path: &str,
        body: impl FnOnce(&mut Session) -> Result<T, ApiError> + Send + 'static,
    ) -> Result<T, ApiError> {
        if !self.lease.held() {
            return Err(live::gone());
        }
        let (errand, waiter) = live::errand(&self.lease);
        let path = path.to_owned();
        let ran = Arc::clone(&self.window.ran);
        let job: Job = Box::new(move |session: &mut Session| {
            if !errand.start() {
                return;
            }
            ran.fetch_add(1, Ordering::SeqCst);
            let result = if session.path() == path {
                body(session)
            } else {
                Err(ApiError::new(ErrorCode::NotOpen, "moved on"))
            };
            errand.answer(result);
        });
        let sent = self
            .window
            .jobs
            .lock()
            .expect("jobs")
            .as_ref()
            .is_some_and(|jobs| jobs.send(job).is_ok());
        if !sent {
            return Err(live::gone());
        }
        waiter.wait(&QUICK)
    }
}

impl WindowLink for Link {
    fn live(&self) -> bool {
        true
    }
    fn view(&self, path: &str) -> Result<EditorView, ApiError> {
        self.on_window(path, |session| Ok(session.view()))
    }
    fn snapshot(&self, path: &str) -> Result<Session, ApiError> {
        self.on_window(path, |session| Ok(session.snapshot()))
    }
    fn apply(&self, path: &str, command: Command) -> Result<EditorView, ApiError> {
        self.on_window(path, |session| {
            session
                .apply(command)
                .map_err(|message| ApiError::new(ErrorCode::Refused, message))
        })
    }
    fn set_video(&self, path: &str, video: VideoSettings) -> Result<EditorView, ApiError> {
        self.on_window(path, move |session| {
            session
                .set_video(video)
                .map_err(|message| ApiError::new(ErrorCode::Refused, message))
        })
    }
    fn undo(&self, path: &str) -> Result<EditorView, ApiError> {
        self.on_window(path, |session| Ok(session.undo()))
    }
    fn redo(&self, path: &str) -> Result<EditorView, ApiError> {
        self.on_window(path, |session| Ok(session.redo()))
    }
    fn save(&self, path: &str) -> Result<(), ApiError> {
        self.on_window(path, |session| session.save(None).map_err(ApiError::failed))
    }
}

/// A server whose API lends `window`'s project under `lease`, and the
/// project's path.
struct Bench {
    server: Server,
    window: Arc<Window>,
    lease: Lease,
    path: String,
    _scratch: tempfile::TempDir,
}

impl Bench {
    fn new() -> Bench {
        let scratch = tempfile::tempdir().expect("scratch");
        let info = projects::create(
            &scratch.path().to_string_lossy(),
            "On screen",
            1280,
            720,
            30,
            1,
            [0, 0, 0, 255],
        )
        .expect("a project");
        let path = info.path.clone();
        let open = OpenProjects::default();
        open.claim(&path, Holder::Window)
            .expect("the window has it");
        let window = Window::open(&path);
        let lease = Lease::new();
        let link = Arc::new(Link {
            window: Arc::clone(&window),
            lease: lease.clone(),
        });
        let dirs = AppDirs {
            config: scratch.path().join("config"),
            data: scratch.path().join("data"),
        };
        let config = Config {
            json: Some("127.0.0.1:0".parse().expect("an address")),
            token: Some(TOKEN.to_owned()),
            roots: vec![scratch.path().to_path_buf()],
            ..Config::default()
        };
        let server = Server::start(config, move |events| {
            let mut api = Api::with_dirs(dirs, events);
            api.share_open_projects(open);
            api.share_window(link);
            Ok(api)
        })
        .expect("starts");
        Bench {
            server,
            window,
            lease,
            path,
            _scratch: scratch,
        }
    }

    fn client(&self) -> Client {
        Client::connect(
            self.server.json_addr().expect("listening"),
            TOKEN,
            Duration::from_secs(5),
        )
        .expect("in")
    }

    fn add_track(&self) -> Request {
        Request::EditApply {
            path: self.path.clone(),
            command: Box::new(Command::AddTrack { bottom: false }),
        }
    }
}

#[test]
fn a_live_edit_over_json_rpc_reaches_the_window() {
    let bench = Bench::new();
    let mut client = bench.client();
    let before = bench.window.tracks();

    let opened = client
        .call(&Request::ProjectOpen {
            path: bench.path.clone(),
        })
        .expect("attached");
    assert_eq!(opened["canUndo"], false);
    let edited = client.call(&bench.add_track()).expect("edited");
    assert_eq!(edited["canUndo"], true, "in the window's history");
    assert_eq!(bench.window.tracks(), before + 1, "the window's session");
    let got = client
        .call(&Request::ProjectGet {
            path: bench.path.clone(),
        })
        .expect("read");
    assert_eq!(got["canUndo"], true);
    client
        .call(&Request::EditUndo {
            path: bench.path.clone(),
        })
        .expect("undone");
    assert_eq!(bench.window.tracks(), before);
    client
        .call(&Request::ProjectClose {
            path: bench.path.clone(),
            save: false,
        })
        .expect("let go");

    bench.server.stop();
    bench.window.close();
}

#[test]
fn a_stopped_server_runs_no_queued_live_edit() {
    let bench = Bench::new();
    let before = bench.window.tracks();
    bench.window.hold(true);
    let mut client = bench.client();
    let edit = bench.add_track();
    let caller = std::thread::spawn(move || client.call(&edit));
    // The edit reaches the window, and waits behind whatever holds it.
    // Seconds allowed, not the patience: a loaded machine is slow to get
    // a thread going, and a caller that gave up is still refused below.
    let queued = Instant::now();
    while bench.window.seen.load(Ordering::SeqCst) == 0 {
        assert!(
            queued.elapsed() < Duration::from_secs(5),
            "the edit reached the window"
        );
        std::thread::sleep(Duration::from_millis(5));
    }

    let stopping = Instant::now();
    bench.lease.end();
    bench.server.stop();
    assert!(
        stopping.elapsed() < Duration::from_secs(2),
        "the stop waits for nobody: {:?}",
        stopping.elapsed()
    );
    let heard = caller.join().expect("the caller");
    // The stop waits for the call in flight to be answered before it hangs
    // up, so the caller hears why: nothing changed - unless it gave up on
    // a slow machine first, which says the same.
    match heard {
        Err(error) => assert!(
            matches!(error.code, ErrorCode::NotOpen | ErrorCode::Busy),
            "the caller hears it did not land: {error}"
        ),
        Ok(value) => panic!("the edit was answered as landed: {value}"),
    }

    bench.window.hold(false);
    bench.window.settle();
    assert_eq!(bench.window.tracks(), before, "and it never lands");
    assert_eq!(bench.window.ran.load(Ordering::SeqCst), 0);
    bench.window.close();
}

#[test]
fn a_window_that_never_answers_costs_a_timeout_and_stop_returns() {
    let bench = Bench::new();
    let before = bench.window.tracks();
    bench.window.hold(true);
    let mut client = bench.client();

    let asked = Instant::now();
    let refused = client.call(&bench.add_track()).expect_err("not in time");
    assert_eq!(refused.code, ErrorCode::Busy, "{refused}");
    assert!(
        asked.elapsed() < QUICK.start + Duration::from_secs(1),
        "bounded by the patience: {:?}",
        asked.elapsed()
    );
    // The next caller is not stuck behind it.
    let version = client.call(&Request::Version);
    assert!(version.is_ok(), "{version:?}");

    let stopping = Instant::now();
    bench.server.stop();
    assert!(stopping.elapsed() < Duration::from_secs(2));

    // When the window gets to it at last, the edit its caller was told
    // had not run does not run.
    bench.window.hold(false);
    bench.window.settle();
    assert_eq!(bench.window.tracks(), before);
    assert_eq!(bench.window.ran.load(Ordering::SeqCst), 0);
    bench.window.close();
}
