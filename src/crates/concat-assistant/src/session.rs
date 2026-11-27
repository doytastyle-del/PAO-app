// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! The conversation: one `claude` process, alive for as long as the
//! conversation is, spoken to in stream-json over its standard input and
//! read from its standard output.
//!
//! It is started headless (`-p`) with its own tools turned off, Concat's
//! MCP server as the only tools it has, every one of them allowed and
//! everything else refused without asking, none of the user's own Claude
//! Code settings, hooks or plugins, and no transcript kept. A thread reads
//! its output and hands each [`Event`] to the caller; another copies its
//! standard error into the log. A new conversation is a new process: end
//! this one with [`Session::shutdown`] and start another.
//!
//! The MCP config carries the window's API token, so it never goes on the
//! command line, where any process on the machine can read it: it is
//! written to a file only the user can read, which lives as long as the
//! session. And the process does not inherit the variables a Claude Code
//! session sets for what it runs, so Concat started from inside one - a
//! developer's terminal - starts a session of its own, not a child of
//! that one.

use std::ffi::{OsStr, OsString};
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use std::{fmt, io};

use crate::events::{Event, interrupt_request, parse_line, user_message};
use crate::{Error, MCP_SERVER};

/// How long [`Session::shutdown`] gives the process to exit once its input
/// is closed. It takes under a second.
pub const GRACE: Duration = Duration::from_secs(5);

/// How often a process that should be ending is looked at.
const POLL: Duration = Duration::from_millis(20);

/// How long shutting down waits for the reading threads to finish once the
/// process is gone. A process the CLI left behind can hold a pipe open; the
/// threads then finish on their own when it closes.
const JOIN: Duration = Duration::from_secs(2);

/// The next MCP config file's number, so sessions in one process never
/// reach for the same name.
static NEXT_FILE: AtomicU64 = AtomicU64::new(1);

/// How a conversation's process is started.
#[derive(Debug, Clone)]
pub struct Config {
    /// The `claude` program, from [`locate::find`](crate::locate::find).
    pub claude: PathBuf,
    /// The model: `opus`, `sonnet` or `haiku`, or a full model name.
    pub model: String,
    /// Concat's MCP server, the session's only tools. Without one the
    /// model has no tools at all.
    pub mcp: Option<McpServer>,
    /// The folder the process runs in: an empty one of the assistant's
    /// own, so the CLI finds no project settings or files there. Made if
    /// it is not there.
    pub cwd: PathBuf,
    /// Where the MCP config file is written while the session runs: a
    /// folder of the assistant's own. `cwd` when `None`.
    pub mcp_config_dir: Option<PathBuf>,
    /// Added to the CLI's own system prompt: who the assistant is and
    /// which project it works on.
    pub system_prompt: Option<String>,
}

impl Config {
    /// A session of `model` from `claude`, in `cwd`, with no tools and no
    /// system prompt of its own yet.
    pub fn new(
        claude: impl Into<PathBuf>,
        model: impl Into<String>,
        cwd: impl Into<PathBuf>,
    ) -> Config {
        Config {
            claude: claude.into(),
            model: model.into(),
            mcp: None,
            cwd: cwd.into(),
            mcp_config_dir: None,
            system_prompt: None,
        }
    }
}

/// Concat's MCP server as the CLI starts it: a program, its arguments, and
/// what it is given in its environment.
#[derive(Clone, PartialEq, Eq)]
pub struct McpServer {
    /// The program: the running Concat's own executable.
    pub command: PathBuf,
    /// Its arguments, `--mcp window` or `--mcp headless`.
    pub args: Vec<String>,
    /// Its environment on top of what the CLI passes down. Written into the
    /// MCP config's private file, never onto a command line or into the
    /// log: the window's API token is here.
    pub env: Vec<(String, String)>,
}

impl McpServer {
    /// The MCP server working through the window's own API server at
    /// `address`, with its `token`.
    pub fn window(
        command: impl Into<PathBuf>,
        address: impl Into<String>,
        token: impl Into<String>,
    ) -> McpServer {
        McpServer {
            command: command.into(),
            args: vec!["--mcp".into(), "window".into()],
            env: vec![
                ("CONCAT_API_ADDRESS".into(), address.into()),
                ("CONCAT_API_TOKEN".into(), token.into()),
            ],
        }
    }

    /// The MCP server with an API of its own, no window involved.
    pub fn headless(command: impl Into<PathBuf>) -> McpServer {
        McpServer {
            command: command.into(),
            args: vec!["--mcp".into(), "headless".into()],
            env: Vec::new(),
        }
    }

    /// The MCP config the CLI reads, with this as its only server.
    fn config_json(&self) -> String {
        let env: serde_json::Map<String, serde_json::Value> = self
            .env
            .iter()
            .map(|(key, value)| (key.clone(), value.clone().into()))
            .collect();
        let mut server = serde_json::json!({
            "type": "stdio",
            "command": self.command.to_string_lossy(),
            "args": self.args,
        });
        if !env.is_empty() {
            server["env"] = env.into();
        }
        serde_json::json!({ "mcpServers": { MCP_SERVER: server } }).to_string()
    }
}

