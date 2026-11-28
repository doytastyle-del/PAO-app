// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! The real CLI, found the way the window finds it and signed in with the
//! user's plan. Ignored by default - each run spends a little of the plan
//! and needs a network - and run by hand with
//! `cargo test -p concat-assistant -- --ignored`. Haiku, to spend least.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use concat_assistant::{
    Config, Event, GRACE, McpServer, Session, TOOL_PREFIX, auth_status, locate,
};

/// How long one turn may take.
const TURN: Duration = Duration::from_secs(120);

/// The installed app, whose MCP server the second test starts.
const APP: &str = "/Applications/Concat.app/Contents/MacOS/concat";

fn claude() -> PathBuf {
    let claude = locate::find(None).expect("Claude Code is installed");
    eprintln!("claude: {}", claude.display());
    assert!(
        auth_status(&claude).expect("claude auth status answers"),
        "Claude Code is signed in"
    );
    claude
}

/// Events up to and including the first `until` picks, failing on the
/// process's end or on `TURN` passing first.
fn until(events: &Receiver<Event>, until: impl Fn(&Event) -> bool) -> Vec<Event> {
    let deadline = Instant::now() + TURN;
    let mut seen = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let event = match events.recv_timeout(left) {
            Ok(event) => event,
            Err(RecvTimeoutError::Timeout) => panic!("nothing within {TURN:?}; saw {seen:?}"),
            Err(RecvTimeoutError::Disconnected) => panic!("the events ended; saw {seen:?}"),
        };
        if let Event::Exited { .. } = event {
            panic!("claude exited mid-turn: {event:?}; saw {seen:?}");
        }
        let done = until(&event);
        seen.push(event);
        if done {
            return seen;
        }
    }
}

fn turn_finished(event: &Event) -> bool {
    matches!(event, Event::TurnFinished { .. })
}

fn streamed(events: &[Event]) -> String {
    events
        .iter()
        .filter_map(|event| match event {
            Event::TextDelta(text) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

/// The turn's end: its subtype, terminal reason and session.
fn ending(events: &[Event]) -> (String, Option<String>, String) {
    match events.last() {
        Some(Event::TurnFinished {
            subtype,
            terminal_reason,
            session_id,
            ..
        }) => (subtype.clone(), terminal_reason.clone(), session_id.clone()),
        other => panic!("not the end of a turn: {other:?}"),
    }
}

fn scratch(dir: &Path) -> PathBuf {
    dir.join("assistant")
}

#[test]
#[ignore = "runs the real Claude Code CLI on the user's plan"]
fn a_real_conversation_answers_is_interrupted_and_goes_on() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = Config::new(claude(), "haiku", scratch(dir.path()));
    config.system_prompt = Some("Answer in as few words as possible.".into());
    let (session, events) = Session::start(&config).unwrap();

    // Turn 1.
    session.send("Reply with the word OK").unwrap();
    let first = until(&events, turn_finished);
    let (subtype, reason, session_id) = ending(&first);
    eprintln!("turn 1: {subtype} {reason:?}, said {:?}", streamed(&first));
    assert_eq!(subtype, "success");
    assert!(streamed(&first).contains("OK"), "{first:?}");
    assert!(
        first.iter().any(|event| matches!(
            event,
            Event::Init {
                mcp_connected: false,
                ..
            }
        )),
        "{first:?}"
    );

    // Turn 2, stopped as soon as it starts to answer.
    session
        .send("Count from 1 to 400, one number per line, nothing else.")
        .unwrap();
    until(&events, |event| matches!(event, Event::TextDelta(_)));
    let id = session.interrupt().unwrap();
    let second = until(&events, turn_finished);
    eprintln!("turn 2: interrupted ({id}): {:?}", ending(&second));
    assert!(
        second.contains(&Event::ControlResponse {
            request_id: id,
            ok: true
        }),
        "{second:?}"
    );
    match second.last() {
        Some(Event::TurnFinished {
            is_error,
            terminal_reason,
            ..
        }) => {
            assert!(is_error);
            assert_eq!(terminal_reason.as_deref(), Some("aborted_streaming"));
        }
        other => panic!("{other:?}"),
    }
    assert!(session.is_running(), "the process outlives the interrupt");

    // Turn 3, in the same conversation.
    session.send("Reply with the word OK").unwrap();
    let third = until(&events, turn_finished);
    let (subtype, reason, third_session) = ending(&third);
    eprintln!("turn 3: {subtype} {reason:?}, said {:?}", streamed(&third));
    assert_eq!(subtype, "success");
    assert_eq!(third_session, session_id);

    let started = Instant::now();
    assert_eq!(session.shutdown(GRACE).unwrap(), Some(0));
    eprintln!("shut down in {:?}", started.elapsed());
    assert_eq!(
        events.recv_timeout(Duration::from_secs(5)).unwrap(),
        Event::Exited { code: Some(0) }
    );
}

#[test]
#[ignore = "runs the real Claude Code CLI on the user's plan"]
fn concats_tools_reach_the_model_through_the_mcp_config() {
    if !Path::new(APP).exists() {
        eprintln!("skipped: no {APP}");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut config = Config::new(claude(), "haiku", scratch(dir.path()));
    config.mcp = Some(McpServer::headless(APP));
    let (session, events) = Session::start(&config).unwrap();

    session.send("Reply with the word OK").unwrap();
    let turn = until(&events, turn_finished);
    let (subtype, reason, _) = ending(&turn);
    let tools = turn
        .iter()
        .find_map(|event| match event {
            Event::Init {
                mcp_connected,
                tools,
                ..
            } => Some((*mcp_connected, tools.clone())),
            _ => None,
        })
        .expect("an init");
    eprintln!(
        "mcp: connected {}, {} tools; turn: {subtype} {reason:?}",
        tools.0,
        tools.1.len()
    );
    assert!(tools.0, "Concat's MCP server is connected");
    assert!(
        tools
            .1
            .iter()
            .any(|tool| *tool == format!("{TOOL_PREFIX}concat_version"))
    );
    assert!(tools.1.iter().all(|tool| tool.starts_with(TOOL_PREFIX)));
    assert_eq!(subtype, "success");
    assert_eq!(session.shutdown(GRACE).unwrap(), Some(0));
}
