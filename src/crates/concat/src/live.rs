// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! Live mode (#337): the project on screen, lent to the API's server.
//!
//! The server runs the API on a thread of its own; the window's state never
//! leaves the event-loop thread. So a request naming the project on screen
//! is not run where it arrives: the server's thread hands it to the event
//! loop with `slint::invoke_from_event_loop`, the window runs it against
//! its own session the way one of its own edits runs - one undo step, the
//! caches and the monitor brought up to date, the project marked unsaved,
//! the state published - and the answer goes back over a channel while the
//! server's thread waits ([`concat_api::live`]).
//!
//! What keeps the two threads apart:
//!
//! - The window never waits on the server. The server's thread waits, for
//!   a bounded time ([`Patience::WINDOW`]), and a request the window did
//!   not get to in that time is abandoned and never runs: the caller hears
//!   `busy`, with nothing changed.
//! - Each server holds a [`Lease`], ended before the server is stopped or
//!   restarted and when the window closes: a request still queued then is
//!   never run, and its caller is answered at once.
//! - A request that finds the window's state borrowed - a native dialog
//!   running its own loop under a handler - or, for an edit, the person in
//!   the middle of a drag, is put off for [`RETRY`] and tried again, so a
//!   drag is never cut short under the pointer; a request still put off at
//!   the caller's patience is abandoned like any other.
//! - A script's undo takes back only steps made through its own server
//!   ([`AgentSteps`], one per [`Lease`]): once the person - or a caller of
//!   another server - has edited, the newest step is not this server's,
//!   and the undo is refused rather than taking it back. Callers sharing
//!   one server share its steps.
//!
//! Reads - a frame, the document, an export - are answered from a copy of
//! the session taken on the window's thread ([`concat_host::Session::snapshot`])
//! and rendered on the server's, so a preview never holds up the window.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use concat_api::live::{self, Errand, Lease, Patience};
use concat_api::{ApiError, ErrorCode, WindowLink};
use concat_host::session::EditorView;
use concat_host::{Session, projects};
use concat_project::Command;
use concat_project::model::VideoSettings;

use crate::host::Shell;
use crate::studio::{Studio, same_folder};

/// How long a request that cannot run yet waits before it is tried again.
const RETRY: Duration = Duration::from_millis(50);

/// The window's side of [`WindowLink`], made for each server that lends
/// the project on screen.
pub struct Live {
    /// Whether the project may be lent just now: the Automation page's
    /// switch, shared with the window.
    switch: Arc<AtomicBool>,
    /// The server's hold on the window; see [`Lease`].
    lease: Lease,
}

impl Live {
    /// The window's project, lent while `switch` is on and `lease` held.
    pub fn new(switch: Arc<AtomicBool>, lease: Lease) -> Live {
        Live { switch, lease }
    }

    /// Runs `body` on the event loop against the window's state, when the
    /// window still has `path` open, the switch is still on and the lease
    /// still held by the time it gets there, and waits for the answer.
    fn on_window<T: Send + 'static>(
        &self,
        path: &str,
        kind: Kind,
        body: impl FnOnce(&mut Studio) -> Result<T, ApiError> + Send + 'static,
    ) -> Result<T, ApiError> {
        if !self.lease.held() {
            return Err(live::gone());
        }
        let (errand, waiter) = live::errand(&self.lease);
        let attempt = Attempt {
            errand,
            path: path.to_owned(),
            kind,
            switch: Arc::clone(&self.switch),
            body: Box::new(body),
        };
        // An event loop that has ended drops the attempt, and with it the
        // errand: the waiter hears the window is gone.
        slint::invoke_from_event_loop(move || attempt.run()).map_err(|_| live::gone())?;
        waiter.wait(&Patience::WINDOW)
    }
}

impl WindowLink for Live {
    fn live(&self) -> bool {
        self.switch.load(Ordering::Relaxed)
    }

    fn view(&self, path: &str) -> Result<EditorView, ApiError> {
        self.on_window(path, Kind::Read, |studio| Ok(session(studio)?.view()))
    }

    fn snapshot(&self, path: &str) -> Result<Session, ApiError> {
        self.on_window(path, Kind::Read, |studio| Ok(session(studio)?.snapshot()))
    }