impl fmt::Debug for McpServer {
    /// The environment's names, not its values.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("McpServer")
            .field("command", &self.command)
            .field("args", &self.args)
            .field(
                "env",
                &self.env.iter().map(|(key, _)| key).collect::<Vec<_>>(),
            )
            .finish()
    }
}

/// The MCP config, in a file only this user can read and write, for as
/// long as the session it was written for. Removed when dropped.
struct PrivateFile(PathBuf);

impl PrivateFile {
    /// Writes `contents` to a new file in `dir`, `mcp-<pid>-<n>.json`.
    /// Never opens a file that is already there: a name that is taken is
    /// passed over.
    fn create(dir: &Path, contents: &str) -> io::Result<PrivateFile> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        for _ in 0..64 {
            let n = NEXT_FILE.fetch_add(1, Ordering::Relaxed);
            let path = dir.join(format!("mcp-{}-{n}.json", std::process::id()));
            match options.open(&path) {
                Ok(mut file) => {
                    // From here on a failure removes the file.
                    let written = PrivateFile(path);
                    file.write_all(contents.as_bytes())?;
                    file.flush()?;
                    return Ok(written);
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("no free name for the MCP config in {}", dir.display()),
        ))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for PrivateFile {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_file(&self.0)
            && error.kind() != io::ErrorKind::NotFound
        {
            log::warn!(
                "assistant: could not remove the MCP config {}: {error}",
                self.0.display()
            );
        }
    }
}

/// Whether the CLI's process keeps a variable of Concat's own environment.
/// Not `CLAUDECODE` nor any `CLAUDE_*` - what a Claude Code session or the
/// Agent SDK sets for what it runs (`CLAUDE_CODE_ENTRYPOINT`, `CLAUDE_PID`,
/// `CLAUDE_EFFORT`, ...), which would make the assistant's session take
/// itself for a child of the one Concat was started from, or run it as
/// that one was told to - and not any `ANTHROPIC_*`: an `ANTHROPIC_API_KEY`
/// or `ANTHROPIC_AUTH_TOKEN` would have the CLI bill an API account instead
/// of the person's plan, and `ANTHROPIC_BASE_URL` or `ANTHROPIC_MODEL`
/// would send it elsewhere or on another model than the one chosen.
/// `CLAUDE_CONFIG_DIR` stays: it is where the person's own sign-in is kept.
/// Everything else stays too: signing in with the plan needs `HOME` (the
/// keychain, `~/.claude`), and `PATH`, `USER`, `LANG` and `TMPDIR` are as
/// the CLI would have them anywhere.
pub fn inherits(name: &OsStr) -> bool {
    let Some(name) = name.to_str() else {
        return true;
    };
    // Windows' names are the same in any case.
    let upper = name.to_ascii_uppercase();
    let name = if cfg!(windows) { upper.as_str() } else { name };
    if name == "CLAUDE_CONFIG_DIR" {
        return true;
    }
    !(name == "CLAUDECODE" || name.starts_with("CLAUDE_") || name.starts_with("ANTHROPIC_"))
}

/// The CLI's environment, out of Concat's: what [`inherits`] keeps.
pub fn child_env(
    parent: impl IntoIterator<Item = (OsString, OsString)>,
) -> Vec<(OsString, OsString)> {
    parent
        .into_iter()
        .filter(|(name, _)| inherits(name))
        .collect()
}

/// `claude` as every command of this crate starts it: with the environment
/// [`child_env`] keeps, the `PATH` [`locate::child_path`](crate::locate::child_path)
/// makes for it, and no console window on Windows.
pub(crate) fn command(claude: &Path) -> Command {
    let mut command = Command::new(claude);
    command.env_clear().envs(child_env(std::env::vars_os()));
    if let Some(path) = crate::locate::path_for(claude) {
        command.env("PATH", path);
    }
    crate::run::no_window(&mut command);
    command
}

/// The CLI's arguments for `config`, after the program. `mcp_config` is the
/// file [`Session::spawn`] writes `config.mcp` to; only its path is on the
/// command line, so the arguments never carry the token.
pub fn args(config: &Config, mcp_config: Option<&Path>) -> Vec<String> {
    let mut args: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--model",
        config.model.as_str(),
        // None of the CLI's own tools: no shell, no files, no web.
        "--tools",
        "",
        // Not the user's settings, hooks or plugins; a project's only, and
        // the session's folder has none. Signing in with the plan still
        // works.
        "--setting-sources",
        "project",
        // No transcript under ~/.claude/projects, where the frames the
        // model looked at would be kept.
        "--no-session-persistence",
        // No MCP server but the one named here.
        "--strict-mcp-config",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    if let Some(path) = mcp_config {
        args.extend([
            "--mcp-config".to_owned(),
            path.to_string_lossy().into_owned(),
        ]);
    }
    args.extend([
        "--allowedTools".to_owned(),
        format!("mcp__{MCP_SERVER}__*"),
        // Anything not allowed above is refused, not asked about: there is
        // no one at a terminal to ask.
        "--permission-mode".to_owned(),
        "dontAsk".to_owned(),
    ]);
    if let Some(prompt) = config.system_prompt.as_deref().filter(|p| !p.is_empty()) {
        args.extend(["--append-system-prompt".to_owned(), prompt.to_owned()]);
    }
    args
}

/// A conversation with Claude Code: its process, and the threads reading it.
///
/// Dropping a session that is still running kills its process; end one
/// with [`Session::shutdown`] to let it exit by itself. Either way its MCP
/// config file goes with it.
pub struct Session {
    child: Arc<Mutex<Child>>,
    stdin: Mutex<Option<ChildStdin>>,
    threads: Vec<JoinHandle<()>>,
    requests: AtomicU64,
    pid: u32,
    /// Dropped after the process is ended, in `shutdown` or in `drop`.
    mcp_config: Option<PrivateFile>,
}

impl Session {
    /// Starts the CLI as `config` says, and hands each [`Event`] it writes
    /// to `on_event`, on a thread of its own, in order, ending with
    /// [`Event::Exited`]. [`Event::Other`] is not handed on; a line that
    /// is not an event goes to the log. With an MCP server, its config is
    /// written to a private file first, and removed again if the process
    /// does not start.
    pub fn spawn<F>(config: &Config, on_event: F) -> Result<Session, Error>
    where
        F: FnMut(Event) + Send + 'static,
    {
        std::fs::create_dir_all(&config.cwd).map_err(Error::Io)?;
        let mcp_config = match &config.mcp {
            Some(mcp) => {
                let dir = config.mcp_config_dir.as_deref().unwrap_or(&config.cwd);
                std::fs::create_dir_all(dir).map_err(Error::Io)?;
                Some(PrivateFile::create(dir, &mcp.config_json()).map_err(Error::Io)?)
            }
            None => None,
        };
        log::info!(
            "assistant: starting {} with {} in {}, {}",
            config.claude.display(),
            config.model,
            config.cwd.display(),
            match &config.mcp {
                Some(mcp) => format!(
                    "tools from {} {}",
                    mcp.command.display(),
                    mcp.args.join(" ")
                ),
                None => "no tools".to_owned(),
            }
        );
        let mut child = command(&config.claude)
            .args(args(config, mcp_config.as_ref().map(PrivateFile::path)))
            .current_dir(&config.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|source| Error::Spawn {
                program: config.claude.clone(),
                source,
            })?;
        let pid = child.id();
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Error::Closed);
        };
        let child = Arc::new(Mutex::new(child));
        let mut threads = Vec::new();
        let reading = Arc::clone(&child);
        let reader = thread::Builder::new()
            .name("assistant-stdout".into())
            .spawn(move || read_events(stdout, &reading, on_event));
        let logger = thread::Builder::new()
            .name("assistant-stderr".into())
            .spawn(move || log_stderr(stderr));
        for thread in [reader, logger] {
            match thread {
                Ok(thread) => threads.push(thread),
                Err(error) => {
                    let mut child = lock(&child);
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(Error::Io(error));
                }
            }
        }
        Ok(Session {
            child,
            stdin: Mutex::new(Some(stdin)),
            threads,
            requests: AtomicU64::new(0),
            pid,
            mcp_config,
        })
    }

    /// Starts the CLI as `config` says; its events come out of the
    /// receiver, ending with [`Event::Exited`].
    pub fn start(config: &Config) -> Result<(Session, Receiver<Event>), Error> {
        let (sender, events) = mpsc::channel();
        let session = Session::spawn(config, move |event| {
            let _ = sender.send(event);
        })?;
        Ok((session, events))
    }

    /// Sends `text` as the user's next message.
    pub fn send(&self, text: &str) -> Result<(), Error> {
        self.write_line(&user_message(text))?;
        log::debug!("assistant: sent a message of {} bytes", text.len());
        Ok(())
    }

    /// Stops the turn in progress, and returns the id of the request that
    /// asks it. The CLI answers with an [`Event::ControlResponse`] of that
    /// id, ends the turn with an [`Event::TurnFinished`] that is an error
    /// (`terminal_reason` `aborted_streaming`), and waits for the next
    /// message: the conversation goes on.
    pub fn interrupt(&self) -> Result<String, Error> {
        let n = self.requests.fetch_add(1, Ordering::Relaxed) + 1;
        let id = format!("concat-interrupt-{n}");
        self.write_line(&interrupt_request(&id))?;
        log::info!("assistant: asked claude to stop the turn ({id})");
        Ok(id)
    }

    /// Ends the conversation: closes the process's input, which it takes
    /// for the end, waits up to `grace` for it to exit, and kills it past
    /// that, then removes its MCP config file. Returns its exit code,
    /// `None` when it was killed; 1 after a last turn that ended in an
    /// error is the CLI's way, not a crash. Its [`Event::Exited`] has been
    /// handed on by the time this returns, unless something the CLI
    /// started still holds its output open.
    ///
    /// Blocks the calling thread for up to `grace` and then up to two
    /// seconds more while the reading threads finish: call it off the UI
    /// thread.
    pub fn shutdown(mut self, grace: Duration) -> Result<Option<i32>, Error> {
        drop(lock(&self.stdin).take());
        let deadline = Instant::now() + grace;
        let status = loop {
            {
                let mut child = lock(&self.child);
                if let Some(status) = child.try_wait().map_err(Error::Io)? {
                    break status;
                }
                if Instant::now() >= deadline {
                    log::warn!(
                        "assistant: claude (pid {}) was still running {}s after its input closed; killing it",
                        self.pid,
                        grace.as_secs_f32()
                    );
                    let _ = child.kill();
                    break child.wait().map_err(Error::Io)?;
                }
            }
            thread::sleep(POLL);
        };
        drop(self.mcp_config.take());
        let deadline = Instant::now() + JOIN;
        for thread in std::mem::take(&mut self.threads) {
            while !thread.is_finished() && Instant::now() < deadline {
                thread::sleep(POLL);
            }
            if thread.is_finished() {
                let _ = thread.join();
            }
        }
        Ok(status.code())
    }

    /// Whether the process is still running.
    pub fn is_running(&self) -> bool {
        matches!(lock(&self.child).try_wait(), Ok(None))
    }

    /// The process's id, for the log.
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Writes `line` and its newline to the process's input.
    fn write_line(&self, line: &str) -> Result<(), Error> {
        let mut stdin = lock(&self.stdin);
        let Some(pipe) = stdin.as_mut() else {
            return Err(Error::Closed);
        };
        let written = pipe
            .write_all(format!("{line}\n").as_bytes())
            .and_then(|()| pipe.flush());
        match written {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => {
                *stdin = None;
                Err(Error::Closed)
            }
            Err(error) => Err(Error::Io(error)),
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        drop(lock(&self.stdin).take());
        {
            let mut child = lock(&self.child);
            if let Ok(None) = child.try_wait() {
                log::info!(
                    "assistant: ending claude (pid {}) with its session",
                    self.pid
                );
                let _ = child.kill();
                // Reaped here, not left to the output thread: that thread
                // is gone if the caller's callback panicked, and the process
                // would stay a zombie. A killed process is quick to reap.
                let _ = child.wait();
            }
        }
        drop(self.mcp_config.take());
    }
}

