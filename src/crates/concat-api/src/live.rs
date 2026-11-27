// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! Live mode's hand-off: one request carried from the API's thread to the
//! window's, and the wait for its answer ([`crate::WindowLink`], #337).
//!
//! The API's thread hands the window an [`Errand`] - through whatever puts
//! work on the window's event loop - and waits on its [`Waiter`]. Three
//! rules keep the two threads from hurting each other:
//!
//! - **A request runs once or never.** An errand is pending until the
//!   window starts it ([`Errand::start`]); a caller that stops waiting
//!   first marks it abandoned, and an abandoned errand never runs. So a
//!   caller told [`ErrorCode::Busy`] knows nothing changed and may send it
//!   again, and a request is never applied after its caller heard it was
//!   not. A request the window has started is waited for to its end.
//! - **A stopped server applies nothing.** Every errand holds its server's
//!   [`Lease`]; once the lease is ended - the server being stopped or
//!   restarted, the window closing - an errand still queued never starts,
//!   and a caller still waiting is answered at its next look.
//! - **The window never waits on the API.** Only the API's thread blocks,
//!   and only for as long as [`Patience`] allows, looking at the lease
//!   every [`Patience::slice`]; the window's thread runs an errand when it
//!   gets to it, or puts it off, and never blocks on the caller.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use crate::{ApiError, ErrorCode};

/// The errand is waiting for the window.
const PENDING: u8 = 0;
/// The window has started it; it will answer.
const RUNNING: u8 = 1;
/// Its caller stopped waiting before the window started it; it never runs.
const ABANDONED: u8 = 2;

/// How long a caller waits for the window, and how often it looks up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Patience {
    /// How long the window has to start a request before the caller gives
    /// up on it, with nothing changed.
    pub start: Duration,
    /// How long, past `start`, a request the window has started may take
    /// to answer before the caller stops waiting for it.
    pub finish: Duration,
    /// How often the waiting caller looks at its server's lease.
    pub slice: Duration,
}

impl Patience {
    /// The window's: a few seconds to get to a request - behind a drag, a
    /// dialog or a burst of its own work - and a minute to run one.
    pub const WINDOW: Patience = Patience {
        start: Duration::from_secs(10),
        finish: Duration::from_secs(60),
        slice: Duration::from_millis(100),
    };
}

/// Whether one server may still reach the window: held while it runs, and
/// ended - for good - before it is stopped or restarted, and when the
/// window closes. Cheap to clone; every clone is the same lease, with the
/// same [`Lease::id`].
#[derive(Clone, Debug)]
pub struct Lease {
    held: Arc<AtomicBool>,
    id: u64,
}

/// The next lease's id.
static NEXT_LEASE: AtomicU64 = AtomicU64::new(1);

impl Default for Lease {
    fn default() -> Lease {
        Lease::new()
    }
}

impl Lease {
    /// A lease that is held.
    pub fn new() -> Lease {
        Lease {
            held: Arc::new(AtomicBool::new(true)),
            id: NEXT_LEASE.fetch_add(1, Ordering::Relaxed),
        }
    }

    /// Ends the lease: no errand under it starts from now on.
    pub fn end(&self) {
        self.held.store(false, Ordering::SeqCst);
    }

    /// Whether the lease is still held.
    pub fn held(&self) -> bool {
        self.held.load(Ordering::SeqCst)
    }

    /// Which server this is, unique in the process: what the window files
    /// a caller's own steps under, so one server's undo never takes back
    /// another's.
    pub fn id(&self) -> u64 {
        self.id
    }
}

/// One request on its way to the window's thread, with the way back.
/// Dropped unanswered, the caller hears that the window is gone.
pub struct Errand<T> {
    state: Arc<AtomicU8>,
    lease: Lease,
    reply: Sender<Result<T, ApiError>>,
}

/// The caller's end of an [`Errand`].
pub struct Waiter<T> {
    state: Arc<AtomicU8>,
    lease: Lease,
    answer: Receiver<Result<T, ApiError>>,
}

