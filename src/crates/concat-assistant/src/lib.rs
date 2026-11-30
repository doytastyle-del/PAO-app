// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! The editing assistant's process: the Claude Code CLI installed on the
//! machine, driven as a child process for the window's "Claude assistant"
//! pane.
//!
//! The assistant's brain is the user's own `claude`, signed in with their
//! own Claude plan. Concat runs the CLI exactly as installed and never
//! reads, copies or stores its sign-in: [`auth_status`] asks the CLI
//! whether it is signed in and keeps only the yes or no. What this crate
//! owns, with no UI in it:
//!
//! - **Finding the CLI** ([`locate`]): the path the user set, the usual
//!   install locations, the newest copy for this platform inside the
//!   Claude Code extension of VS Code or an editor like it, then the
//!   user's shell, where an npm or nvm install is; and the `PATH` it runs
//!   with, so an npm install finds `node` when the app was started from
//!   the Dock.
//! - **The conversation** ([`Session`]): one process for the whole
//!   conversation, started with stream-json in and out, Concat's MCP
//!   server as its only tools (their config, with the window's API token,
//!   in a file only the user can read rather than on the command line),
//!   its permissions closed to everything else, none of the user's own
//!   Claude Code settings, hooks or plugins, none of the environment of a
//!   Claude Code session Concat was started from, and nothing written to
//!   their transcripts. A message goes in with
//!   [`Session::send`]; [`Session::interrupt`] ends a turn with a control
//!   request on the same input and leaves the conversation open (a signal
//!   would end the process, and the conversation with it).
//! - **What it says** ([`events`]): each line of its standard output as a
//!   typed [`Event`] - text as it streams, a tool used and its result, a
//!   tool refused, the end of a turn, a rate-limit warning - and a line it
//!   cannot read as a typed error rather than a panic.
//!
//! Reading the process runs on threads of its own; events reach the caller
//! through a callback or a channel, from the thread that read them. Three
//! calls block the thread that makes them, and belong off the UI thread:
//! [`locate::find`] (the shell, up to ten seconds), [`auth_status`] (up to
//! twenty) and [`Session::shutdown`] (its grace, then up to two seconds
//! more for the reading threads).

pub mod account;
pub mod events;
pub mod locate;
pub mod session;

mod run;

use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

pub use events::{Event, ParseError, interrupt_request, parse_line, user_message};
pub use session::{Config, GRACE, McpServer, Session, args};

/// [`MCP_SERVER`] as a literal, which [`TOOL_PREFIX`] is put together
/// from, so the two cannot disagree.
macro_rules! mcp_server {
    () => {
        "pao"
    };
}

/// The name PAO's MCP server goes by in the CLI's config, so its tools
/// are `mcp__pao__<tool>`.
pub const MCP_SERVER: &str = mcp_server!();

/// What the CLI puts ahead of a tool's own name for each of
/// [`MCP_SERVER`]'s tools: `mcp__pao__`, as in `mcp__pao__clips_split`.
pub const TOOL_PREFIX: &str = concat!("mcp__", mcp_server!(), "__");

/// How long `claude auth status` may take. It reads a file and may refresh
/// a sign-in over the network; past this it is taken for hung.
const AUTH_TIMEOUT: Duration = Duration::from_secs(20);

/// What went wrong starting, talking to or questioning the CLI.
#[derive(Debug)]
pub enum Error {
    /// The program could not be started.
    Spawn {
        /// What was started.
        program: PathBuf,
        /// Why it would not start.
        source: std::io::Error,
    },
    /// Reading from or writing to the process failed.
    Io(std::io::Error),
    /// The process ran past the time it was given and was killed.
    TimedOut {
        /// What it was doing.
        what: &'static str,
        /// How long it was given.
        after: Duration,
    },
    /// `claude auth status` answered with something other than its JSON.
    Auth(String),
    /// The session's process has ended, or its input is already closed.
    Closed,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Spawn { program, source } => {
                write!(f, "could not start {}: {source}", program.display())
            }
            Error::Io(error) => write!(f, "talking to the Claude Code process: {error}"),
            Error::TimedOut { what, after } => {
                write!(f, "{what} took longer than {}s", after.as_secs())
            }
            Error::Auth(why) => write!(f, "claude auth status: {why}"),
            Error::Closed => write!(f, "the Claude Code process has ended"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Spawn { source, .. } => Some(source),
            Error::Io(error) => Some(error),
            _ => None,
        }
    }
}

/// Whether the CLI at `claude` is signed in, by `claude auth status`.
///
/// Only `loggedIn` is read from its answer; the rest (the account's email,
/// its organisation) is neither kept nor logged. Not signed in is
/// `Ok(false)`, whatever the exit code; an answer that is not the JSON
/// expected is [`Error::Auth`]. Blocks for as long as the CLI takes, up to
/// twenty seconds, so call it off the UI thread.
pub fn auth_status(claude: &Path) -> Result<bool, Error> {
    auth_status_within(claude, AUTH_TIMEOUT)
}