/// A lock held by a thread that panicked is still the lock: the child and
/// its pipe are as good as before.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The output thread: every event on standard output to `on_event`, then
/// the process's end.
fn read_events(stdout: impl io::Read, child: &Mutex<Child>, mut on_event: impl FnMut(Event)) {
    let mut reader = BufReader::new(stdout);
    let mut line = Vec::new();
    loop {
        match read_line(&mut reader, &mut line, MAX_LINE) {
            Ok(Line::End) => break,
            Ok(Line::Read) => {}
            Ok(Line::TooLong) => {
                log::warn!(
                    "assistant: a line from claude longer than {} MiB was passed over",
                    MAX_LINE >> 20
                );
                continue;
            }
            Err(error) => {
                log::warn!("assistant: reading claude's output: {error}");
                break;
            }
        }
        let text = String::from_utf8_lossy(&line);
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        match parse_line(text) {
            Ok(events) => {
                for event in events {
                    if !matches!(event, Event::Other) {
                        on_event(event);
                    }
                }
            }
            Err(error) => {
                let preview: String = text.chars().take(200).collect();
                log::warn!(
                    "assistant: a line from claude that is not an event ({error}): {preview}"
                );
            }
        }
    }
    let code = loop {
        match lock(child).try_wait() {
            Ok(Some(status)) => {
                log::info!("assistant: claude {status}");
                break status.code();
            }
            Ok(None) => {}
            Err(error) => {
                log::warn!("assistant: waiting for claude to exit: {error}");
                break None;
            }
        }
        thread::sleep(POLL);
    };
    on_event(Event::Exited { code });
}