    fn apply(&self, path: &str, command: Command) -> Result<EditorView, ApiError> {
        let caller = self.lease.id();
        self.on_window(path, Kind::Change, move |studio| {
            refusal(studio.script_apply(caller, command))
        })
    }

    fn set_video(&self, path: &str, video: VideoSettings) -> Result<EditorView, ApiError> {
        // The timeline on screen, as the window's own frame setting picks
        // it, through the same edit and its HDR notice.
        let caller = self.lease.id();
        self.on_window(path, Kind::Change, move |studio| {
            let timeline_id = session(studio)?.project().active_timeline_id.clone();
            refusal(studio.script_apply(caller, Command::SetTimelineVideo { timeline_id, video }))
        })
    }

    fn undo(&self, path: &str) -> Result<EditorView, ApiError> {
        let caller = self.lease.id();
        self.on_window(path, Kind::Change, move |studio| {
            refusal(studio.script_undo(caller))
        })
    }

    fn redo(&self, path: &str) -> Result<EditorView, ApiError> {
        let caller = self.lease.id();
        self.on_window(path, Kind::Change, move |studio| {
            refusal(studio.script_redo(caller))
        })
    }

    fn save(&self, path: &str) -> Result<(), ApiError> {
        // The document is taken on the window's thread, as its Save takes
        // it, and written here, so the caller hears how the write went and
        // the window is not held up by the disk. The window is told after,
        // and marks the project saved only if nothing changed meanwhile.
        let (folder, document, ticket, revision) = self.on_window(path, Kind::Read, |studio| {
            studio.prepare_script_save().ok_or_else(no_project)
        })?;
        let written = projects::save_ordered(&folder, &document, ticket).map(drop);
        let told = written.clone();
        let _ = slint::invoke_from_event_loop(move || {
            Shell::with(|shell, app| {
                // Busy under a dialog: the project stays marked unsaved,
                // which the next autosave puts right.
                let Ok(mut studio) = shell.studio.try_borrow_mut() else {
                    return;
                };
                studio.script_saved(&folder, revision, &told);
                drop(studio);
                shell.studio.borrow().publish_status(&app);
            });
        });
        written.map_err(ApiError::failed)
    }
}

/// What a request does to the window: reads it, or changes it - which
/// waits for a drag to end, and is published once it lands.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Read,
    Change,
}

/// What a request does on the window's thread, once it may.
type Body<T> = Box<dyn FnOnce(&mut Studio) -> Result<T, ApiError> + Send>;

/// One request on the window's thread, as many times as it takes to run
/// it, put it off again, or refuse it.
struct Attempt<T> {
    errand: Errand<T>,
    path: String,
    kind: Kind,
    switch: Arc<AtomicBool>,
    body: Body<T>,
}

impl<T: Send + 'static> Attempt<T> {
    /// Runs on the event loop: the request, or a later try at it.
    fn run(self) {
        // Its caller gave up, or its server is stopping: nothing to do. A
        // caller still waiting is answered by its own clock.
        if !self.errand.wanted() {
            return;
        }
        let mut pending = Some(self);
        let mut later = None;
        Shell::with(|shell, app| {
            let Some(attempt) = pending.take() else {
                return;
            };
            let Ok(mut studio) = shell.studio.try_borrow_mut() else {
                later = Some(attempt);
                return;
            };
            let gate = Gate {
                same_project: studio
                    .session
                    .as_ref()
                    .is_some_and(|session| same_folder(session.path(), &attempt.path)),
                live: attempt.switch.load(Ordering::Relaxed),
                dragging: studio.dragging(),
                change: attempt.kind == Kind::Change,
            };
            match admit(&gate, &attempt.path) {
                Admit::Wait => later = Some(attempt),
                Admit::Refuse(error) => attempt.errand.answer(Err(error)),
                Admit::Run => {
                    let Attempt {
                        errand, kind, body, ..
                    } = attempt;
                    if !errand.start() {
                        return;
                    }
                    let result = body(&mut studio);
                    drop(studio);
                    if kind == Kind::Change {
                        // As a handler does: what the edit changed drawn
                        // before the caller hears it landed.
                        shell.studio.borrow_mut().refresh_art();
                        shell.studio.borrow().publish(&app, &shell.models);
                    }
                    errand.answer(result);
                }
            }
        });
        if let Some(attempt) = later {
            slint::Timer::single_shot(RETRY, move || attempt.run());
        }
        // Still pending: the window is gone. Dropped here, the errand tells
        // its caller so.
    }
}

