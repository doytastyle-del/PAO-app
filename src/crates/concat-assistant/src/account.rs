// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! The Claude account Claude Code is signed in to, and signing in and out
//! of it from the app: `claude auth status`, `claude auth login --claudeai`
//! and `claude auth logout`.
//!
//! Signing in is always with the person's Claude plan (`--claudeai`),
//! never an API key. The CLI opens the browser on Anthropic's sign-in page
//! and waits for the account to come back to it; should the page show a
//! code instead, it is pasted into the CLI ([`SignIn::send_code`]). The
//! account's email is read only to be shown to the person who owns it: it
//! is neither kept on disk nor logged.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crate::{Error, run, session};

/// How long `claude auth status` and `claude auth logout` may take.
const AUTH_TIMEOUT: Duration = Duration::from_secs(20);

/// How often a sign-in whose output has ended is asked whether it exited.
const POLL: Duration = Duration::from_millis(50);

/// How much of what a failed sign-in said is kept to say why.
const TAIL: usize = 400;

/// The account `claude auth status` reports.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Account {
    /// Signed in at all.
    pub signed_in: bool,
    /// The account's email, when signed in and given.
    pub email: String,
    /// The plan, as the person knows it: "Max 20x", "Pro"; empty when not
    /// given, or signed in some other way than with a plan.
    pub plan: String,
}

/// Who the CLI at `claude` is signed in as. Blocks for as long as the CLI
/// takes, up to twenty seconds: off the UI thread.
pub fn account(claude: &Path) -> Result<Account, Error> {
    let mut command = session::command(claude);
    command.args(["auth", "status"]).stdin(Stdio::null());
    let output = run::output_within(command, AUTH_TIMEOUT, "claude auth status")?;
    parse_account(&output.stdout).ok_or_else(|| {
        Error::Auth(format!(
            "no loggedIn in its answer ({}){}",
            output.status,
            said(&output.stderr)
        ))
    })
}

/// [`Account`] out of `claude auth status`'s standard output.
fn parse_account(stdout: &[u8]) -> Option<Account> {
    let value: serde_json::Value = serde_json::from_slice(stdout).ok()?;
    let signed_in = value.get("loggedIn")?.as_bool()?;
    let text = |key: &str| {
        value
            .get(key)
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    if !signed_in {
        return Some(Account::default());
    }
    Some(Account {
        signed_in,
        email: text("email"),
        plan: plan_name(&text("subscriptionType"), &text("planTier")),
    })
}

/// A plan as the person knows it: `max` with the tier `max_20x` is
/// "Max 20x", `pro` is "Pro". Empty for none.
fn plan_name(subscription: &str, tier: &str) -> String {
    let mut letters = subscription.chars();
    let Some(first) = letters.next() else {
        return String::new();
    };
    let name: String = first.to_uppercase().chain(letters).collect();
    // The tier repeats the plan's name before its size: "max_20x".
    let size = tier
        .strip_prefix(subscription)
        .and_then(|rest| rest.strip_prefix('_'))
        .filter(|size| !size.is_empty());
    match size {
        Some(size) => format!("{name} {size}"),
        None => name,
    }
}

/// Signs the CLI at `claude` out of its account. Blocks for as long as the
/// CLI takes, up to twenty seconds: off the UI thread.
pub fn sign_out(claude: &Path) -> Result<(), Error> {
    let mut command = session::command(claude);
    command.args(["auth", "logout"]).stdin(Stdio::null());
    let output = run::output_within(command, AUTH_TIMEOUT, "claude auth logout")?;
    if output.status.success() {
        return Ok(());
    }
    let mut words = said(&output.stderr);
    if words.is_empty() {
        words = said(&output.stdout);
    }
    Err(Error::Auth(format!(
        "signing out did not finish ({}){words}",
        output.status
    )))
}

/// The tail of what a process wrote, as ": ..." after a reason; empty when
/// it wrote nothing.
fn said(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim();
    if text.is_empty() {
        return String::new();
    }
    let skip = text.chars().count().saturating_sub(200);
    format!(": {}", text.chars().skip(skip).collect::<String>())
}

/// What a sign-in says as it goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignInEvent {
    /// The sign-in page, for when the browser did not open on it.
    Page(String),
    /// The sign-in is over: signed in, or why not.
    Ended(Result<(), String>),
}

