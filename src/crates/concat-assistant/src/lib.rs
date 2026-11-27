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
//!   install locations, the newest copy inside the VS Code extension, then
//!   the login shell's `PATH`.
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
//! Everything blocking runs on threads of its own; events reach the
//! caller through a callback or a channel, from the thread that read them.

pub mod events;
pub mod locate;
pub mod session;

mod run;

use std::fmt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

pub use events::{Event, ParseError, interrupt_request, parse_line, user_message};
pub use session::{Config, GRACE, McpServer, Session, args};

/// The name Concat's MCP server goes by in the CLI's config, so its tools
/// are `mcp__concat__<tool>`.
pub const MCP_SERVER: &str = "concat";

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
    let mut command = Command::new(claude);
    command.args(["auth", "status"]).stdin(Stdio::null());
    let output = run::output_within(command, AUTH_TIMEOUT, "claude auth status")?;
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
}