/// The longest line of output read. A preview frame's PNG comes back in a
/// tool result's line as base64, and is a few megabytes at most.
const MAX_LINE: u64 = 64 * 1024 * 1024;

/// What [`read_line`] read.
#[derive(Debug, PartialEq)]
enum Line {
    /// A line, in the buffer.
    Read,
    /// A line longer than the limit, read past and dropped.
    TooLong,
    /// The output is over.
    End,
}

/// The next line of `reader` into `line`, up to `max` bytes. A longer line
/// is read through to its end without being kept, so the next line starts
/// where it should.
fn read_line(reader: &mut impl BufRead, line: &mut Vec<u8>, max: u64) -> io::Result<Line> {
    line.clear();
    let read = io::Read::take(&mut *reader, max).read_until(b'\n', line)?;
    if read == 0 {
        return Ok(Line::End);
    }
    if line.ends_with(b"\n") || (read as u64) < max {
        return Ok(Line::Read);
    }
    line.clear();
    loop {
        let buffer = reader.fill_buf()?;
        if buffer.is_empty() {
            return Ok(Line::TooLong);
        }
        match buffer.iter().position(|&byte| byte == b'\n') {
            Some(at) => {
                reader.consume(at + 1);
                return Ok(Line::TooLong);
            }
            None => {
                let len = buffer.len();
                reader.consume(len);
            }
        }
    }
}