/// A sign-in under way: `claude auth login --claudeai`, waiting for the
/// person in the browser. Dropped, it is stopped.
pub struct SignIn {
    child: Arc<Mutex<Child>>,
    stdin: Arc<Mutex<Option<ChildStdin>>>,
}

/// Starts signing the CLI at `claude` in with the person's Claude plan: the
/// CLI opens the browser on the sign-in page and waits. `on_event` is told
/// the page's address once the CLI has said it, and then, once, how it
/// ended; it is called on a thread of the sign-in's own.
pub fn sign_in(
    claude: &Path,
    on_event: impl Fn(SignInEvent) + Send + 'static,
) -> Result<SignIn, Error> {
    let mut command = session::command(claude);
    command
        .args(["auth", "login", "--claudeai"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|source| Error::Spawn {
        program: claude.to_path_buf(),
        source,
    })?;
    let (Some(stdout), Some(mut stderr)) = (child.stdout.take(), child.stderr.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(Error::Closed);
    };
    let stdin = Arc::new(Mutex::new(child.stdin.take()));
    let child = Arc::new(Mutex::new(child));

    // The errors, read on a thread of their own so a CLI that writes many
    // never stops on a full pipe; their tail is why a sign-in failed.
    let errors = Arc::new(Mutex::new(String::new()));
    let tail = Arc::clone(&errors);
    std::thread::Builder::new()
        .name("claude sign-in errors".to_owned())
        .spawn(move || {
            let mut text = String::new();
            let _ = stderr.read_to_string(&mut text);
            *tail.lock().unwrap_or_else(PoisonError::into_inner) = text;
        })
        .map_err(Error::Io)?;

    let waiter = Arc::clone(&child);
    let spawned = std::thread::Builder::new()
        .name("claude sign-in".to_owned())
        .spawn(move || {
            let mut out = String::new();
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else {
                    break;
                };
                if let Some(page) = page_in(&line) {
                    on_event(SignInEvent::Page(page));
                }
                keep_tail(&mut out, &line);
            }
            // The output ends as the CLI does; it is waited for without
            // holding it, so a stop asked for meanwhile is not kept waiting.
            let status = loop {
                let polled = waiter
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .try_wait();
                match polled {
                    Ok(Some(status)) => break Ok(status),
                    Ok(None) => std::thread::sleep(POLL),
                    Err(error) => break Err(error),
                }
            };
            let ended = match status {
                Ok(status) if status.success() => Ok(()),
                Ok(status) => {
                    let errors = errors.lock().unwrap_or_else(PoisonError::into_inner);
                    let words = if errors.trim().is_empty() {
                        out.trim().to_owned()
                    } else {
                        errors.trim().to_owned()
                    };
                    Err(if words.is_empty() {
                        format!("claude auth login ended ({status})")
                    } else {
                        format!("claude auth login ended ({status}): {words}")
                    })
                }
                Err(error) => Err(format!("claude auth login: {error}")),
            };
            on_event(SignInEvent::Ended(ended));
        });
    if let Err(error) = spawned {
        let mut child = child.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = child.kill();
        let _ = child.wait();
        return Err(Error::Io(error));
    }
    Ok(SignIn { child, stdin })
}

impl SignIn {
    /// Hands the CLI the code the sign-in page showed, as if pasted at its
    /// prompt.
    pub fn send_code(&self, code: &str) -> Result<(), Error> {
        let code = code.trim();
        let mut stdin = self.stdin.lock().unwrap_or_else(PoisonError::into_inner);
        let input = stdin.as_mut().ok_or(Error::Closed)?;
        input
            .write_all(format!("{code}\n").as_bytes())
            .and_then(|()| input.flush())
            .map_err(Error::Io)
    }