fn auth_status_within(claude: &Path, timeout: Duration) -> Result<bool, Error> {
    let mut command = session::command(claude);
    command.args(["auth", "status"]).stdin(Stdio::null());
    let output = run::output_within(command, timeout, "claude auth status")?;
    logged_in(&output.stdout).ok_or_else(|| {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stderr: String = stderr.trim().chars().take(200).collect();
        Error::Auth(format!(
            "no loggedIn in its answer ({}){}",
            output.status,
            if stderr.is_empty() {
                String::new()
            } else {
                format!(": {stderr}")
            }
        ))
    })
}

/// `loggedIn` out of `claude auth status`'s standard output.
fn logged_in(stdout: &[u8]) -> Option<bool> {
    let value: serde_json::Value = serde_json::from_slice(stdout).ok()?;
    value.get("loggedIn")?.as_bool()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_in_is_read_from_the_answer_and_nothing_else() {
        let answer = br#"{"loggedIn":true,"authMethod":"claude.ai","email":"someone@example.com","subscriptionType":"max"}"#;
        assert_eq!(logged_in(answer), Some(true));
        assert_eq!(logged_in(br#"{"loggedIn":false}"#), Some(false));
        assert_eq!(logged_in(b"{\n  \"loggedIn\": true\n}\n"), Some(true));
    }

    #[test]
    fn an_answer_without_logged_in_is_not_a_yes_or_a_no() {
        assert_eq!(logged_in(b"Not logged in"), None);
        assert_eq!(logged_in(b""), None);
        assert_eq!(logged_in(br#"{"authMethod":"none"}"#), None);
        assert_eq!(logged_in(br#"{"loggedIn":"yes"}"#), None);
    }

    #[test]
    fn a_missing_program_is_a_spawn_error() {
        let missing = Path::new("/nonexistent/concat-assistant-test/claude");
        match auth_status(missing) {
            Err(Error::Spawn { program, .. }) => assert_eq!(program, missing),
            other => panic!("expected a spawn error, got {other:?}"),
        }
    }

    /// A stand-in for `claude`, a shell script, in a folder of its own.
    #[cfg(unix)]
    fn fake(dir: &Path, name: &str, script: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(name);
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// `auth_status`, past the "text file busy" a script just written can
    /// be for a moment while another test forks.
    #[cfg(unix)]
    fn ask(claude: &Path, timeout: Duration) -> Result<bool, Error> {
        for _ in 0..20 {
            match auth_status_within(claude, timeout) {
                Err(Error::Spawn { source, .. }) if source.raw_os_error() == Some(26) => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                answer => return answer,
            }
        }
        panic!("the fake CLI would not start");
    }

    #[cfg(unix)]
    #[test]
    fn signed_out_is_a_no_whatever_the_exit_code() {
        let dir = tempfile::tempdir().unwrap();
        let claude = fake(
            dir.path(),
            "claude",
            "#!/bin/sh\n[ \"$1 $2\" = 'auth status' ] || exit 9\n\
             echo '{\"loggedIn\": false, \"authMethod\": \"none\"}'\nexit 1\n",
        );
        assert!(!ask(&claude, AUTH_TIMEOUT).unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn an_answer_that_is_not_json_is_an_auth_error_with_what_it_said() {
        let dir = tempfile::tempdir().unwrap();
        let claude = fake(
            dir.path(),
            "claude",
            "#!/bin/sh\necho 'Not logged in'\necho 'run claude to sign in' >&2\nexit 1\n",
        );
        match ask(&claude, AUTH_TIMEOUT) {
            Err(Error::Auth(why)) => {
                assert!(why.contains("run claude to sign in"), "{why}");
                assert!(
                    !why.contains("Not logged in"),
                    "standard output stays out: {why}"
                );
            }
            other => panic!("expected an auth error, got {other:?}"),
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_cli_that_does_not_answer_in_time_is_killed() {
        let dir = tempfile::tempdir().unwrap();
        let claude = fake(dir.path(), "claude", "#!/bin/sh\nexec sleep 30\n");
        let started = std::time::Instant::now();
        match ask(&claude, Duration::from_millis(300)) {
            Err(Error::TimedOut { .. }) => {}
            other => panic!("expected a timeout, got {other:?}"),
        }
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    /// An npm install: `claude` is a `#!/usr/bin/env node` script, and its
    /// interpreter sits beside it, on no `PATH` this test runs with.
    #[cfg(unix)]
    #[test]
    fn an_npm_style_script_finds_the_interpreter_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        fake(
            dir.path(),
            "concat-test-node",
            "#!/bin/sh\necho '{\"loggedIn\": true}'\n",
        );
        let claude = fake(dir.path(), "claude", "#!/usr/bin/env concat-test-node\n");
        assert!(ask(&claude, AUTH_TIMEOUT).unwrap());
    }
}
