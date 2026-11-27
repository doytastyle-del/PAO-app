// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! The CLI's stream-json, line by line: what it writes as typed
//! [`Event`]s, and the lines it is written.
//!
//! The CLI writes one JSON object a line, told apart by `type` and
//! `subtype`. The ones the assistant acts on become an [`Event`]; the rest
//! (hooks starting and answering, status, thinking and its token counts,
//! the stream's other deltas) are [`Event::Other`]. Fields this crate does
//! not know are passed over, so a newer CLI that says more still reads. A
//! line that is not JSON, or is missing a field an event cannot do without,
//! is a [`ParseError`]; one block of a message that cannot be read is
//! logged and left out, and the message's other blocks still count.
//!
//! Lines are read one at a time and carry no order this crate relies on:
//! one model message can arrive as several `assistant` lines with the same
//! `message.id`, one block each, so a tool call and its result are matched
//! by the call's id and nothing else.

use std::fmt;

use serde_json::Value;

use crate::MCP_SERVER;

/// What the CLI said, or what became of its process.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// `system/init`: the session is up. The CLI says it again at the start
    /// of every turn; take the latest.
    Init {
        /// The CLI's id for the conversation.
        session_id: String,
        /// The model it resolved the requested one to, such as
        /// `claude-haiku-5-5`.
        model: String,
        /// Whether Concat's MCP server ([`MCP_SERVER`]) is connected and
        /// gave the model its tools. A turn without them still runs and
        /// still ends in `success` - the model just cannot edit - so this
        /// is the one place to find out.
        mcp_connected: bool,
        /// Every tool the model has, by its full name
        /// (`mcp__concat__clips_split`).
        tools: Vec<String>,
    },
    /// A piece of the reply as it streams, to append to the reply so far.
    TextDelta(String),
    /// The model called a tool.
    ToolUse {
        /// The call's id, which its [`Event::ToolResult`] names.
        id: String,
        /// The tool's full name, `mcp__concat__<tool>`.
        name: String,
        /// Its arguments.
        input: Value,
    },
    /// A tool call's answer.
    ToolResult {
        /// The [`Event::ToolUse`] it answers.
        tool_use_id: String,
        /// Whether the tool failed, or was not allowed to run.
        is_error: bool,
        /// The answer's text blocks, joined by newlines. For a failure
        /// that names its code, the message without it.
        text: String,
        /// Whether the answer carries a picture (a preview frame).
        has_image: bool,
        /// The API's name for a failure, out of the `(code: notOpen)` the
        /// CLI leaves at the end of a failed call's text.
        error_code: Option<String>,
    },
    /// `system/permission_denied`: the CLI refused a tool call outright,
    /// because the tool is outside what the session allows. Its
    /// [`Event::ToolResult`] follows, as an error.
    PermissionDenied {
        /// The tool refused.
        tool_name: String,
        /// The call refused, empty when the CLI does not say.
        tool_use_id: String,
        /// Why, as the CLI tells the model.
        message: String,
    },
    /// A finished block of the reply. The model's own text came first as
    /// [`Event::TextDelta`]s; a message the CLI writes itself - why an API
    /// call failed, as from the model `<synthetic>` - comes only here, with
    /// no delta before it.
    AssistantText(String),
    /// `result`: the turn is over and the CLI waits for the next message.
    ///
    /// A failed API call - the plan's limit reached, a sign-in expired, an
    /// overloaded service, a model that does not exist - ends the turn with
    /// `subtype` `success` but `is_error`, an `api_error_status`, the reason
    /// in `result` and nothing in `errors`. The process lives on and takes
    /// the next message; it exits with 1 when its input closes after such a
    /// turn.
    TurnFinished {
        /// `success`, or how it failed: `error_during_execution` (a turn
        /// stopped by [`Session::interrupt`](crate::Session::interrupt)
        /// among others), `error_max_turns`, ...
        subtype: String,
        /// Whether the turn ended in an error, whatever `subtype` says.
        is_error: bool,
        /// The turn's last text: the reply, or why it failed. Not there
        /// when the turn was stopped.
        result: Option<String>,
        /// The HTTP status of a failed API call: 404, 429, 529, ...
        api_error_status: Option<u64>,
        /// The API's type for that failure, such as `not_found_error`.
        api_error_type: Option<String>,
        /// The API's code for that failure, when the CLI gives one.
        api_error_code: Option<String>,
        /// How many model turns it took.
        num_turns: u64,
        /// How long the model took, in milliseconds.
        duration_api_ms: u64,
        /// The CLI's id for the conversation.
        session_id: String,
        /// Why it ended: `completed`, `aborted_streaming` for an
        /// interrupted turn, ...
        terminal_reason: Option<String>,
        /// What went wrong, for the log, when it ended in an error.
        errors: Vec<String>,
    },
    /// `control_response`: the CLI's answer to a control request on its
    /// input, such as [`Session::interrupt`](crate::Session::interrupt)'s.
    ControlResponse {
        /// The request it answers.
        request_id: String,
        /// Whether the request was carried out.
        ok: bool,
    },
    /// `rate_limit_event`: where the plan's usage stands. Said about once
    /// per process, at no fixed point in a turn: it can come just before
    /// the turn's [`Event::TurnFinished`] or after it.
    RateLimit {
        /// `allowed`, `allowed_warning`, `rejected`, ...
        status: String,
        /// How much of the limit is used, 0 to 1.
        utilization: Option<f64>,
        /// Which limit: `five_hour`, `seven_day`, ...
        kind: Option<String>,
        /// When it resets, in Unix seconds.
        resets_at: Option<u64>,
    },
    /// The process ended: its exit code, or `None` when a signal ended it.
    /// Always the last event of a [`Session`](crate::Session); never parsed
    /// from a line.
    Exited {
        /// The exit code.
        code: Option<i32>,
    },
    /// A line the assistant has nothing to do with.
    Other,
}