    /// Stops the sign-in; it then ends as one that did not finish.
    pub fn cancel(&self) {
        self.stdin
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let _ = self
            .child
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .kill();
    }
}

impl std::fmt::Debug for SignIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SignIn")
    }
}

impl Drop for SignIn {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// The web address on a line of the CLI's output, if it has one.
fn page_in(line: &str) -> Option<String> {
    let start = line.find("https://")?;
    let page: String = line[start..]
        .chars()
        .take_while(|ch| !ch.is_whitespace())
        .collect();
    (page.len() > "https://".len()).then_some(page)
}

/// Adds `line` to `out`, keeping only its last [`TAIL`] characters.
fn keep_tail(out: &mut String, line: &str) {
    out.push_str(line);
    out.push('\n');
    let count = out.chars().count();
    if count > TAIL {
        *out = out.chars().skip(count - TAIL).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_account_is_read_from_the_status_answer() {
        let answer = br#"{"loggedIn":true,"authMethod":"claude.ai","email":"someone@example.com","subscriptionType":"max","planTier":"max_20x"}"#;
        assert_eq!(
            parse_account(answer),
            Some(Account {
                signed_in: true,
                email: "someone@example.com".to_owned(),
                plan: "Max 20x".to_owned(),
            })
        );
        let pro = br#"{"loggedIn":true,"email":"a@b.c","subscriptionType":"pro"}"#;
        assert_eq!(
            parse_account(pro).map(|account| account.plan),
            Some("Pro".to_owned())
        );
        // Signed out: nothing else is kept, whatever the answer carries.
        let out = br#"{"loggedIn":false,"email":"left@over.com","subscriptionType":"max"}"#;
        assert_eq!(parse_account(out), Some(Account::default()));
        assert_eq!(parse_account(b"not json"), None);
        assert_eq!(parse_account(br#"{"email":"x"}"#), None);
    }

    #[test]
    fn a_plan_is_named_as_the_person_knows_it() {
        assert_eq!(plan_name("max", "max_20x"), "Max 20x");
        assert_eq!(plan_name("max", "max_5x"), "Max 5x");
        assert_eq!(plan_name("pro", ""), "Pro");
        assert_eq!(plan_name("team", "enterprise_x"), "Team");
        assert_eq!(plan_name("", "max_20x"), "");
    }

    #[test]
    fn the_sign_in_page_is_found_on_its_line() {
        assert_eq!(
            page_in("https://claude.ai/oauth/authorize?code=true&client_id=abc"),
            Some("https://claude.ai/oauth/authorize?code=true&client_id=abc".to_owned())
        );
        assert_eq!(
            page_in("  visit: https://claude.ai/x then come back"),
            Some("https://claude.ai/x".to_owned())
        );
        assert_eq!(page_in("If the browser didn't open, visit:"), None);
        assert_eq!(page_in("https://"), None);
    }

    /// A stand-in for the CLI: says the page, waits for a code on its
    /// input, and signs in only with the right one.
    #[cfg(unix)]
    fn stand_in(dir: &Path, script: &str) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("claude");
        std::fs::write(&path, script).expect("the stand-in");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("runs");
        path
    }

    /// What a sign-in said, in order.
    #[cfg(unix)]
    type Seen = Arc<Mutex<Vec<SignInEvent>>>;

    /// What a sign-in says, kept; a channel told once it ends; and the
    /// callback that does both.
    #[cfg(unix)]
    fn events() -> (
        Seen,
        std::sync::mpsc::Receiver<()>,
        impl Fn(SignInEvent) + Send + 'static,
    ) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (ended, wait) = std::sync::mpsc::channel();
        let keep = Arc::clone(&seen);
        let on_event = move |event: SignInEvent| {
            let last = matches!(event, SignInEvent::Ended(_));
            keep.lock().expect("events").push(event);
            if last {
                let _ = ended.send(());
            }
        };
        (seen, wait, on_event)
    }

    #[cfg(unix)]
    #[test]
    fn a_code_pasted_signs_in_and_the_page_is_said_first() {
        let dir = tempfile::tempdir().expect("a folder");
        let claude = stand_in(
            dir.path(),
            "#!/bin/sh\n[ \"$1 $2 $3\" = \"auth login --claudeai\" ] || exit 9\necho 'Opening browser to sign in…'\necho \"If the browser didn't open, visit:\"\necho 'https://claude.ai/oauth/authorize?state=1'\nprintf 'Paste code here if prompted > '\nread code\n[ \"$code\" = \"right-code\" ] && echo 'Login successful.' && exit 0\necho 'Invalid code' >&2\nexit 1\n",
        );
        let (seen, wait, on_event) = events();
        let login = sign_in(&claude, on_event).expect("started");
        login.send_code("  right-code \n").expect("pasted");
        wait.recv_timeout(Duration::from_secs(10)).expect("it ends");
        assert_eq!(
            *seen.lock().expect("events"),
            [
                SignInEvent::Page("https://claude.ai/oauth/authorize?state=1".to_owned()),
                SignInEvent::Ended(Ok(())),
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_wrong_code_ends_with_the_cli_s_own_words() {
        let dir = tempfile::tempdir().expect("a folder");
        let claude = stand_in(
            dir.path(),
            "#!/bin/sh\nread code\necho 'Invalid code' >&2\nexit 1\n",
        );
        let (seen, wait, on_event) = events();
        let login = sign_in(&claude, on_event).expect("started");
        login.send_code("wrong").expect("pasted");
        wait.recv_timeout(Duration::from_secs(10)).expect("it ends");
        let seen = seen.lock().expect("events");
        match seen.last() {
            Some(SignInEvent::Ended(Err(why))) => assert!(why.contains("Invalid code"), "{why}"),
            other => panic!("ended in a failure, not {other:?}"),
        }
    }

    /// Stopped while it waits for the browser, a sign-in ends at once as
    /// one that did not finish; dropped, it is stopped too.
    #[cfg(unix)]
    #[test]
    fn a_sign_in_stopped_while_it_waits_ends_at_once() {
        let dir = tempfile::tempdir().expect("a folder");
        let claude = stand_in(
            dir.path(),
            "#!/bin/sh\necho 'https://claude.ai/x'\nexec sleep 60\n",
        );
        let (seen, wait, on_event) = events();
        let login = sign_in(&claude, on_event).expect("started");
        std::thread::sleep(Duration::from_millis(200));
        let begun = std::time::Instant::now();
        login.cancel();
        wait.recv_timeout(Duration::from_secs(10)).expect("it ends");
        assert!(
            begun.elapsed() < Duration::from_secs(5),
            "{:?}",
            begun.elapsed()
        );
        assert!(matches!(
            seen.lock().expect("events").last(),
            Some(SignInEvent::Ended(Err(_)))
        ));
        assert!(login.send_code("late").is_err(), "nothing to paste into");

        let (_, wait, on_event) = events();
        drop(sign_in(&claude, on_event).expect("started"));
        wait.recv_timeout(Duration::from_secs(10))
            .expect("a dropped sign-in ends");
    }

    #[cfg(unix)]
    #[test]
    fn signing_out_and_asking_run_the_cli_s_own_commands() {
        let dir = tempfile::tempdir().expect("a folder");
        let claude = stand_in(
            dir.path(),
            "#!/bin/sh\ncase \"$1 $2\" in\n'auth logout') echo 'Successfully logged out.'; exit 0;;\n'auth status') echo '{\"loggedIn\":false}'; exit 1;;\nesac\nexit 9\n",
        );
        sign_out(&claude).expect("signed out");
        assert_eq!(account(&claude).expect("asked"), Account::default());

        let failing = tempfile::tempdir().expect("a folder");
        let refusing = stand_in(
            failing.path(),
            "#!/bin/sh\necho 'no keychain' >&2\nexit 3\n",
        );
        let error = sign_out(&refusing).expect_err("refused");
        assert!(error.to_string().contains("no keychain"), "{error}");
    }
}
