// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! Whole transcripts of the real CLI (2.1.332, haiku, Concat's MCP server
//! headless; and a model that does not exist, for a failed API call), read
//! line by line as the session reads them. Recorded by hand, with the
//! user's paths, session ids, socket and sign-in expiry and the recording
//! session's own id masked, the lists of their own skills and plugins
//! emptied and the frame's base64 cut short. The server's names were
//! changed to PAO's afterwards - its key, `pao`, and with it its tools'
//! `mcp__pao__`, its own name and title, the version tool's title - and the
//! model's own words left as it wrote them.

use std::path::{Path, PathBuf};

use concat_assistant::{Event, parse_line};

/// Every event in a fixture, in order. A line that does not parse fails
/// the test: nothing the CLI wrote in these runs is unreadable.
fn events(name: &str) -> Vec<Event> {
    let path = fixtures().join(name);
    let text = std::fs::read_to_string(&path).unwrap();
    let mut events = Vec::new();
    for (n, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        match parse_line(line) {
            Ok(parsed) => events.extend(parsed),
            Err(error) => panic!("{name}:{}: {error}", n + 1),
        }
    }
    events
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn inits(events: &[Event]) -> Vec<(bool, usize)> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::Init {
                mcp_connected,
                tools,
                ..
            } => Some((*mcp_connected, tools.len())),
            _ => None,
        })
        .collect()
}

fn turns(events: &[Event]) -> Vec<(String, bool, Option<String>)> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::TurnFinished {
                subtype,
                is_error,
                terminal_reason,
                ..
            } => Some((subtype.clone(), *is_error, terminal_reason.clone())),
            _ => None,
        })
        .collect()
}

fn success() -> (String, bool, Option<String>) {
    ("success".into(), false, Some("completed".into()))
}

/// The tool results, each with the name of the call it answers - which
/// has to have come first.
fn results(events: &[Event]) -> Vec<(String, Event)> {
    let mut calls = Vec::new();
    let mut found = Vec::new();
    for event in events {
        match event {
            Event::ToolUse { id, name, .. } => calls.push((id.clone(), name.clone())),
            Event::ToolResult { tool_use_id, .. } => {
                let name = calls
                    .iter()
                    .find(|(id, _)| id == tool_use_id)
                    .map(|(_, name)| name.clone())
                    .unwrap_or_else(|| panic!("a result for {tool_use_id}, never called"));
                found.push((name, event.clone()));
            }
            _ => {}
        }
    }
    found
}

#[test]
fn every_fixture_reads_through() {
    let mut names: Vec<_> = std::fs::read_dir(fixtures())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".jsonl"))
        .collect();
    names.sort();
    assert!(names.len() >= 6, "{names:?}");
    for name in names {
        let events = events(&name);
        assert!(
            matches!(events.first(), Some(Event::Other | Event::Init { .. })),
            "{name}"
        );
        assert!(!turns(&events).is_empty(), "{name} never finishes a turn");
        // Each turn's streamed text is the text of its finished blocks -
        // but for a turn whose API call failed, where the CLI wrote the
        // only text itself and streamed none.
        let (mut streamed, mut finished) = (String::new(), String::new());
        for event in &events {
            match event {
                Event::TextDelta(text) => streamed.push_str(text),
                Event::AssistantText(text) => finished.push_str(text),
                Event::TurnFinished {
                    api_error_status, ..
                } => {
                    if api_error_status.is_some() {
                        assert_eq!(streamed, "", "{name}");
                    } else {
                        assert_eq!(streamed, finished, "{name}");
                    }
                    streamed.clear();
                    finished.clear();
                }
                _ => {}
            }
        }
    }
}