/// The error thread: standard error, a line at a time, into the log.
fn log_stderr(stderr: impl io::Read) {
    let mut reader = BufReader::new(stderr);
    let mut line = Vec::new();
    loop {
        match read_line(&mut reader, &mut line, MAX_LINE) {
            Ok(Line::End) | Err(_) => return,
            Ok(Line::TooLong) => {}
            Ok(Line::Read) => {
                let text = String::from_utf8_lossy(&line);
                let text = text.trim_end();
                if !text.is_empty() {
                    log::warn!("assistant: claude: {text}");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn config() -> Config {
        Config::new("/usr/local/bin/claude", "sonnet", "/data/assistant")
    }

    /// The value after `flag`.
    fn after<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
        let at = args.iter().position(|arg| arg == flag)?;
        args.get(at + 1).map(String::as_str)
    }

    /// The MCP config files in `dir`.
    fn mcp_files(dir: &Path) -> Vec<PathBuf> {
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|entry| entry.path())
                    .filter(|path| {
                        let name = path.file_name().unwrap().to_string_lossy();
                        name.starts_with("mcp-") && name.ends_with(".json")
                    })
                    .collect()
            })
            .unwrap_or_default();
        files.sort();
        files
    }

    #[test]
    fn a_session_without_tools_is_started_with_the_flags_it_needs() {
        let args = args(&config(), None);
        assert_eq!(
            args,
            [
                "-p",
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
                "--verbose",
                "--include-partial-messages",
                "--model",
                "sonnet",
                "--tools",
                "",
                "--setting-sources",
                "project",
                "--no-session-persistence",
                "--strict-mcp-config",
                "--allowedTools",
                "mcp__concat__*",
                "--permission-mode",
                "dontAsk",
            ]
        );
        assert!(!args.iter().any(|arg| arg == "--bare"));
    }

    #[test]
    fn the_mcp_config_is_a_file_on_the_command_line_and_the_token_is_not() {
        let mut config = config();
        config.mcp = Some(McpServer::window(
            "/Applications/Concat.app/Contents/MacOS/concat",
            "127.0.0.1:7420",
            "s3cret-token",
        ));
        config.system_prompt = Some("Be brief.".into());
        let file = Path::new("/data/assistant/mcp-41-1.json");
        let args = args(&config, Some(file));
        assert_eq!(
            after(&args, "--mcp-config"),
            Some("/data/assistant/mcp-41-1.json")
        );
        assert!(
            args.iter()
                .all(|arg| !arg.contains("s3cret") && !arg.contains("CONCAT_API")),
            "{args:?}"
        );
        assert!(args.iter().any(|arg| arg == "--strict-mcp-config"));
        assert_eq!(after(&args, "--allowedTools"), Some("mcp__concat__*"));
        assert_eq!(after(&args, "--permission-mode"), Some("dontAsk"));
    }

    #[test]
    fn the_window_servers_config_names_it_alone_with_its_env() {
        let server = McpServer::window(
            "/Applications/Concat.app/Contents/MacOS/concat",
            "127.0.0.1:7420",
            "s3cret \"token\"",
        );
        let mcp: Value = serde_json::from_str(&server.config_json()).unwrap();
        assert_eq!(
            mcp,
            json!({"mcpServers": {"concat": {
                "type": "stdio",
                "command": "/Applications/Concat.app/Contents/MacOS/concat",
                "args": ["--mcp", "window"],
                "env": {
                    "CONCAT_API_ADDRESS": "127.0.0.1:7420",
                    "CONCAT_API_TOKEN": "s3cret \"token\"",
                },
            }}})
        );
    }

    #[test]
    fn a_headless_server_has_no_env() {
        let server = McpServer::headless("/opt/concat/concat");
        let mcp: Value = serde_json::from_str(&server.config_json()).unwrap();
        assert_eq!(
            mcp,
            json!({"mcpServers": {"concat": {
                "type": "stdio",
                "command": "/opt/concat/concat",
                "args": ["--mcp", "headless"],
            }}})
        );
    }

    #[test]
    fn the_system_prompt_is_appended_when_there_is_one() {
        let mut config = config();
        config.system_prompt = Some(String::new());
        assert_eq!(after(&args(&config, None), "--append-system-prompt"), None);
        config.system_prompt = Some("You are the editing assistant inside Concat.".into());
        let args = args(&config, None);
        assert_eq!(
            after(&args, "--append-system-prompt"),
            Some("You are the editing assistant inside Concat.")
        );
        assert_eq!(
            args.last().unwrap(),
            "You are the editing assistant inside Concat."
        );
    }

    #[test]
    fn a_line_past_the_limit_is_dropped_and_the_next_one_read() {
        let input = format!(
            "{{\"a\":1}}\n{}\n{{\"b\":2}}\nlast without newline",
            "x".repeat(100)
        );
        let mut reader = BufReader::with_capacity(8, input.as_bytes());
        let mut line = Vec::new();
        let mut read = Vec::new();
        loop {
            match read_line(&mut reader, &mut line, 16).unwrap() {
                Line::End => break,
                Line::TooLong => read.push("(too long)".to_owned()),
                Line::Read => read.push(String::from_utf8(line.clone()).unwrap()),
            }
        }
        assert_eq!(
            read,
            [
                "{\"a\":1}\n",
                "(too long)",
                "{\"b\":2}\n",
                // Twenty bytes with no newline before the end: too long too.
                "(too long)",
            ]
        );
        // Under the limit, a last line without its newline is a line.
        let mut reader = BufReader::new("short".as_bytes());
        assert_eq!(read_line(&mut reader, &mut line, 16).unwrap(), Line::Read);
        assert_eq!(line, b"short");
        assert_eq!(read_line(&mut reader, &mut line, 16).unwrap(), Line::End);
    }

    #[test]
    fn the_token_stays_out_of_debug_output() {
        let mut config = config();
        config.mcp = Some(McpServer::window("/c", "127.0.0.1:1", "s3cret"));
        let debug = format!("{config:?}");
        assert!(!debug.contains("s3cret"), "{debug}");
        assert!(debug.contains("CONCAT_API_TOKEN"), "{debug}");
    }

    #[test]
    fn the_parent_claude_sessions_variables_are_left_behind() {
        let parent: Vec<(OsString, OsString)> = [
            ("HOME", "/Users/someone"),
            ("PATH", "/usr/bin:/bin"),
            ("USER", "someone"),
            ("LANG", "vi_VN.UTF-8"),
            ("TMPDIR", "/var/folders/xy/T/"),
            ("CLAUDE_CONFIG_DIR", "/Users/someone/.claude-work"),
            ("ANTHROPIC_MODEL", "claude-sonnet"),
            ("ANTHROPIC_API_KEY", "sk-ant-api"),
            ("ANTHROPIC_AUTH_TOKEN", "t"),
            ("ANTHROPIC_BASE_URL", "https://proxy.example"),
            ("CLAUDECODE", "1"),
            ("CLAUDE_CODE_ENTRYPOINT", "claude-vscode"),
            ("CLAUDE_CODE_SESSION_ID", "abc"),
            ("CLAUDE_CODE_MESSAGING_TOKEN", "t"),
            ("CLAUDE_CODE_SSE_PORT", "12345"),
            ("CLAUDE_EFFORT", "xhigh"),
            ("CLAUDE_PID", "4242"),
            ("CLAUDE_AGENT_SDK_VERSION", "0.1.0"),
            ("CLAUDECODE_NOT_QUITE", "kept"),
            ("MY_CLAUDE_CODE_THING", "kept"),
            ("MY_ANTHROPIC_THING", "kept"),
        ]
        .into_iter()
        .map(|(name, value)| (name.into(), value.into()))
        .collect();
        let kept: Vec<String> = child_env(parent.clone())
            .into_iter()
            .map(|(name, _)| name.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            kept,
            [
                "HOME",
                "PATH",
                "USER",
                "LANG",
                "TMPDIR",
                "CLAUDE_CONFIG_DIR",
                "CLAUDECODE_NOT_QUITE",
                "MY_CLAUDE_CODE_THING",
                "MY_ANTHROPIC_THING",
            ]
        );
        // Values go through as they are.
        let child = child_env(parent);
        assert_eq!(child[0], ("HOME".into(), "/Users/someone".into()));
    }

    #[cfg(unix)]
    #[test]
    fn a_name_that_is_not_text_is_kept() {
        use std::os::unix::ffi::OsStrExt;
        assert!(inherits(OsStr::from_bytes(b"CLAUDE_CODE_\xff")));
    }

    #[test]
    fn the_private_file_is_new_its_users_alone_and_gone_when_dropped() {
        let dir = tempfile::tempdir().unwrap();
        // Names it might reach for, already taken: passed over, not opened.
        let next = NEXT_FILE.load(Ordering::Relaxed);
        let taken: Vec<PathBuf> = (next..next + 3)
            .map(|n| {
                let path = dir
                    .path()
                    .join(format!("mcp-{}-{n}.json", std::process::id()));
                std::fs::write(&path, "taken").unwrap();
                path
            })
            .collect();
        let file = PrivateFile::create(dir.path(), r#"{"mcpServers":{}}"#).unwrap();
        let path = file.path().to_path_buf();
        assert!(!taken.contains(&path));
        assert_eq!(path.parent(), Some(dir.path()));
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            r#"{"mcpServers":{}}"#
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "{mode:o}");
        }
        for taken in &taken {
            assert_eq!(std::fs::read_to_string(taken).unwrap(), "taken");
        }
        let other = PrivateFile::create(dir.path(), "{}").unwrap();
        assert_ne!(other.path(), path);
        drop(file);
        assert!(!path.exists());
        assert!(other.path().exists());
    }

    #[test]
    fn a_missing_program_is_a_spawn_error_and_leaves_no_config_behind() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::new(
            "/nonexistent/concat-assistant-test/claude",
            "haiku",
            dir.path().join("assistant"),
        );
        config.mcp = Some(McpServer::window("/c", "127.0.0.1:1", "s3cret"));
        match Session::start(&config) {
            Err(Error::Spawn { program, .. }) => assert_eq!(program, config.claude),
            Err(other) => panic!("expected a spawn error, got {other}"),
            Ok(_) => panic!("expected a spawn error"),
        }
        // The folder is made before the program is tried, and the config
        // written for it is gone again.
        assert!(dir.path().join("assistant").is_dir());
        assert_eq!(
            mcp_files(&dir.path().join("assistant")),
            Vec::<PathBuf>::new()
        );
    }

    /// A stand-in for the CLI, as a shell script: it notes its arguments
    /// and environment, says it is up, answers each message with "OK" and
    /// each interrupt with its control response and an interrupted turn,
    /// and exits when its input closes.
    #[cfg(unix)]
    mod fake {
        use super::*;
        use std::sync::mpsc::RecvTimeoutError;

        pub const CLI: &str = r#"#!/bin/sh
printf '%s\n' "$@" > args.txt
env > env.txt
echo '{"type":"system","subtype":"init","session_id":"fake","tools":[],"mcp_servers":[],"model":"fake-model"}'
echo 'this line is not JSON'
while IFS= read -r line; do
  case "$line" in
    *control_request*)
      id=$(printf '%s' "$line" | sed 's/.*"request_id":"\([^"]*\)".*/\1/')
      echo "{\"type\":\"control_response\",\"response\":{\"subtype\":\"success\",\"request_id\":\"$id\"}}"
      echo '{"type":"result","subtype":"error_during_execution","is_error":true,"session_id":"fake","terminal_reason":"aborted_streaming","errors":[]}'
      ;;
    *)
      echo '{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"OK"}}}'
      echo '{"type":"result","subtype":"success","is_error":false,"num_turns":1,"session_id":"fake","terminal_reason":"completed"}'
      ;;
  esac