/// A new errand under `lease`, and its waiter.
pub fn errand<T>(lease: &Lease) -> (Errand<T>, Waiter<T>) {
    let state = Arc::new(AtomicU8::new(PENDING));
    let (reply, answer) = mpsc::channel();
    (
        Errand {
            state: Arc::clone(&state),
            lease: lease.clone(),
            reply,
        },
        Waiter {
            state,
            lease: lease.clone(),
            answer,
        },
    )
}

impl<T> Errand<T> {
    /// Whether the request may still run: its caller is waiting and its
    /// server's lease is held. A window that cannot run it yet looks here
    /// before it puts it off again.
    pub fn wanted(&self) -> bool {
        self.lease.held() && self.state.load(Ordering::SeqCst) == PENDING
    }

    /// Marks the request started, just before the window runs it. False
    /// when its caller gave up or its server stopped first: then it must
    /// not run, and nobody is left to answer.
    pub fn start(&self) -> bool {
        self.lease.held()
            && self
                .state
                .compare_exchange(PENDING, RUNNING, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
    }

    /// Answers the caller: the result of a request that ran, or why one
    /// did not.
    pub fn answer(self, result: Result<T, ApiError>) {
        // The receiver gone means the caller stopped waiting; nobody is
        // left to tell.
        let _ = self.reply.send(result);
    }
}

impl<T> Waiter<T> {
    /// Waits for the answer, within `patience`.
    ///
    /// A request the window has not started when the lease ends is
    /// [`gone`]; one it has not started within [`Patience::start`] is
    /// [`not_run`], and from then on never will be. One it has started is
    /// waited for, past `start` by up to [`Patience::finish`], and then is
    /// [`no_reply`]: it may have been applied.
    pub fn wait(self, patience: &Patience) -> Result<T, ApiError> {
        let began = Instant::now();
        loop {
            match self.answer.recv_timeout(patience.slice) {
                Ok(result) => return result,
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(if self.state.load(Ordering::SeqCst) == RUNNING {
                        no_reply()
                    } else {
                        gone()
                    });
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            let waited = began.elapsed();
            if !self.lease.held() && self.abandon() {
                return Err(gone());
            }
            if waited >= patience.start && self.abandon() {
                return Err(not_run(patience.start));
            }
            if waited >= patience.start + patience.finish {
                return Err(no_reply());
            }
        }
    }

    /// Gives up on a request the window has not started: true when it was
    /// still pending and now never runs, false when it is running.
    fn abandon(&self) -> bool {
        match self
            .state
            .compare_exchange(PENDING, ABANDONED, Ordering::SeqCst, Ordering::SeqCst)
        {
            Ok(_) => true,
            Err(now) => now == ABANDONED,
        }
    }
}

/// The window is closing, or the server the request came through is being
/// stopped: nothing was changed.
pub fn gone() -> ApiError {
    ApiError::new(
        ErrorCode::NotOpen,
        "the window is closing, or the server this came through is stopping: nothing was changed",
    )
}

/// The window did not get to the request in time: nothing was changed, and
/// it is safe to send again.
pub fn not_run(within: Duration) -> ApiError {
    ApiError::new(
        ErrorCode::Busy,
        format!(
            "the window did not get to this within {} s - the person may be dragging something, or a dialog is open: nothing was changed, so it is safe to send again",
            within.as_secs_f32()
        ),
    )
}

/// The window started the request and did not answer in time: it may have
/// been applied.
pub fn no_reply() -> ApiError {
    ApiError::failed(
        "the window took this on and did not answer in time: it may have been applied, so read the project before sending it again",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    /// Short enough for a test, with the same shape as the window's.
    const QUICK: Patience = Patience {
        start: Duration::from_millis(200),
        finish: Duration::from_millis(400),
        slice: Duration::from_millis(10),
    };

    /// What a window does with an errand: start it, and run `body` only if
    /// that worked, counting the runs.
    fn run(errand: Errand<u32>, ran: &AtomicUsize, body: impl FnOnce() -> u32) {
        if errand.start() {
            ran.fetch_add(1, Ordering::SeqCst);
            errand.answer(Ok(body()));
        }
    }

    #[test]
    fn an_errand_the_window_runs_answers_its_caller() {
        let lease = Lease::new();
        let (errand, waiter) = errand::<u32>(&lease);
        let ran = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&ran);
        let window = std::thread::spawn(move || run(errand, &counted, || 7));
        assert_eq!(waiter.wait(&QUICK), Ok(7));
        window.join().expect("the window");
        assert_eq!(ran.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn abandoned_before_running_is_never_applied() {
        let lease = Lease::new();
        let (errand, waiter) = errand::<u32>(&lease);
        // The window is busy for longer than the caller waits.
        let refused = waiter.wait(&QUICK).expect_err("not answered in time");
        assert_eq!(refused.code, ErrorCode::Busy);
        assert!(refused.message.contains("safe to send again"), "{refused}");
        // ... and gets to it afterwards.
        assert!(!errand.wanted());
        let ran = AtomicUsize::new(0);
        run(errand, &ran, || 7);
        assert_eq!(
            ran.load(Ordering::SeqCst),
            0,
            "a request given up on never runs"
        );
    }

    #[test]
    fn running_at_deadline_is_waited_for() {
        let lease = Lease::new();
        let (errand, waiter) = errand::<u32>(&lease);
        let window = std::thread::spawn(move || {
            assert!(errand.start());
            // Started in time, finished well past the start's patience.
            std::thread::sleep(QUICK.start + Duration::from_millis(150));
            errand.answer(Ok(9));
        });
        assert_eq!(
            waiter.wait(&QUICK),
            Ok(9),
            "a started request is waited for"
        );
        window.join().expect("the window");
    }

    #[test]
    fn a_request_that_never_finishes_costs_its_caller_a_bounded_wait() {
        let lease = Lease::new();
        let (errand, waiter) = errand::<u32>(&lease);
        assert!(errand.start());
        let began = Instant::now();
        let refused = waiter.wait(&QUICK).expect_err("no answer");
        assert_eq!(refused.code, ErrorCode::Failed);
        assert!(
            refused.message.contains("may have been applied"),
            "{refused}"
        );
        assert!(began.elapsed() < QUICK.start + QUICK.finish + Duration::from_millis(500));
        drop(errand);
    }

    #[test]
    fn an_ended_lease_answers_at_once_and_nothing_queued_runs() {
        let lease = Lease::new();
        let (errand, waiter) = errand::<u32>(&lease);
        let stopping = lease.clone();
        let stop = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            stopping.end();
        });
        let began = Instant::now();
        let refused = waiter.wait(&Patience::WINDOW).expect_err("stopped");
        assert_eq!(refused.code, ErrorCode::NotOpen);
        assert!(
            began.elapsed() < Duration::from_secs(1),
            "answered at the next look, not at the window's patience"
        );
        stop.join().expect("the stop");
        let ran = AtomicUsize::new(0);
        assert!(!errand.wanted());
        run(errand, &ran, || 7);
        assert_eq!(
            ran.load(Ordering::SeqCst),
            0,
            "a stopped server applies nothing"
        );
    }

    #[test]
    fn an_errand_under_an_ended_lease_never_starts() {
        let lease = Lease::new();
        lease.end();
        let (errand, _waiter) = errand::<u32>(&lease);
        assert!(!errand.start());
    }

    #[test]
    fn an_errand_dropped_unrun_is_a_window_gone() {
        let lease = Lease::new();
        let (errand, waiter) = errand::<u32>(&lease);
        drop(errand);
        let refused = waiter.wait(&Patience::WINDOW).expect_err("gone");
        assert_eq!(refused.code, ErrorCode::NotOpen);
    }

    #[test]
    fn a_refusal_comes_back_as_it_was_given() {
        let lease = Lease::new();
        let (errand, waiter) = errand::<u32>(&lease);
        errand.answer(Err(ApiError::new(ErrorCode::Refused, "no")));
        let refused = waiter.wait(&QUICK).expect_err("refused");
        assert_eq!(
            (refused.code, refused.message.as_str()),
            (ErrorCode::Refused, "no")
        );
    }
}