#[test]
fn a_failed_api_call_says_why_in_the_result_and_not_in_the_stream() {
    let events = events("api-error-404.jsonl");
    assert_eq!(inits(&events), [(false, 0)]);
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, Event::TextDelta(_)))
    );
    let said: Vec<&str> = events
        .iter()
        .filter_map(|event| match event {
            Event::AssistantText(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    match events.last() {
        Some(Event::TurnFinished {
            subtype,
            is_error,
            result,
            api_error_status,
            api_error_type,
            terminal_reason,
            errors,
            ..
        }) => {
            // `success`, and an error all the same.
            assert_eq!(subtype, "success");
            assert!(is_error);
            assert_eq!(*api_error_status, Some(404));
            assert_eq!(api_error_type.as_deref(), Some("not_found_error"));
            assert_eq!(terminal_reason.as_deref(), Some("api_error"));
            assert!(errors.is_empty());
            let result = result.as_deref().expect("the reason, in result");
            assert!(result.contains("claude-khong-ton-tai"), "{result}");
            assert_eq!(said, [result]);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn two_turns_one_conversation() {
    let events = events("multi-turn.jsonl");
    // init comes again at the start of every turn.
    assert_eq!(inits(&events), [(true, 42), (true, 42)]);
    assert_eq!(turns(&events), [success(), success()]);
    let results = results(&events);
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].0, "mcp__pao__concat_version");
    let sessions: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            Event::Init { session_id, .. } | Event::TurnFinished { session_id, .. } => {
                Some(session_id.as_str())
            }
            _ => None,
        })
        .collect();
    assert!(
        sessions.windows(2).all(|pair| pair[0] == pair[1]),
        "{sessions:?}"
    );
}

#[test]
fn an_interrupt_ends_the_turn_and_the_next_one_runs() {
    let events = events("interrupt-control.jsonl");
    let answer = events
        .iter()
        .position(|event| {
            *event
                == Event::ControlResponse {
                    request_id: "intr-1".into(),
                    ok: true,
                }
        })
        .expect("the interrupt is answered");
    let finished = events
        .iter()
        .position(|event| matches!(event, Event::TurnFinished { .. }))
        .unwrap();
    assert!(answer < finished);
    assert_eq!(
        turns(&events),
        [
            (
                "error_during_execution".into(),
                true,
                Some("aborted_streaming".into())
            ),
            success(),
        ]
    );
    match &events[finished] {
        Event::TurnFinished { errors, .. } => assert_eq!(errors.len(), 1),
        other => panic!("{other:?}"),
    }
}

#[test]
fn failed_tools_name_their_codes() {
    let events = events("tool-error.jsonl");
    let codes: Vec<_> = results(&events)
        .into_iter()
        .map(|(_, result)| match result {
            Event::ToolResult {
                is_error,
                error_code,
                text,
                ..
            } => {
                assert!(is_error);
                assert!(!text.contains("(code:"), "{text}");
                error_code
            }
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(codes, [Some("failed".into()), Some("notOpen".into())]);
    // The tools failed; the turn did not.
    assert_eq!(turns(&events), [success()]);
}

#[test]
fn a_preview_frame_comes_back_as_a_picture() {
    let events = events("image.jsonl");
    let results = results(&events);
    let frame = results
        .iter()
        .find(|(_, result)| {
            matches!(
                result,
                Event::ToolResult {
                    has_image: true,
                    ..
                }
            )
        })
        .expect("a result with a picture");
    assert_eq!(frame.0, "mcp__pao__preview_frame");
    match &frame.1 {
        Event::ToolResult { text, is_error, .. } => {
            assert!(!is_error);
            assert!(text.contains("\"width\":160"), "{text}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_server_that_did_not_start_shows_only_in_init() {
    let events = events("no-mcp.jsonl");
    assert_eq!(inits(&events), [(false, 0)]);
    // The turn still succeeds, with no tools: init is the only sign.
    assert_eq!(turns(&events), [success()]);
}

#[test]
fn a_refused_tool_is_said_twice() {
    let events = events("prompt-tool-denied.jsonl");
    let (tool_name, denied_id) = events
        .iter()
        .find_map(|event| match event {
            Event::PermissionDenied {
                tool_name,
                tool_use_id,
                message,
            } => {
                assert!(message.contains("denied"), "{message}");
                Some((tool_name.clone(), tool_use_id.clone()))
            }
            _ => None,
        })
        .expect("a permission_denied");
    assert_eq!(tool_name, "mcp__pao__concat_version");
    let results = results(&events);
    assert_eq!(results.len(), 1);
    match &results[0].1 {
        Event::ToolResult {
            tool_use_id,
            is_error,
            error_code,
            ..
        } => {
            assert_eq!(tool_use_id, &denied_id);
            assert!(is_error);
            assert_eq!(error_code, &None);
        }
        other => panic!("{other:?}"),
    }
}