/// A line of the CLI's output that could not be read as an event.
#[derive(Debug)]
pub enum ParseError {
    /// The line is not JSON.
    Json(serde_json::Error),
    /// The line is JSON, but not an object with a `type`.
    NotAnEvent,
    /// An event without a field it cannot do without.
    Missing {
        /// Which event, by its `type` (and block or subtype).
        event: &'static str,
        /// The field, as a path from the line's top.
        field: &'static str,
    },
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParseError::Json(error) => write!(f, "not JSON: {error}"),
            ParseError::NotAnEvent => write!(f, "not an object with a type"),
            ParseError::Missing { event, field } => write!(f, "{event} without {field}"),
        }
    }
}

impl std::error::Error for ParseError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ParseError::Json(error) => Some(error),
            _ => None,
        }
    }
}

/// The events in one line of the CLI's stream-json output, in order.
///
/// Always at least one: a message can carry several blocks (text and a
/// tool call, or the results of calls made together), and a line with
/// nothing for the assistant is `[Event::Other]`.
pub fn parse_line(line: &str) -> Result<Vec<Event>, ParseError> {
    let value: Value = serde_json::from_str(line).map_err(ParseError::Json)?;
    let kind = value
        .get("type")
        .and_then(Value::as_str)
        .ok_or(ParseError::NotAnEvent)?;
    let events = match kind {
        "system" => match value.get("subtype").and_then(Value::as_str) {
            Some("init") => vec![init(&value)?],
            Some("permission_denied") => vec![permission_denied(&value)?],
            _ => Vec::new(),
        },
        "stream_event" => vec![stream(&value)?],
        "assistant" => assistant(&value)?,
        "user" => user(&value)?,
        "result" => vec![result(&value)?],
        "control_response" => vec![control_response(&value)?],
        "rate_limit_event" => vec![rate_limit(&value)?],
        _ => Vec::new(),
    };
    Ok(if events.is_empty() {
        vec![Event::Other]
    } else {
        events
    })
}

/// The line that sends `text` to the CLI as the user's message, without its
/// newline: `{"type":"user","message":{"role":"user","content":"..."},"parent_tool_use_id":null}`
/// (its keys in whichever order `serde_json` keeps them).
pub fn user_message(text: &str) -> String {
    serde_json::json!({
        "type": "user",
        "message": { "role": "user", "content": text },
        "parent_tool_use_id": null,
    })
    .to_string()
}

/// The line that stops the turn in progress, without its newline:
/// `{"type":"control_request","request_id":"...","request":{"subtype":"interrupt"}}`.
/// The CLI answers with an [`Event::ControlResponse`] naming `request_id`,
/// ends the turn with an error [`Event::TurnFinished`], and waits for the
/// next message.
pub fn interrupt_request(request_id: &str) -> String {
    serde_json::json!({
        "type": "control_request",
        "request_id": request_id,
        "request": { "subtype": "interrupt" },
    })
    .to_string()
}

