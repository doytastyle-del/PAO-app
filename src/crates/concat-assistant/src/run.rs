// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! A short-lived command run to its end, or killed at a deadline.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::Error;

/// How often a running command is looked at.
const POLL: Duration = Duration::from_millis(20);

/// How long a pipe may stay open after its command has exited: a process
/// the command left behind can hold it open for good, and what the command
/// itself wrote is in the buffer by then.
const DRAIN: Duration = Duration::from_millis(500);

/// What a finished command wrote, and how it ended.
pub(crate) struct Output {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Runs `command` to its end, its two outputs captured, and kills it once
/// `timeout` has passed. `what` names it in the error.
pub(crate) fn output_within(
    mut command: Command,
    timeout: Duration,
    what: &'static str,
) -> Result<Output, Error> {
    let program = PathBuf::from(command.get_program());
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    no_window(&mut command);
    let mut child = command
        .spawn()
        .map_err(|source| Error::Spawn { program, source })?;
    let stdout = child.stdout.take().map(drain);
    let stderr = child.stderr.take().map(drain);
    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(Error::Io)? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Error::TimedOut {
                what,
                after: timeout,
            });
        }
        thread::sleep(POLL);
    };
    let drained = Instant::now() + DRAIN;
    Ok(Output {
        status,
        stdout: stdout.map(|pipe| pipe.take(drained)).unwrap_or_default(),
        stderr: stderr.map(|pipe| pipe.take(drained)).unwrap_or_default(),
    })
}

/// No console window flashing up behind the app's for a command the app
/// runs on Windows; nothing to do elsewhere.
pub(crate) fn no_window(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = command;
}

/// A pipe read on a thread of its own into a buffer that can be taken
/// before the pipe closes.
struct Drain {
    buffer: Arc<Mutex<Vec<u8>>>,
    thread: JoinHandle<()>,
}

impl Drain {
    /// What was read, once the pipe closes or `by` passes.
    fn take(self, by: Instant) -> Vec<u8> {
        while !self.thread.is_finished() && Instant::now() < by {
            thread::sleep(POLL);
        }
        std::mem::take(&mut *self.buffer.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

fn drain(mut pipe: impl Read + Send + 'static) -> Drain {
    let buffer = Arc::new(Mutex::new(Vec::new()));
    let into = Arc::clone(&buffer);
    let thread = thread::spawn(move || {
        let mut chunk = [0u8; 4096];
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) | Err(_) => return,
                Ok(read) => into
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .extend_from_slice(&chunk[..read]),
            }
        }
    });
    Drain { buffer, thread }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_run_to_its_end_and_its_output_kept() {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "echo out; echo err >&2; exit 3"]);
        let output = output_within(command, Duration::from_secs(10), "sh").unwrap();
        assert_eq!(output.status.code(), Some(3));
        assert_eq!(output.stdout, b"out\n");
        assert_eq!(output.stderr, b"err\n");
    }

    #[test]
    fn a_command_past_its_deadline_is_killed() {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "sleep 30"]);
        let started = Instant::now();
        match output_within(command, Duration::from_millis(200), "sleep") {
            Err(Error::TimedOut { what: "sleep", .. }) => {}
            Err(other) => panic!("expected a timeout, got {other:?}"),
            Ok(_) => panic!("expected a timeout"),
        }
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_pipe_left_open_behind_the_command_does_not_hold_it() {
        // The shell exits at once; the sleep it leaves behind keeps
        // standard output open.
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "echo /found/claude; sleep 30 &"]);
        let started = Instant::now();
        let output = output_within(command, Duration::from_secs(10), "sh").unwrap();
        assert_eq!(output.stdout, b"/found/claude\n");
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