/// What the window's thread knows when a request reaches it.
#[derive(Clone, Copy, Debug)]
struct Gate {
    /// The window still has the request's project open.
    same_project: bool,
    /// The switch still lends it.
    live: bool,
    /// The person is in the middle of a drag.
    dragging: bool,
    /// The request changes the project.
    change: bool,
}

/// What becomes of a request that reached the window's thread.
#[derive(Debug, PartialEq)]
enum Admit {
    Run,
    /// Tried again in a moment: a drag is under way.
    Wait,
    Refuse(ApiError),
}

fn admit(gate: &Gate, path: &str) -> Admit {
    if !gate.same_project || !gate.live {
        return Admit::Refuse(not_open(path));
    }
    if gate.change && gate.dragging {
        return Admit::Wait;
    }
    Admit::Run
}

/// Which steps at the top of the window's history are one server's own:
/// what an undo and a redo through that server may take back, and nothing
/// else. The window keeps one per server, by its lease's id.
///
/// Known only while the window's revision is the one that server's last
/// step left; any other change - the person's edit or undo, another
/// server's edit - moves it on, and from then on its callers may undo
/// nothing until they edit again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct AgentSteps {
    /// The window's revision as the script's last step left it.
    at: Option<u64>,
    /// The script's steps on top of the undo history.
    undo: u32,
    /// The script's steps on top of the redo history.
    redo: u32,
}

impl AgentSteps {
    /// A script's edit took the window from revision `before` to `after`,
    /// recording a step of history or not (a value already in place, a
    /// tab switched).
    pub(crate) fn edited(&mut self, before: u64, after: u64, recorded: bool) {
        let ours = self.at == Some(before);
        if recorded {
            self.undo = if ours { self.undo + 1 } else { 1 };
            self.redo = 0;
        } else if !ours {
            self.undo = 0;
            self.redo = 0;
        }
        self.at = Some(after);
    }

    /// Whether a script's undo at revision `now` takes back its own step.
    pub(crate) fn may_undo(&self, now: u64) -> bool {
        self.at == Some(now) && self.undo > 0
    }

    /// A script's undo landed, at revision `after`.
    pub(crate) fn undone(&mut self, after: u64) {
        self.undo = self.undo.saturating_sub(1);
        self.redo += 1;
        self.at = Some(after);
    }

    /// Whether a script's redo at revision `now` brings back its own step.
    pub(crate) fn may_redo(&self, now: u64) -> bool {
        self.at == Some(now) && self.redo > 0
    }

    /// A script's redo landed, at revision `after`.
    pub(crate) fn redone(&mut self, after: u64) {
        self.redo = self.redo.saturating_sub(1);
        self.undo += 1;
        self.at = Some(after);
    }
}

/// Whether a script's save of the document taken at revision `written_at`
/// leaves the window at revision `now` with nothing unsaved: only when it
/// was written, and nothing has changed since it was taken.
pub(crate) fn saved_clean(now: u64, written_at: u64, written: &Result<(), String>) -> bool {
    written.is_ok() && now == written_at
}

/// The edit layer's no, or a script's undo the window will not take, as
/// the refusal a caller is told.
fn refusal(outcome: Option<Result<EditorView, String>>) -> Result<EditorView, ApiError> {
    outcome
        .ok_or_else(no_project)?
        .map_err(|message| ApiError::new(ErrorCode::Refused, message))
}

fn session(studio: &Studio) -> Result<&Session, ApiError> {
    studio.session.as_ref().ok_or_else(no_project)
}

fn not_open(path: &str) -> ApiError {
    ApiError::new(
        ErrorCode::NotOpen,
        format!("{path} is no longer open in the window, or no longer lent to scripts"),
    )
}

