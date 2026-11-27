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

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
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
    /// MCP config and never logged: the window's API token is here.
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

    /// The CLI's `--mcp-config`, with this as its only server.
    fn config(&self) -> String {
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

/// The CLI's arguments for `config`, after the program.
pub fn args(config: &Config) -> Vec<String> {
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
    if let Some(mcp) = &config.mcp {
        args.extend(["--mcp-config".to_owned(), mcp.config()]);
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
/// with [`Session::shutdown`] to let it exit by itself.
pub struct Session {
    child: Arc<Mutex<Child>>,
    stdin: Mutex<Option<ChildStdin>>,
    threads: Vec<JoinHandle<()>>,
    requests: AtomicU64,
    pid: u32,
}

impl Session {
    /// Starts the CLI as `config` says, and hands each [`Event`] it writes
    /// to `on_event`, on a thread of its own, in order, ending with
    /// [`Event::Exited`]. [`Event::Other`] is not handed on; a line that
    /// is not an event goes to the log.
    pub fn spawn<F>(config: &Config, on_event: F) -> Result<Session, Error>
    where
        F: FnMut(Event) + Send + 'static,
    {
        std::fs::create_dir_all(&config.cwd).map_err(Error::Io)?;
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
        let mut child = Command::new(&config.claude)
            .args(args(config))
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
    /// that. Returns its exit code, `None` when it was killed. Its
    /// [`Event::Exited`] has been handed on by the time this returns,
    /// unless something the CLI started still holds its output open.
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
        let mut child = lock(&self.child);
        if let Ok(None) = child.try_wait() {
            log::info!(
                "assistant: ending claude (pid {}) with its session",
                self.pid
            );
            let _ = child.kill();
        }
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
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) => break,
            Ok(_) => {}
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

/// The error thread: standard error, a line at a time, into the log.
fn log_stderr(stderr: impl io::Read) {
    let mut reader = BufReader::new(stderr);
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {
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

    #[test]
    fn a_session_without_tools_is_started_with_the_flags_it_needs() {
        let args = args(&config());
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
    fn the_window_server_is_the_only_mcp_server_and_its_token_is_in_its_env() {
        let mut config = config();
        config.mcp = Some(McpServer::window(
            "/Applications/Concat.app/Contents/MacOS/concat",
            "127.0.0.1:7420",
            "s3cret \"token\"",
        ));
        let args = args(&config);
        let mcp: Value = serde_json::from_str(after(&args, "--mcp-config").unwrap()).unwrap();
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
        assert!(args.iter().any(|arg| arg == "--strict-mcp-config"));
        assert_eq!(after(&args, "--allowedTools"), Some("mcp__concat__*"));
        assert_eq!(after(&args, "--permission-mode"), Some("dontAsk"));
    }

    #[test]
    fn a_headless_server_has_no_env() {
        let mut config = config();
        config.mcp = Some(McpServer::headless("/opt/concat/concat"));
        let args = args(&config);
        let mcp: Value = serde_json::from_str(after(&args, "--mcp-config").unwrap()).unwrap();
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
        assert_eq!(after(&args(&config), "--append-system-prompt"), None);
        config.system_prompt = Some("You are the editing assistant inside Concat.".into());
        let args = args(&config);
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
    fn the_token_stays_out_of_debug_output() {
        let mut config = config();
        config.mcp = Some(McpServer::window("/c", "127.0.0.1:1", "s3cret"));
        let debug = format!("{config:?}");
        assert!(!debug.contains("s3cret"), "{debug}");
        assert!(debug.contains("CONCAT_API_TOKEN"), "{debug}");
    }

    #[test]
    fn a_missing_program_is_a_spawn_error() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::new(
            "/nonexistent/concat-assistant-test/claude",
            "haiku",
            dir.path().join("assistant"),
        );
        match Session::start(&config) {
            Err(Error::Spawn { program, .. }) => assert_eq!(program, config.claude),
            Err(other) => panic!("expected a spawn error, got {other}"),
            Ok(_) => panic!("expected a spawn error"),
        }
        // The folder is made before the program is tried.
        assert!(dir.path().join("assistant").is_dir());
    }

    /// A stand-in for the CLI, as a shell script: it says it is up, answers
    /// each message with "OK" and each interrupt with its control response
    /// and an interrupted turn, and exits when its input closes.
    #[cfg(unix)]
    mod fake {
        use super::*;
        use std::path::Path;
        use std::sync::mpsc::RecvTimeoutError;

        pub const CLI: &str = r#"#!/bin/sh
printf '%s\n' "$@" > args.txt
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
        let expected: String = args(&config).iter().map(|arg| format!("{arg}\n")).collect();
        assert_eq!(given, expected);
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
        let config = Config::new(fake::write(dir.path(), script), "haiku", dir.path());
        let (session, events) = fake::start(&config);
        let started = Instant::now();
        assert_eq!(session.shutdown(Duration::from_millis(300)).unwrap(), None);
        assert!(started.elapsed() < Duration::from_secs(10));
        assert_eq!(next(&events), Event::Exited { code: None });
    }

    #[cfg(unix)]
    #[test]
    fn dropping_a_session_ends_its_process() {
        use fake::next;
        let dir = tempfile::tempdir().unwrap();
        let script = "#!/bin/sh\nexec sleep 30\n";
        let config = Config::new(fake::write(dir.path(), script), "haiku", dir.path());
        let (session, events) = fake::start(&config);
        drop(session);
        assert_eq!(next(&events), Event::Exited { code: None });
    }
}