fn init(value: &Value) -> Result<Event, ParseError> {
    let tools: Vec<String> = value
        .get("tools")
        .and_then(Value::as_array)
        .map(|tools| {
            tools
                .iter()
                .filter_map(|tool| tool.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let connected = value
        .get("mcp_servers")
        .and_then(Value::as_array)
        .is_some_and(|servers| {
            servers.iter().any(|server| {
                server.get("name").and_then(Value::as_str) == Some(MCP_SERVER)
                    && server.get("status").and_then(Value::as_str) == Some("connected")
            })
        });
    let prefix = format!("mcp__{MCP_SERVER}__");
    let has_tools = tools.iter().any(|tool| tool.starts_with(&prefix));
    Ok(Event::Init {
        session_id: required(value, "session_id", "system/init", "session_id")?,
        model: text(value, "model"),
        mcp_connected: connected && has_tools,
        tools,
    })
}

fn permission_denied(value: &Value) -> Result<Event, ParseError> {
    Ok(Event::PermissionDenied {
        tool_name: required(value, "tool_name", "system/permission_denied", "tool_name")?,
        tool_use_id: text(value, "tool_use_id"),
        message: text(value, "message"),
    })
}

fn stream(value: &Value) -> Result<Event, ParseError> {
    let event = value.get("event").ok_or(ParseError::Missing {
        event: "stream_event",
        field: "event",
    })?;
    if event.get("type").and_then(Value::as_str) != Some("content_block_delta") {
        return Ok(Event::Other);
    }
    let Some(delta) = event.get("delta") else {
        return Ok(Event::Other);
    };
    if delta.get("type").and_then(Value::as_str) != Some("text_delta") {
        return Ok(Event::Other);
    }
    Ok(Event::TextDelta(required(
        delta,
        "text",
        "stream_event/text_delta",
        "event.delta.text",
    )?))
}

/// An `assistant` line: text and tool calls. A block that cannot be read
/// is logged and passed over, and the line's other blocks still count.
fn assistant(value: &Value) -> Result<Vec<Event>, ParseError> {
    let content = content(value, "assistant")?;
    if let Some(text) = content.as_str() {
        return Ok(vec![Event::AssistantText(text.to_owned())]);
    }
    Ok(blocks(content, |block| {
        Ok(match block.get("type").and_then(Value::as_str) {
            Some("text") => Some(Event::AssistantText(required(
                block,
                "text",
                "assistant/text",
                "message.content[].text",
            )?)),
            Some("tool_use") => Some(Event::ToolUse {
                id: required(block, "id", "assistant/tool_use", "message.content[].id")?,
                name: required(
                    block,
                    "name",
                    "assistant/tool_use",
                    "message.content[].name",
                )?,
                input: block.get("input").cloned().unwrap_or(Value::Null),
            }),
            _ => None,
        })
    }))
}

/// A `user` line: the results of tool calls. Its other blocks - the CLI's
/// own "[Request interrupted by user]", the user's text echoed back - are
/// not events, and a result that cannot be read is logged and passed over.
fn user(value: &Value) -> Result<Vec<Event>, ParseError> {
    let content = content(value, "user")?;
    Ok(blocks(content, |block| {
        if block.get("type").and_then(Value::as_str) != Some("tool_result") {
            return Ok(None);
        }
        let tool_use_id = required(
            block,
            "tool_use_id",
            "user/tool_result",
            "message.content[].tool_use_id",
        )?;
        let is_error = block
            .get("is_error")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let (text, has_image) = result_content(block.get("content"));
        let (text, error_code) = match is_error.then(|| error_code(&text)).flatten() {
            Some((message, code)) => (message.to_owned(), Some(code.to_owned())),
            None => (text, None),
        };
        Ok(Some(Event::ToolResult {
            tool_use_id,
            is_error,
            text,
            has_image,
            error_code,
        }))
    }))
}

/// The events in a message's blocks, in order: what `read` makes of each,
/// with a block it cannot read logged and left out.
fn blocks(
    content: &Value,
    read: impl Fn(&Value) -> Result<Option<Event>, ParseError>,
) -> Vec<Event> {
    let mut events = Vec::new();
    for block in content.as_array().into_iter().flatten() {
        match read(block) {
            Ok(Some(event)) => events.push(event),
            Ok(None) => {}
            Err(error) => log::warn!("assistant: a block claude wrote was passed over: {error}"),
        }
    }
    events
}

/// A tool result's `content`: a string, or blocks whose text blocks are
/// joined by newlines; and whether one of the blocks is an image.
fn result_content(content: Option<&Value>) -> (String, bool) {
    match content {
        Some(Value::String(text)) => (text.clone(), false),
        Some(Value::Array(blocks)) => {
            let kind = |block: &Value| block.get("type").and_then(Value::as_str).map(str::to_owned);
            let text = blocks
                .iter()
                .filter(|block| kind(block).as_deref() == Some("text"))
                .filter_map(|block| block.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n");
            let has_image = blocks
                .iter()
                .any(|block| kind(block).as_deref() == Some("image"));
            (text, has_image)
        }
        _ => (String::new(), false),
    }
}

/// A failure's message and the API's code for it, out of the
/// `"... (code: notOpen)"` a failed call's text ends with.
fn error_code(text: &str) -> Option<(&str, &str)> {
    let inner = text.trim_end().strip_suffix(')')?;
    let start = inner.rfind("(code: ")?;
    let code = &inner[start + "(code: ".len()..];
    let is_code = !code.is_empty()
        && code
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    is_code.then(|| (inner[..start].trim_end(), code))
}

fn result(value: &Value) -> Result<Event, ParseError> {
    let errors = value
        .get("errors")
        .and_then(Value::as_array)
        .map(|errors| {
            errors
                .iter()
                .map(|error| match error.as_str() {
                    Some(text) => text.to_owned(),
                    None => error.to_string(),
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(Event::TurnFinished {
        subtype: required(value, "subtype", "result", "subtype")?,
        is_error: value
            .get("is_error")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        result: optional(value, "result"),
        api_error_status: number(value.get("api_error_status")),
        api_error_type: optional(value, "api_error_type"),
        api_error_code: optional(value, "api_error_code"),
        num_turns: number(value.get("num_turns")).unwrap_or(0),
        duration_api_ms: number(value.get("duration_api_ms")).unwrap_or(0),
        session_id: text(value, "session_id"),
        terminal_reason: optional(value, "terminal_reason"),
        errors,
    })
}

fn control_response(value: &Value) -> Result<Event, ParseError> {
    let response = value.get("response").ok_or(ParseError::Missing {
        event: "control_response",
        field: "response",
    })?;
    Ok(Event::ControlResponse {
        request_id: required(
            response,
            "request_id",
            "control_response",
            "response.request_id",
        )?,
        ok: response.get("subtype").and_then(Value::as_str) == Some("success"),
    })
}

fn rate_limit(value: &Value) -> Result<Event, ParseError> {
    let info = value.get("rate_limit_info").ok_or(ParseError::Missing {
        event: "rate_limit_event",
        field: "rate_limit_info",
    })?;
    Ok(Event::RateLimit {
        status: required(info, "status", "rate_limit_event", "rate_limit_info.status")?,
        utilization: info.get("utilization").and_then(Value::as_f64),
        kind: info
            .get("rateLimitType")
            .and_then(Value::as_str)
            .map(str::to_owned),
        resets_at: number(info.get("resetsAt")),
    })
}

/// A message's `message.content`.
fn content<'a>(value: &'a Value, event: &'static str) -> Result<&'a Value, ParseError> {
    value
        .get("message")
        .and_then(|message| message.get("content"))
        .ok_or(ParseError::Missing {
            event,
            field: "message.content",
        })
}

/// A string field that has to be there.
fn required(
    value: &Value,
    key: &str,
    event: &'static str,
    field: &'static str,
) -> Result<String, ParseError> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or(ParseError::Missing { event, field })
}

/// A string field, if it is there and a string.
fn optional(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_owned)
}

/// A string field, empty when it is not there.
fn text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// A count or a time that is a whole number, written as an integer or not.
fn number(value: Option<&Value>) -> Option<u64> {
    let value = value?;
    value.as_u64().or_else(|| {
        value
            .as_f64()
            .filter(|number| number.is_finite() && *number >= 0.0)
            .map(|number| number.round() as u64)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn one(line: &str) -> Event {
        let mut events = parse_line(line).unwrap();
        assert_eq!(events.len(), 1, "{events:?}");
        events.remove(0)
    }

    #[test]
    fn init_says_whether_concat_is_connected_and_which_tools_there_are() {
        let line = r#"{"type":"system","subtype":"init","cwd":"/data/assistant","session_id":"13b71357-d694-43b4-8bd6-0ed96ff7ffa4","tools":["mcp__concat__concat_version","mcp__concat__clips_split"],"mcp_servers":[{"name":"concat","status":"connected","source":"dynamic"}],"model":"claude-haiku-5-5","permissionMode":"dontAsk","apiKeySource":"none","claude_code_version":"2.1.332","uuid":"4fbb5875-7a24-41a7-9b10-09ff03ae4cc1"}"#;
        assert_eq!(
            one(line),
            Event::Init {
                session_id: "13b71357-d694-43b4-8bd6-0ed96ff7ffa4".into(),
                model: "claude-haiku-5-5".into(),
                mcp_connected: true,
                tools: vec![
                    "mcp__concat__concat_version".into(),
                    "mcp__concat__clips_split".into()
                ],
            }
        );
    }

    #[test]
    fn init_without_concat_connected_says_so() {
        let concat_tools = json!(["mcp__concat__concat_version"]);
        for (servers, tools) in [
            (json!([]), json!([])),
            (json!([{"name": "concat", "status": "failed"}]), json!([])),
            (
                json!([{"name": "concat", "status": "pending"}]),
                concat_tools.clone(),
            ),
            (
                json!([{"name": "other", "status": "connected"}]),
                concat_tools.clone(),
            ),
            // Connected, but it gave the model no tools.
            (
                json!([{"name": "concat", "status": "connected"}]),
                json!([]),
            ),
            (
                json!([{"name": "concat", "status": "connected"}]),
                json!(["mcp__other__thing"]),
            ),
        ] {
            let line = json!({
                "type": "system", "subtype": "init", "session_id": "s",
                "tools": tools, "mcp_servers": servers, "model": "m",
            });
            match one(&line.to_string()) {
                Event::Init { mcp_connected, .. } => {
                    assert!(!mcp_connected, "{servers} {tools}")
                }
                other => panic!("{other:?}"),
            }
        }
        // No list at all is not connected either.
        match one(r#"{"type":"system","subtype":"init","session_id":"s"}"#) {
            Event::Init {
                mcp_connected,
                tools,
                model,
                ..
            } => {
                assert!(!mcp_connected);
                assert!(tools.is_empty());
                assert_eq!(model, "");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_text_delta_is_a_piece_of_the_reply() {
        let line = r#"{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"OK"}},"session_id":"13b71357","parent_tool_use_id":null,"uuid":"7c350fce","api_message_id":"msg_011ChSgrXfJ1ZbrqhYyH9Yom"}"#;
        assert_eq!(one(line), Event::TextDelta("OK".into()));
    }

    #[test]
    fn the_streams_other_events_are_other() {
        for line in [
            r#"{"type":"stream_event","event":{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"path\":"}},"session_id":"s","parent_tool_use_id":null}"#,
            r#"{"type":"stream_event","event":{"type":"message_start","message":{"model":"claude-haiku-5-5","content":[]}},"session_id":"s"}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}},"session_id":"s"}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"hmm"}},"session_id":"s"}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"EqQB"}},"session_id":"s"}"#,
            r#"{"type":"stream_event","event":{"type":"message_stop"},"session_id":"s"}"#,
        ] {
            assert_eq!(one(line), Event::Other, "{line}");
        }
    }

    #[test]
    fn hooks_status_and_thinking_are_other() {
        for line in [
            r#"{"type":"system","subtype":"hook_started","hook_id":"e921b09d","hook_name":"SessionStart:startup","hook_event":"SessionStart","session_id":"s"}"#,
            r#"{"type":"system","subtype":"hook_response","hook_id":"e921b09d","output":"","stdout":"","stderr":"","exit_code":0,"outcome":"success","session_id":"s"}"#,
            r#"{"type":"system","subtype":"status","status":"requesting","session_id":"s"}"#,
            r#"{"type":"system","subtype":"thinking_tokens","estimated_tokens":213,"estimated_tokens_delta":163,"session_id":"s","uuid":"u"}"#,
            r#"{"type":"system","subtype":"compact_boundary","session_id":"s"}"#,
            r#"{"type":"system"}"#,
            r#"{"type":"something_new","payload":{"a":1}}"#,
        ] {
            assert_eq!(one(line), Event::Other, "{line}");
        }
    }

    #[test]
    fn a_tool_call_is_named_and_carries_its_arguments() {
        let line = r#"{"type":"assistant","message":{"model":"claude-haiku-5-5","id":"msg_01","type":"message","role":"assistant","content":[{"type":"tool_use","id":"toolu_01AbC","name":"mcp__concat__concat_version","input":{}}],"stop_reason":null},"parent_tool_use_id":null,"session_id":"s","uuid":"u"}"#;
        assert_eq!(
            one(line),
            Event::ToolUse {
                id: "toolu_01AbC".into(),
                name: "mcp__concat__concat_version".into(),
                input: json!({}),
            }
        );
        let split = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"toolu_02","name":"mcp__concat__clips_split","input":{"path":"/edits/Reel","clip":"c3","at":4.5}}]}}"#;
        match one(split) {
            Event::ToolUse { input, .. } => assert_eq!(input["at"], 4.5),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_tool_result_as_a_string() {
        let line = r#"{"type":"user","message":{"role":"user","content":[{"tool_use_id":"toolu_01AbC","type":"tool_result","content":"{\"version\":\"0.2.12\"}"}]},"parent_tool_use_id":null,"session_id":"s","uuid":"u"}"#;
        assert_eq!(
            one(line),
            Event::ToolResult {
                tool_use_id: "toolu_01AbC".into(),
                is_error: false,
                text: r#"{"version":"0.2.12"}"#.into(),
                has_image: false,
                error_code: None,
            }
        );
    }

    #[test]
    fn a_tool_result_as_blocks_keeps_their_text_and_says_there_is_a_picture() {
        let line = r#"{"type":"user","message":{"role":"user","content":[{"tool_use_id":"toolu_03","type":"tool_result","content":[{"type":"image","source":{"type":"base64","media_type":"image/png","data":"iVBORw0KGgo"}},{"type":"text","text":"[Image: source: /Users/user/frame.png]"},{"type":"text","text":"{\"height\":90,\"time\":1,\"width\":160}"}]}]}}"#;
        assert_eq!(
            one(line),
            Event::ToolResult {
                tool_use_id: "toolu_03".into(),
                is_error: false,
                text: "[Image: source: /Users/user/frame.png]\n{\"height\":90,\"time\":1,\"width\":160}"
                    .into(),
                has_image: true,
                error_code: None,
            }
        );
    }

    #[test]
    fn a_failed_tool_names_its_code() {
        let line = r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","content":"/tmp/khong-co is not open - open it first (code: notOpen)","is_error":true,"tool_use_id":"toolu_04"}]}}"#;
        assert_eq!(
            one(line),
            Event::ToolResult {
                tool_use_id: "toolu_04".into(),
                is_error: true,
                text: "/tmp/khong-co is not open - open it first".into(),
                has_image: false,
                error_code: Some("notOpen".into()),
            }
        );
        let blocks = r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t","content":[{"type":"text","text":"could not read /tmp/x/concat.json: No such file or directory (os error 2) (code: failed)"}],"is_error":true}]}}"#;
        match one(blocks) {
            Event::ToolResult {
                text, error_code, ..
            } => {
                assert_eq!(
                    text,
                    "could not read /tmp/x/concat.json: No such file or directory (os error 2)"
                );
                assert_eq!(error_code.as_deref(), Some("failed"));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_failure_without_a_code_keeps_its_text() {
        for (content, is_error) in [
            (
                "Permission to use mcp__concat__concat_version has been denied.",
                true,
            ),
            ("ends in a bracket (os error 2)", true),
            ("ends in (code: )", true),
            // Only a failure's code is taken out.
            ("all good (code: notOpen)", false),
        ] {
            let line = json!({"type": "user", "message": {"content": [
                {"type": "tool_result", "tool_use_id": "t", "content": content, "is_error": is_error}
            ]}});
            match one(&line.to_string()) {
                Event::ToolResult {
                    text, error_code, ..
                } => {
                    assert_eq!(text, content);
                    assert_eq!(error_code, None, "{content}");
                }
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn a_refused_tool_is_a_permission_denied() {
        let line = r#"{"type":"system","subtype":"permission_denied","tool_name":"mcp__concat__concat_version","tool_use_id":"toolu_01J4","decision_reason_type":"mode","message":"Permission to use mcp__concat__concat_version has been denied because Claude Code is running in don't ask mode.","session_id":"s","uuid":"u"}"#;
        assert_eq!(
            one(line),
            Event::PermissionDenied {
                tool_name: "mcp__concat__concat_version".into(),
                tool_use_id: "toolu_01J4".into(),
                message: "Permission to use mcp__concat__concat_version has been denied because Claude Code is running in don't ask mode.".into(),
            }
        );
    }

    #[test]
    fn results_of_calls_made_together_come_in_order() {
        let line = r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"a","content":"one"},{"type":"tool_result","tool_use_id":"b","content":"two"}]}}"#;
        let events = parse_line(line).unwrap();
        let ids: Vec<_> = events
            .iter()
            .map(|event| match event {
                Event::ToolResult { tool_use_id, .. } => tool_use_id.as_str(),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(ids, ["a", "b"]);
    }

    #[test]
    fn a_message_with_text_and_a_tool_call_is_both() {
        let line = r#"{"type":"assistant","message":{"content":[{"type":"thinking","thinking":"..."},{"type":"text","text":"Splitting it now."},{"type":"tool_use","id":"t","name":"mcp__concat__clips_split","input":{}}]}}"#;
        assert_eq!(
            parse_line(line).unwrap(),
            vec![
                Event::AssistantText("Splitting it now.".into()),
                Event::ToolUse {
                    id: "t".into(),
                    name: "mcp__concat__clips_split".into(),
                    input: json!({}),
                },
            ]
        );
    }

    #[test]
    fn a_finished_text_block_is_assistant_text() {
        let line = r#"{"type":"assistant","message":{"model":"claude-haiku-5-5","id":"msg_011","type":"message","role":"assistant","content":[{"type":"text","text":"OK"}],"stop_reason":null},"parent_tool_use_id":null,"session_id":"s"}"#;
        assert_eq!(one(line), Event::AssistantText("OK".into()));
    }

    #[test]
    fn a_message_with_nothing_to_show_is_other() {
        assert_eq!(
            one(
                r#"{"type":"assistant","message":{"content":[{"type":"thinking","thinking":"...","signature":"EqQB"}]}}"#
            ),
            Event::Other
        );
        // What the CLI writes in the user's name when a turn is stopped.
        assert_eq!(
            one(
                r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"[Request interrupted by user]"}]}}"#
            ),
            Event::Other
        );
        // The user's own text, as `--replay-user-messages` echoes it.
        assert_eq!(
            one(r#"{"type":"user","message":{"role":"user","content":"Cut the intro"}}"#),
            Event::Other
        );
    }

    #[test]
    fn a_result_ends_the_turn() {
        let line = r#"{"type":"result","subtype":"success","is_error":false,"api_error_status":null,"duration_ms":3210,"duration_api_ms":2947,"num_turns":1,"result":"OK","stop_reason":"end_turn","session_id":"13b71357-d694-43b4-8bd6-0ed96ff7ffa4","total_cost_usd":0.00083079,"usage":{"input_tokens":2,"output_tokens":4},"terminal_reason":"completed","uuid":"u"}"#;
        assert_eq!(
            one(line),
            Event::TurnFinished {
                subtype: "success".into(),
                is_error: false,
                result: Some("OK".into()),
                api_error_status: None,
                api_error_type: None,
                api_error_code: None,
                num_turns: 1,
                duration_api_ms: 2947,
                session_id: "13b71357-d694-43b4-8bd6-0ed96ff7ffa4".into(),
                terminal_reason: Some("completed".into()),
                errors: Vec::new(),
            }
        );
    }

    #[test]
    fn a_failed_api_call_is_a_success_that_is_an_error_and_says_why_in_result() {
        let line = r#"{"duration_api_ms":0,"stop_reason":"stop_sequence","session_id":"s","total_cost_usd":0,"permission_denials":[],"terminal_reason":"api_error","is_error":true,"num_turns":1,"subtype":"success","api_error_status":429,"api_error_type":"rate_limit_error","api_error_code":"plan_limit_reached","result":"You've hit your limit · resets 4pm","type":"result","errors":[]}"#;
        assert_eq!(
            one(line),
            Event::TurnFinished {
                subtype: "success".into(),
                is_error: true,
                result: Some("You've hit your limit · resets 4pm".into()),
                api_error_status: Some(429),
                api_error_type: Some("rate_limit_error".into()),
                api_error_code: Some("plan_limit_reached".into()),
                num_turns: 1,
                duration_api_ms: 0,
                session_id: "s".into(),
                terminal_reason: Some("api_error".into()),
                errors: Vec::new(),
            }
        );
    }

    #[test]
    fn an_interrupted_turn_ends_in_an_error_without_a_result() {
        let line = r#"{"type":"result","subtype":"error_during_execution","is_error":true,"duration_api_ms":1209.0,"num_turns":2,"stop_reason":null,"session_id":"s","terminal_reason":"aborted_streaming","errors":["[ede_diagnostic] result_type=user last_content_type=n/a stop_reason=null"],"permission_denials":[]}"#;
        assert_eq!(
            one(line),
            Event::TurnFinished {
                subtype: "error_during_execution".into(),
                is_error: true,
                result: None,
                api_error_status: None,
                api_error_type: None,
                api_error_code: None,
                num_turns: 2,
                duration_api_ms: 1209,
                session_id: "s".into(),
                terminal_reason: Some("aborted_streaming".into()),
                errors: vec![
                    "[ede_diagnostic] result_type=user last_content_type=n/a stop_reason=null"
                        .into()
                ],
            }
        );
    }

    #[test]
    fn a_control_response_names_its_request() {
        let line = r#"{"type":"control_response","response":{"subtype":"success","request_id":"intr-1","response":{"still_queued":[]}}}"#;
        assert_eq!(
            one(line),
            Event::ControlResponse {
                request_id: "intr-1".into(),
                ok: true,
            }
        );
        let refused = r#"{"type":"control_response","response":{"subtype":"error","request_id":"intr-2","error":"no turn in progress"}}"#;
        assert_eq!(
            one(refused),
            Event::ControlResponse {
                request_id: "intr-2".into(),
                ok: false,
            }
        );
    }

    #[test]
    fn a_rate_limit_warning_says_how_much_is_used() {
        let line = r#"{"type":"rate_limit_event","rate_limit_info":{"status":"allowed_warning","resetsAt":1796277600,"rateLimitType":"seven_day","utilization":0.67,"overageStatus":"rejected","isUsingOverage":false,"unifiedWindows":{"seven_day":{"utilization":0.67,"resetsAt":1796277600,"status":"allowed"}}},"uuid":"u","session_id":"s"}"#;
        assert_eq!(
            one(line),
            Event::RateLimit {
                status: "allowed_warning".into(),
                utilization: Some(0.67),
                kind: Some("seven_day".into()),
                resets_at: Some(1796277600),
            }
        );
        assert_eq!(
            one(r#"{"type":"rate_limit_event","rate_limit_info":{"status":"allowed"}}"#),
            Event::RateLimit {
                status: "allowed".into(),
                utilization: None,
                kind: None,
                resets_at: None,
            }
        );
    }

    #[test]
    fn a_line_that_is_not_json_is_an_error_not_a_panic() {
        for line in [
            "",
            "Error: unknown option '--frobnicate'",
            "{\"type\":\"result\"",
        ] {
            assert!(
                matches!(parse_line(line), Err(ParseError::Json(_))),
                "{line:?}"
            );
        }
    }

    #[test]
    fn json_that_is_not_an_event_is_an_error() {
        for line in [
            "[1,2]",
            "42",
            "null",
            r#"{"subtype":"init"}"#,
            r#"{"type":7}"#,
        ] {
            assert!(
                matches!(parse_line(line), Err(ParseError::NotAnEvent)),
                "{line}"
            );
        }
    }

    #[test]
    fn an_event_missing_what_it_needs_names_the_field() {
        let cases = [
            (
                r#"{"type":"system","subtype":"init"}"#,
                "system/init",
                "session_id",
            ),
            (
                r#"{"type":"system","subtype":"permission_denied","message":"no"}"#,
                "system/permission_denied",
                "tool_name",
            ),
            (
                r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta"}}}"#,
                "stream_event/text_delta",
                "event.delta.text",
            ),
            (r#"{"type":"stream_event"}"#, "stream_event", "event"),
            (
                r#"{"type":"assistant","message":{"role":"assistant"}}"#,
                "assistant",
                "message.content",
            ),
            (r#"{"type":"user","message":{}}"#, "user", "message.content"),
            (r#"{"type":"result","is_error":false}"#, "result", "subtype"),
            (
                r#"{"type":"control_response"}"#,
                "control_response",
                "response",
            ),
            (
                r#"{"type":"control_response","response":{"subtype":"success"}}"#,
                "control_response",
                "response.request_id",
            ),
            (
                r#"{"type":"rate_limit_event"}"#,
                "rate_limit_event",
                "rate_limit_info",
            ),
            (
                r#"{"type":"rate_limit_event","rate_limit_info":{"utilization":0.9}}"#,
                "rate_limit_event",
                "rate_limit_info.status",
            ),
        ];
        for (line, event, field) in cases {
            match parse_line(line) {
                Err(ParseError::Missing {
                    event: got_event,
                    field: got_field,
                }) => assert_eq!((got_event, got_field), (event, field), "{line}"),
                other => panic!("{line}: {other:?}"),
            }
        }
    }

    #[test]
    fn a_broken_block_is_left_out_and_the_rest_of_the_line_kept() {
        // The first result has no id to match it by.
        let results = r#"{"type":"user","message":{"content":[{"type":"tool_result","content":"lost"},{"type":"tool_result","tool_use_id":"b","content":"kept"}]}}"#;
        assert_eq!(
            parse_line(results).unwrap(),
            vec![Event::ToolResult {
                tool_use_id: "b".into(),
                is_error: false,
                text: "kept".into(),
                has_image: false,
                error_code: None,
            }]
        );
        // A tool call without its id, between text that is fine.
        let message = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"One."},{"type":"tool_use","name":"mcp__concat__clips_split","input":{}},{"type":"text","text":"Two."}]}}"#;
        assert_eq!(
            parse_line(message).unwrap(),
            vec![
                Event::AssistantText("One.".into()),
                Event::AssistantText("Two.".into()),
            ]
        );
        // Nothing left is a line with nothing for the assistant.
        let only = r#"{"type":"assistant","message":{"content":[{"type":"text"}]}}"#;
        assert_eq!(parse_line(only).unwrap(), vec![Event::Other]);
    }

    #[test]
    fn the_users_message_is_one_line_in_the_shape_the_cli_reads() {
        let line = user_message("Reply with the word OK");
        assert_eq!(
            serde_json::from_str::<Value>(&line).unwrap(),
            json!({
                "type": "user",
                "message": {"role": "user", "content": "Reply with the word OK"},
                "parent_tool_use_id": null,
            })
        );
        let tricky = "Cắt đoạn \"intro\"\nrồi thêm tiêu đề \\ cuối";
        let line = user_message(tricky);
        assert!(!line.contains('\n'));
        let back: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(back["message"]["content"], tricky);
        assert_eq!(back["parent_tool_use_id"], Value::Null);
    }

    #[test]
    fn an_interrupt_is_a_control_request() {
        let line = interrupt_request("concat-1");
        assert!(!line.contains('\n'));
        assert_eq!(
            serde_json::from_str::<Value>(&line).unwrap(),
            json!({
                "type": "control_request",
                "request_id": "concat-1",
                "request": {"subtype": "interrupt"},
            })
        );
    }
}