fn no_project() -> ApiError {
    ApiError::new(ErrorCode::NotOpen, "the window has no project open")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gate() -> Gate {
        Gate {
            same_project: true,
            live: true,
            dragging: false,
            change: true,
        }
    }

    #[test]
    fn a_request_for_the_project_on_screen_runs() {
        assert_eq!(admit(&gate(), "/p"), Admit::Run);
    }

    #[test]
    fn a_drag_in_progress_puts_an_edit_off_and_lets_a_read_through() {
        let dragging = Gate {
            dragging: true,
            ..gate()
        };
        assert_eq!(admit(&dragging, "/p"), Admit::Wait);
        let read = Gate {
            change: false,
            ..dragging
        };
        assert_eq!(admit(&read, "/p"), Admit::Run);
    }

    #[test]
    fn another_project_or_the_switch_off_is_not_open() {
        for gate in [
            Gate {
                same_project: false,
                ..gate()
            },
            Gate {
                live: false,
                ..gate()
            },
            Gate {
                live: false,
                dragging: true,
                ..gate()
            },
        ] {
            match admit(&gate, "/p") {
                Admit::Refuse(error) => assert_eq!(error.code, ErrorCode::NotOpen),
                other => panic!("{gate:?} gave {other:?}"),
            }
        }
    }

    #[test]
    fn a_script_undoes_its_own_steps_and_no_more() {
        let mut steps = AgentSteps::default();
        assert!(!steps.may_undo(0), "nothing of its own yet");
        steps.edited(0, 1, true);
        steps.edited(1, 2, true);
        assert!(steps.may_undo(2));
        steps.undone(3);
        assert!(steps.may_undo(3), "its first step is under the second");
        steps.undone(4);
        assert!(!steps.may_undo(4), "and under that is not its own");
        assert!(steps.may_redo(4));
        steps.redone(5);
        assert!(steps.may_undo(5));
    }

    #[test]
    fn agent_undo_refused_after_a_user_edit() {
        let mut steps = AgentSteps::default();
        steps.edited(4, 5, true);
        // The person edits: the window's revision moves on.
        assert!(!steps.may_undo(6));
        assert!(!steps.may_redo(6));
        // The script's next edit is a step of its own again, alone.
        steps.edited(6, 7, true);
        assert!(steps.may_undo(7));
        steps.undone(8);
        assert!(!steps.may_undo(8), "the person's step is under it");
    }

    #[test]
    fn an_edit_that_records_no_step_leaves_the_count_as_it_was() {
        let mut steps = AgentSteps::default();
        steps.edited(0, 1, true);
        // A value already in place: the revision moves, the history not.
        steps.edited(1, 2, false);
        assert!(steps.may_undo(2));
        steps.undone(3);
        assert!(!steps.may_undo(3));
        // ... and after the person's edit, it is nothing of the script's.
        let mut steps = AgentSteps::default();
        steps.edited(0, 1, true);
        steps.edited(5, 6, false);
        assert!(!steps.may_undo(6));
    }

    #[test]
    fn one_server_s_undo_never_takes_back_another_s_step() {
        // The window keeps one count per server.
        let (mut first, mut second) = (AgentSteps::default(), AgentSteps::default());
        first.edited(0, 1, true);
        second.edited(1, 2, true);
        assert!(!first.may_undo(2), "the newest step is the other server's");
        assert!(second.may_undo(2));
        second.undone(3);
        assert!(!first.may_undo(3), "and under it, it has moved on");
        assert!(
            !second.may_undo(3),
            "the first server's step is not its own"
        );
    }

    #[test]
    fn a_script_s_save_marks_the_project_saved_only_when_nothing_moved() {
        assert!(saved_clean(7, 7, &Ok(())));
        assert!(!saved_clean(8, 7, &Ok(())), "an edit landed meanwhile");
        assert!(!saved_clean(7, 7, &Err("disk full".to_owned())));
    }

    #[test]
    fn a_script_s_new_edit_ends_what_it_could_redo() {
        let mut steps = AgentSteps::default();
        steps.edited(0, 1, true);
        steps.undone(2);
        assert!(steps.may_redo(2));
        steps.edited(2, 3, true);
        assert!(!steps.may_redo(3));
        assert!(steps.may_undo(3));
    }
}