done
echo 'input closed, bye' >&2
exit 0
"#;

        /// Writes `script` as an executable in `dir`.
        pub fn write(dir: &Path, script: &str) -> PathBuf {
            use std::os::unix::fs::PermissionsExt;
            let path = dir.join("claude");
            std::fs::write(&path, script).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        }

        /// Starts a session, past the "text file busy" a script just
        /// written can be for a moment while another test forks.
        pub fn start(config: &Config) -> (Session, Receiver<Event>) {
            for _ in 0..20 {
                match Session::start(config) {
                    Ok(started) => return started,
                    Err(Error::Spawn { source, .. }) if source.raw_os_error() == Some(26) => {
                        thread::sleep(Duration::from_millis(50));
                    }
                    Err(error) => panic!("{error}"),
                }
            }
            panic!("the fake CLI would not start");
        }

        /// The next event, failing the test if none comes.
        pub fn next(events: &Receiver<Event>) -> Event {
            match events.recv_timeout(Duration::from_secs(10)) {
                Ok(event) => event,
                Err(RecvTimeoutError::Timeout) => panic!("no event within 10s"),
                Err(RecvTimeoutError::Disconnected) => panic!("the events ended"),
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_conversation_goes_through_turns_an_interrupt_and_its_end() {
        use fake::next;
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::new(fake::write(dir.path(), fake::CLI), "haiku", dir.path());
        config.system_prompt = Some("Be brief.".into());
        let (session, events) = fake::start(&config);
        assert!(session.is_running());

        match next(&events) {
            Event::Init {
                model,
                mcp_connected,
                ..
            } => {
                assert_eq!(model, "fake-model");
                assert!(!mcp_connected);
            }
            other => panic!("{other:?}"),
        }
        session.send("Reply with the word OK").unwrap();
        assert_eq!(next(&events), Event::TextDelta("OK".into()));
        assert!(matches!(
            next(&events),
            Event::TurnFinished { ref subtype, is_error: false, .. } if subtype == "success"
        ));

        let id = session.interrupt().unwrap();
        assert_eq!(
            next(&events),
            Event::ControlResponse {
                request_id: id.clone(),
                ok: true
            }
        );
        match next(&events) {
            Event::TurnFinished {
                is_error,
                terminal_reason,
                ..
            } => {
                assert!(is_error);
                assert_eq!(terminal_reason.as_deref(), Some("aborted_streaming"));
            }
            other => panic!("{other:?}"),
        }
        // Each interrupt is a request of its own.
        assert_ne!(session.interrupt().unwrap(), id);
        assert!(matches!(next(&events), Event::ControlResponse { .. }));
        assert!(matches!(next(&events), Event::TurnFinished { .. }));

        // The conversation goes on after an interrupt.
        session.send("Again").unwrap();
        assert_eq!(next(&events), Event::TextDelta("OK".into()));
        assert!(matches!(next(&events), Event::TurnFinished { .. }));

        assert_eq!(session.shutdown(GRACE).unwrap(), Some(0));
        assert_eq!(next(&events), Event::Exited { code: Some(0) });

        // It was started with exactly the arguments `args` gives, the
        // empty one for `--tools` among them.
        let given = std::fs::read_to_string(dir.path().join("args.txt")).unwrap();
        let expected: String = args(&config, None)
            .iter()
            .map(|arg| format!("{arg}\n"))
            .collect();
        assert_eq!(given, expected);

        // Without the variables of a Claude Code session Concat may have
        // been started from, and with what signing in needs.
        let env = std::fs::read_to_string(dir.path().join("env.txt")).unwrap();
        for line in env.lines() {
            assert!(
                !line.starts_with("CLAUDE_CODE_") && !line.starts_with("CLAUDECODE="),
                "{line}"
            );
        }
        assert!(env.lines().any(|line| line.starts_with("HOME=")), "{env}");
        assert!(env.lines().any(|line| line.starts_with("PATH=")), "{env}");
    }

    #[cfg(unix)]
    #[test]
    fn the_mcp_config_file_is_private_and_lives_as_long_as_the_session() {
        use fake::next;
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let private = dir.path().join("private");
        let mut config = Config::new(fake::write(dir.path(), fake::CLI), "haiku", dir.path());
        config.mcp = Some(McpServer::window(
            "/Applications/Concat.app/Contents/MacOS/concat",
            "127.0.0.1:7420",
            "s3cret-token",
        ));
        config.mcp_config_dir = Some(private.clone());
        let (session, events) = fake::start(&config);
        // The script wrote its arguments down before it said it was up.
        assert!(matches!(next(&events), Event::Init { .. }));

        let given = std::fs::read_to_string(dir.path().join("args.txt")).unwrap();
        assert!(!given.contains("s3cret"), "{given}");
        let given: Vec<String> = given.lines().map(str::to_owned).collect();
        let file = PathBuf::from(after(&given, "--mcp-config").expect("an MCP config"));
        assert_eq!(mcp_files(&private), std::slice::from_ref(&file));
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "{mode:o}");
        let mcp: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(
            mcp["mcpServers"]["concat"]["env"]["CONCAT_API_TOKEN"],
            "s3cret-token"
        );

        assert_eq!(session.shutdown(GRACE).unwrap(), Some(0));
        assert!(!file.exists());
        assert_eq!(mcp_files(&private), Vec::<PathBuf>::new());
    }

    #[cfg(unix)]
    #[test]
    fn a_process_that_ends_by_itself_says_so_and_takes_no_more_messages() {
        use fake::next;
        let dir = tempfile::tempdir().unwrap();
        let script = "#!/bin/sh\necho 'Error: not signed in' >&2\nexit 3\n";
        let config = Config::new(fake::write(dir.path(), script), "haiku", dir.path());
        let (session, events) = fake::start(&config);
        assert_eq!(next(&events), Event::Exited { code: Some(3) });
        assert!(!session.is_running());
        assert!(matches!(session.send("hello"), Err(Error::Closed)));
        assert!(matches!(session.interrupt(), Err(Error::Closed)));
        assert_eq!(session.shutdown(GRACE).unwrap(), Some(3));
    }

    #[cfg(unix)]
    #[test]
    fn a_process_that_will_not_exit_is_killed_after_its_grace() {
        use fake::next;
        let dir = tempfile::tempdir().unwrap();
        // Ignores its input closing; `exec` so the kill reaches the sleep.
        let script = "#!/bin/sh\nexec sleep 30\n";
        let mut config = Config::new(fake::write(dir.path(), script), "haiku", dir.path());
        config.mcp = Some(McpServer::headless("/c"));
        let (session, events) = fake::start(&config);
        assert_eq!(mcp_files(dir.path()).len(), 1);
        let started = Instant::now();
        assert_eq!(session.shutdown(Duration::from_millis(300)).unwrap(), None);
        assert!(started.elapsed() < Duration::from_secs(10));
        assert_eq!(next(&events), Event::Exited { code: None });
        assert_eq!(mcp_files(dir.path()), Vec::<PathBuf>::new());
    }

    #[cfg(unix)]
    #[test]
    fn a_callback_that_panics_leaves_no_zombie_behind() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::new(fake::write(dir.path(), fake::CLI), "haiku", dir.path());
        let (seen, saw) = mpsc::channel();
        let mut session = None;
        for _ in 0..20 {
            let seen = seen.clone();
            match Session::spawn(&config, move |event| {
                let _ = seen.send(());
                panic!("the caller's callback fails on {event:?}");
            }) {
                Ok(started) => {
                    session = Some(started);
                    break;
                }
                Err(Error::Spawn { source, .. }) if source.raw_os_error() == Some(26) => {
                    thread::sleep(Duration::from_millis(50));
                }
                Err(error) => panic!("{error}"),
            }
        }
        let session = session.expect("the fake CLI starts");
        let pid = session.pid();
        // The output thread is gone; the process waits on its input.
        saw.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(session.is_running());
        drop(session);
        let ps = Command::new("ps")
            .args(["-o", "stat=", "-p", &pid.to_string()])
            .output()
            .unwrap();
        let state = String::from_utf8_lossy(&ps.stdout);
        assert!(
            state.trim().is_empty(),
            "pid {pid} is still there: {state:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn dropping_a_session_ends_its_process_and_removes_its_config() {
        use fake::next;
        let dir = tempfile::tempdir().unwrap();
        let script = "#!/bin/sh\nexec sleep 30\n";
        let mut config = Config::new(fake::write(dir.path(), script), "haiku", dir.path());
        config.mcp = Some(McpServer::window("/c", "127.0.0.1:1", "s3cret"));
        let (session, events) = fake::start(&config);
        assert_eq!(mcp_files(dir.path()).len(), 1);
        drop(session);
        assert_eq!(mcp_files(dir.path()), Vec::<PathBuf>::new());
        assert_eq!(next(&events), Event::Exited { code: None });
    }
}
