// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! The assistant's conversation as the pane shows it: what the person
//! asked, Claude's answer as it streams, each tool it used and how that
//! went, and how each turn ended - folded from the CLI's events
//! ([`concat_assistant::Event`]) and nothing else, so it is tested against
//! the CLI's own recorded lines with no window and no process.
//!
//! [`Chat::apply`] folds one event in and says what the pane must do about
//! it beyond showing it ([`Effect`]); [`Chat::rows`] is the list as it
//! reads in the interface's language at the moment it is asked, so a
//! change of language rewords every row, the old ones included.
//!
//! A reply is a run of streamed text. A tool call ends it, and the text
//! after the call is a reply of its own, so the list reads in the order it
//! happened: what Claude said it would do, the tools it used, what it
//! found. Calls and their results are matched by the call's id, never by
//! order: one model message can come as several lines.
//!
//! A project keeps its conversation: [`Chat::saved`] is what is written
//! beside the project (see `History` in the pane), [`Chat::restore`] puts
//! it back on screen when the project is opened again, and
//! [`Chat::earlier`] is the latest of it as text, for the next process to
//! read, so Claude goes on where it was.

use concat_assistant::{Event, TOOL_PREFIX};
use serde::{Deserialize, Serialize};

use crate::i18n::{t, tf};

/// How much of a failure's own words a row keeps.
const DETAIL_CHARS: usize = 600;

/// One entry of the conversation.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// What the person asked.
    User(String),
    /// Claude's answer, as much of it as has come.
    Reply(String),
    /// A tool Claude used.
    Activity(Activity),
    /// What the window has to say about the conversation.
    Notice(Notice),
}

/// A tool call, from its start to its answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Activity {
    /// The call's id, which its answer names.
    pub id: String,
    /// The tool's own name, past the server's prefix: `clips_split`.
    pub tool: String,
    pub step: Step,
    /// Why it failed, in the tool's or the CLI's own words, for one that
    /// did; empty otherwise.
    pub error: String,
    /// The CLI would not run it, rather than the tool failing.
    pub refused: bool,
}

/// Where a tool call is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Running,
    Done,
    Failed,
    /// The turn ended before it answered: stopped, or the process went.
    Stopped,
}

/// The window's own lines in the conversation.
#[derive(Clone, Debug, PartialEq)]
pub enum Notice {
    /// The person stopped the turn.
    Stopped,
    /// The turn ended in an error.
    TurnFailed(Failure),
    /// A new conversation, about the project of this name: the one on
    /// screen changed.
    NewProject(String),
    /// A message could not be handed to the process.
    NotSent(String),
    /// The process runs on the model of this name now: the person chose
    /// another. The conversation goes on.
    ModelChanged(String),
    /// What is above was said earlier on this project, and kept with it.
    Earlier,
}

/// One entry of the conversation as it is kept with the project: what the
/// person asked, Claude's answers and the tools it used - never the
/// window's own notices, which were about that moment.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Saved {
    User {
        text: String,
    },
    Reply {
        text: String,
    },
    Tool {
        tool: String,
        /// `done`, `failed` or `stopped`.
        step: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        error: String,
    },
}

/// How a turn failed, as the CLI put it.
#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    /// `success` for a failed API call, else how the turn ended.
    pub subtype: String,
    /// The HTTP status of a failed API call.
    pub status: Option<u64>,
    /// The API's type for it: `overloaded_error`, ...
    pub kind: Option<String>,
    /// The CLI's own words for it.
    pub reason: String,
    /// It was the plan's usage limit: settled as the turn ended, or by the
    /// limit's word coming just after, and never changed by one later.
    pub limited: bool,
    /// When that limit resets, in Unix seconds, as it was said then.
    pub resets_at: Option<u64>,
}

impl Failure {
    /// The API said what went wrong, and it was not the limit: an
    /// overloaded API or an expired sign-in stays what it was whatever the
    /// usage says.
    fn other_cause(&self) -> bool {
        let kind = self.kind.as_deref().unwrap_or_default();
        matches!(self.status, Some(401 | 403 | 529))
            || kind == "authentication_error"
            || kind == "overloaded_error"
    }
}

/// Where the plan's usage stands, as the CLI last said.
#[derive(Clone, Debug, PartialEq)]
pub struct Usage {
    /// `allowed`, `allowed_warning`, `rejected`, ...
    pub status: String,
    /// How much of the limit is used, 0 to 1.
    pub utilization: Option<f64>,
    /// Which limit: `five_hour`, `seven_day`, ...
    pub kind: Option<String>,
    /// When it resets, in Unix seconds.
    pub resets_at: Option<u64>,
}

impl Usage {
    /// What it says still holds at `now`: the limit it is about has not
    /// reset since. One with no reset time said holds until another comes.
    fn current(&self, now: u64) -> bool {
        self.resets_at.is_none_or(|at| at > now)
    }

    /// The limit is reached, and has not reset since.
    fn rejected(&self, now: u64) -> bool {
        self.status == "rejected" && self.current(now)
    }
}

/// What the pane has to do about an event, beyond showing it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    None,
    /// Concat's tools are not there: stop the turn, and take no more
    /// messages in this conversation.
    ToolsMissing,
    /// The process ended.
    Exited(Option<i32>),
}

/// One conversation.
#[derive(Clone, Debug, Default)]
pub struct Chat {
    pub items: Vec<Item>,
    /// A turn is under way: from the message sent to the turn's end.
    pub running: bool,
    /// Whether Concat's tools are connected, as the latest turn's start
    /// said; `None` before the first turn.
    pub connected: Option<bool>,
    /// The model the CLI runs, by its full name, from the latest turn.
    pub model: Option<String>,
    /// The plan's usage, kept across conversations: it is the account's.
    pub usage: Option<Usage>,
    /// The reply being streamed into, by its place in `items`.
    reply: Option<usize>,
    /// The reply's latest block is finished: more text starts a paragraph.
    block_done: bool,
    /// Text the CLI wrote itself with nothing streamed before it - why an
    /// API call failed, mostly - held until the turn says whether it
    /// failed, so a failure is said once.
    unstreamed: Option<String>,
}

impl Chat {
    /// A new conversation: nothing in it but the usage the account had.
    pub fn clear(&mut self) {
        let usage = self.usage.take();
        *self = Chat {
            usage,
            ..Chat::default()
        };
    }

    /// The person's message, sent: a turn begins.
    pub fn send(&mut self, text: &str) {
        self.items.push(Item::User(text.trim().to_owned()));
        self.running = true;
        self.reply = None;
        self.block_done = false;
        self.unstreamed = None;
    }

    /// A line of the window's own.
    pub fn notice(&mut self, notice: Notice) {
        self.close_reply();
        self.items.push(Item::Notice(notice));
    }

    /// Folds one event in, as of now.
    pub fn apply(&mut self, event: Event) -> Effect {
        self.apply_at(event, unix_now())
    }

    /// Folds one event in; `now` is the time in Unix seconds, for whether
    /// a limit the CLI spoke of has reset since.
    pub fn apply_at(&mut self, event: Event, now: u64) -> Effect {
        match event {
            Event::Init {
                model,
                mcp_connected,
                ..
            } => {
                if !model.is_empty() {
                    self.model = Some(model);
                }
                self.connected = Some(mcp_connected);
                // The pane says it, once, as the problem in the way.
                if !mcp_connected {
                    return Effect::ToolsMissing;
                }
            }
            Event::TextDelta(text) => self.stream(&text),
            Event::AssistantText(text) => {
                // The model's own text streamed first: this is its block,
                // finished. Text with nothing streamed before it is the
                // CLI's.
                if self.reply.is_some() {
                    self.block_done = true;
                } else if !text.trim().is_empty() {
                    let held = self.unstreamed.get_or_insert_with(String::new);
                    if !held.is_empty() {
                        held.push_str("\n\n");
                    }
                    held.push_str(text.trim());
                }
            }
            Event::ToolUse { id, name, .. } => {
                self.close_reply();
                let known = self
                    .items
                    .iter()
                    .any(|item| matches!(item, Item::Activity(activity) if activity.id == id));
                if !known {
                    let tool = name.strip_prefix(TOOL_PREFIX).unwrap_or(&name).to_owned();
                    self.items.push(Item::Activity(Activity {
                        id,
                        tool,
                        step: Step::Running,
                        error: String::new(),
                        refused: false,
                    }));
                }
            }
            Event::ToolResult {
                tool_use_id,
                is_error,
                text,
                ..
            } => {
                if let Some(activity) = self.activity(&tool_use_id) {
                    if is_error {
                        activity.step = Step::Failed;
                        activity.error = short(&text);
                    } else {
                        activity.step = Step::Done;
                    }
                }
            }
            Event::PermissionDenied {
                tool_use_id,
                message,
                ..
            } => {
                if let Some(activity) = self.activity(&tool_use_id) {
                    activity.step = Step::Failed;
                    activity.error = short(&message);
                    activity.refused = true;
                }
            }
            Event::TurnFinished {
                subtype,
                is_error,
                result,
                api_error_status,
                api_error_type,
                terminal_reason,
                errors,
                ..
            } => {
                self.running = false;
                self.stop_activities();
                self.close_reply();
                let unstreamed = self.unstreamed.take();
                let stopped = terminal_reason
                    .as_deref()
                    .is_some_and(|reason| reason.starts_with("aborted"));
                if stopped {
                    // A turn stopped because the tools were missing was
                    // stopped by the window, which has said why.
                    if self.connected != Some(false) {
                        self.notice(Notice::Stopped);
                    }
                } else if is_error || subtype != "success" {
                    let reason = result
                        .filter(|text| !text.trim().is_empty())
                        .or(unstreamed)
                        .unwrap_or_else(|| errors.join("; "));
                    let mut failure = Failure {
                        subtype,
                        status: api_error_status,
                        kind: api_error_type,
                        reason,
                        limited: false,
                        resets_at: None,
                    };
                    // Settled now, from what is known now: a limit that
                    // has reset since it was said is no reason.
                    let rejected = self.usage.as_ref().filter(|usage| usage.rejected(now));
                    failure.limited = failure.status == Some(429)
                        || failure.kind.as_deref() == Some("rate_limit_error")
                        || (!failure.other_cause()
                            && (rejected.is_some() || mentions_limit(&failure.reason)));
                    if failure.limited {
                        failure.resets_at = rejected.and_then(|usage| usage.resets_at);
                    }
                    self.notice(Notice::TurnFailed(failure));
                } else if let Some(text) = unstreamed {
                    self.items.push(Item::Reply(text));
                }
            }
            Event::RateLimit {
                status,
                utilization,
                kind,
                resets_at,
            } => {
                let usage = Usage {
                    status,
                    utilization,
                    kind,
                    resets_at,
                };
                // The limit's word can come just after the turn it ended:
                // it explains the failure that is the conversation's last
                // line, and no other - not one of an earlier turn, and not
                // one the API already gave another cause for.
                if usage.rejected(now)
                    && !self.running
                    && let Some(Item::Notice(Notice::TurnFailed(failure))) = self.items.last_mut()
                    && !failure.limited
                    && !failure.other_cause()
                {
                    failure.limited = true;
                    failure.resets_at = usage.resets_at;
                }
                self.usage = Some(usage);
            }
            Event::Exited { code } => {
                self.running = false;
                self.stop_activities();
                self.close_reply();
                return Effect::Exited(code);
            }
            Event::ControlResponse { .. } | Event::Other => {}
        }
        Effect::None
    }

    /// The conversation as it is kept with the project: its last `most`
    /// entries, notices left out; empty when nothing was asked.
    pub fn saved(&self, most: usize) -> Vec<Saved> {
        if !self.asked() {
            return Vec::new();
        }
        let kept: Vec<Saved> = self
            .items
            .iter()
            .filter_map(|item| match item {
                Item::User(text) => Some(Saved::User { text: text.clone() }),
                Item::Reply(text) if !text.trim().is_empty() => {
                    Some(Saved::Reply { text: text.clone() })
                }
                Item::Activity(activity) => Some(Saved::Tool {
                    tool: activity.tool.clone(),
                    step: match activity.step {
                        Step::Done => "done",
                        Step::Failed => "failed",
                        Step::Running | Step::Stopped => "stopped",
                    }
                    .to_owned(),
                    error: activity.error.clone(),
                }),
                _ => None,
            })
            .collect();
        let skip = kept.len().saturating_sub(most);
        kept.into_iter().skip(skip).collect()
    }

    /// A kept conversation back on screen, in front of whatever is there,
    /// and a line under it saying it is from before.
    pub fn restore(&mut self, saved: Vec<Saved>) {
        if saved.is_empty() {
            return;
        }
        let mut items: Vec<Item> = saved
            .into_iter()
            .enumerate()
            .map(|(at, entry)| match entry {
                Saved::User { text } => Item::User(text),
                Saved::Reply { text } => Item::Reply(text),
                Saved::Tool { tool, step, error } => Item::Activity(Activity {
                    // Never a call id the CLI gives (`toolu_…`), so no
                    // answer of the new process lands on one of these.
                    id: format!("earlier-{at}"),
                    tool,
                    step: match step.as_str() {
                        "done" => Step::Done,
                        "failed" => Step::Failed,
                        _ => Step::Stopped,
                    },
                    error,
                    refused: false,
                }),
            })
            .collect();
        items.push(Item::Notice(Notice::Earlier));
        items.append(&mut self.items);
        self.items = items;
        self.close_reply();
    }

    /// The latest of the conversation as plain text, oldest first, for a
    /// new process to read: what was asked and answered and the tools
    /// used, from the end back until `budget` characters; `None` when
    /// nothing was asked.
    pub fn earlier(&self, budget: usize) -> Option<String> {
        let mut lines: Vec<String> = Vec::new();
        let mut used = 0;
        let mut tools: Vec<&str> = Vec::new();
        let flush = |tools: &mut Vec<&str>, lines: &mut Vec<String>| {
            if !tools.is_empty() {
                tools.reverse();
                lines.push(format!("[tools used: {}]", tools.join(", ")));
                tools.clear();
            }
        };
        for item in self.items.iter().rev() {
            let line = match item {
                Item::User(text) => format!("User: {}", clipped(text.trim())),
                Item::Reply(text) if !text.trim().is_empty() => {
                    format!("Assistant: {}", clipped(plain(text).trim()))
                }
                Item::Activity(activity) => {
                    tools.push(&activity.tool);
                    continue;
                }
                _ => continue,
            };
            flush(&mut tools, &mut lines);
            let length = line.chars().count();
            if used + length > budget && !lines.is_empty() {
                break;
            }
            used += length;
            lines.push(line);
        }
        flush(&mut tools, &mut lines);
        if !lines.iter().any(|line| line.starts_with("User: ")) {
            return None;
        }
        lines.reverse();
        Some(lines.join("\n\n"))
    }

    /// Whether the person has asked anything in this conversation: until
    /// then the pane still shows its invitation, whatever notice is there.
    pub fn asked(&self) -> bool {
        self.items.iter().any(|item| matches!(item, Item::User(_)))
    }

    /// The whole reply so far, the text of every reply joined: what a test
    /// or the smoke run reads back.
    pub fn replies(&self) -> String {
        self.items
            .iter()
            .filter_map(|item| match item {
                Item::Reply(text) => Some(plain(text)),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    /// Streamed text, onto the reply under way or as a new one.
    fn stream(&mut self, text: &str) {
        if let Some(Item::Reply(reply)) = self.reply.and_then(|at| self.items.get_mut(at)) {
            if self.block_done && !text.is_empty() {
                reply.push_str("\n\n");
                self.block_done = false;
            }
            reply.push_str(text);
            return;
        }
        let text = text.trim_start();
        if text.is_empty() {
            return;
        }
        self.items.push(Item::Reply(text.to_owned()));
        self.reply = Some(self.items.len() - 1);
        self.block_done = false;
    }

    /// The reply under way is over: what comes next is a row of its own.
    fn close_reply(&mut self) {
        self.reply = None;
        self.block_done = false;
    }

    fn activity(&mut self, id: &str) -> Option<&mut Activity> {
        self.items.iter_mut().rev().find_map(|item| match item {
            Item::Activity(activity) if activity.id == id => Some(activity),
            _ => None,
        })
    }

    /// Every call still waiting for its answer will not get one.
    fn stop_activities(&mut self) {
        for item in &mut self.items {
            if let Item::Activity(activity) = item
                && activity.step == Step::Running
            {
                activity.step = Step::Stopped;
            }
        }
    }

    /// The list as it reads now; `now` is the time in Unix seconds, for
    /// when a limit resets.
    pub fn rows(&self, now: u64) -> Vec<Row> {
        self.items
            .iter()
            .map(|item| match item {
                Item::User(text) => Row::new(RowKind::User, text.clone()),
                Item::Reply(text) => Row::new(RowKind::Reply, plain(text)),
                Item::Activity(activity) => Row {
                    step: activity.step,
                    detail: failed_label(activity),
                    tip: activity.error.clone(),
                    ..Row::new(RowKind::Activity, tool_label(&activity.tool))
                },
                Item::Notice(notice) => notice_row(notice, now),
            })
            .collect()
    }

    /// What the status line warns of the plan's usage, if anything.
    pub fn usage_warning(&self, now: u64) -> Option<String> {
        // Of a limit that has reset since: what it said is over.
        let usage = self.usage.as_ref().filter(|usage| usage.current(now))?;
        let limit = limit_name(usage.kind.as_deref());
        let said = if usage.status == "rejected" {
            tf("assistant.limitReachedShort", &[&limit])
        } else if usage.status == "allowed_warning" || usage.utilization.is_some_and(|u| u >= 0.8) {
            match usage.utilization {
                Some(used) => tf(
                    "assistant.limitUsed",
                    &[&((used * 100.0).round().clamp(0.0, 100.0) as u32), &limit],
                ),
                None => tf("assistant.limitNear", &[&limit]),
            }
        } else {
            return None;
        };
        Some(match resets_in(usage.resets_at, now) {
            Some(when) => format!("{said} · {}", tf("assistant.resetsIn", &[&when])),
            None => said,
        })
    }
}

/// What a row is, for the pane to draw it as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    User,
    Reply,
    Activity,
    Notice,
}

/// How a notice reads: news, or something that went wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Info,
    Error,
}

/// One row of the list, in words.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub kind: RowKind,
    pub text: String,
    /// A second line: that a tool failed, what to do about a notice.
    pub detail: String,
    /// Why a tool failed, in its own words, shown on a hover of `detail`.
    pub tip: String,
    pub step: Step,
    pub tone: Tone,
}

impl Row {
    fn new(kind: RowKind, text: String) -> Row {
        Row {
            kind,
            text,
            detail: String::new(),
            tip: String::new(),
            step: Step::Done,
            tone: Tone::Info,
        }
    }
}

fn notice_row(notice: &Notice, now: u64) -> Row {
    let row = |text: String, detail: String, tone: Tone| Row {
        detail,
        tone,
        ..Row::new(RowKind::Notice, text)
    };
    match notice {
        Notice::Stopped => row(t("assistant.stopped"), String::new(), Tone::Info),
        Notice::TurnFailed(failure) => {
            let (text, detail) = failure_text(failure, now);
            row(text, detail, Tone::Error)
        }
        Notice::NewProject(name) => row(
            tf("assistant.newProject", &[name]),
            String::new(),
            Tone::Info,
        ),
        Notice::NotSent(why) => row(
            t("assistant.notSent"),
            short(&crate::messages::localize(why)),
            Tone::Error,
        ),
        Notice::ModelChanged(name) => row(
            tf("assistant.modelChanged", &[name]),
            String::new(),
            Tone::Info,
        ),
        Notice::Earlier => row(t("assistant.earlier"), String::new(), Tone::Info),
    }
}

/// How much of one message [`Chat::earlier`] keeps: a long answer is not
/// the whole of what a new process is told.
const EARLIER_LINE_CHARS: usize = 3000;

/// `text` cut to [`EARLIER_LINE_CHARS`], marked where it was cut.
fn clipped(text: &str) -> String {
    if text.chars().count() <= EARLIER_LINE_CHARS {
        return text.to_owned();
    }
    let mut kept: String = text.chars().take(EARLIER_LINE_CHARS).collect();
    kept.push('…');
    kept
}

/// A failed turn in the person's words, and a second line under it.
fn failure_text(failure: &Failure, now: u64) -> (String, String) {
    let kind = failure.kind.as_deref().unwrap_or_default();
    if failure.limited {
        let when = resets_in(failure.resets_at, now)
            .map(|when| tf("assistant.planLimitResets", &[&when]))
            .unwrap_or_default();
        return (t("assistant.planLimitReached"), when);
    }
    if matches!(failure.status, Some(401 | 403)) || kind == "authentication_error" {
        return (t("assistant.signInExpired"), String::new());
    }
    if failure.status == Some(529) || kind == "overloaded_error" {
        return (t("assistant.overloaded"), String::new());
    }
    let reason = if failure.reason.trim().is_empty() {
        failure.subtype.clone()
    } else {
        failure.reason.clone()
    };
    (t("assistant.turnFailed"), short(&reason))
}

/// Whether the CLI's words for a failure are about the plan's limit.
fn mentions_limit(reason: &str) -> bool {
    let reason = reason.to_lowercase();
    [
        "usage limit",
        "limit reached",
        "hit your limit",
        "rate limit",
    ]
    .iter()
    .any(|words| reason.contains(words))
}

/// A limit by its length, as the status line names it.
fn limit_name(kind: Option<&str>) -> String {
    match kind {
        Some("five_hour") => t("assistant.limitFiveHour"),
        Some(kind) if kind.starts_with("seven_day") => t("assistant.limitWeekly"),
        _ => t("assistant.limitPlan"),
    }
}

/// How long until `at`, in words; `None` when it is not said or has
/// passed. Relative, so no time zone is needed to say it right.
fn resets_in(at: Option<u64>, now: u64) -> Option<String> {
    let left = at?.checked_sub(now).filter(|left| *left > 0)?;
    if left >= 86_400 {
        let hours = (left + 1_800) / 3_600;
        Some(tf("assistant.daysHours", &[&(hours / 24), &(hours % 24)]))
    } else {
        Some(crate::format::span(left as f64))
    }
}

/// The first lines of `text`, up to [`DETAIL_CHARS`].
fn short(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() <= DETAIL_CHARS {
        return text.to_owned();
    }
    let cut: String = text.chars().take(DETAIL_CHARS).collect();
    format!("{}…", cut.trim_end())
}

/// What a tool is doing, in the person's words: the tools an edit is made
/// of by name, and any other by its own.
pub fn tool_label(tool: &str) -> String {
    match tool {
        "clips_split" => t("assistant.toolSplit"),
        "clip_cut_silences" => t("assistant.toolCutSilences"),
        "clip_auto_duck" => t("duck.tool"),
        "clip_reframe" => t("reframe.tool"),
        "clip_trim" => t("assistant.toolTrim"),
        "clips_move" => t("assistant.toolMove"),
        "clips_remove" => t("assistant.toolRemove"),
        "clip_add" => t("assistant.toolAddClip"),
        "clips_add_sequence" => t("assistant.toolAddClips"),
        "clip_update" => t("assistant.toolUpdateClip"),
        "clip_transform" => t("assistant.toolTransform"),
        "clip_speed" => t("assistant.toolSpeed"),
        "clip_stabilize" => t("assistant.toolStabilize"),
        "clip_masks" => t("assistant.toolMask"),
        "clip_frame" | "preview_frame" => t("assistant.toolPreview"),
        "title_add" => t("assistant.toolTitle"),
        "captions_add" | "captions_place" => t("assistant.toolCaptions"),
        "captions_transcribe" => t("assistant.toolTranscribe"),
        "captions_cancel" => t("assistant.toolTranscribeCancel"),
        // The window's own words for the same two readings.
        "titles_read_aloud" => t("readAloud.menu"),
        "voiceover_add" => t("speech.generateSpeech"),
        "keyframe_set" => t("assistant.toolKeyframe"),
        "keyframe_clear" => t("assistant.toolKeyframeClear"),
        "clip_animate" => t("animation.animating"),
        "effect_layer_add" => t("assistant.toolEffect"),
        "effect_key_set" => t("assistant.toolEffectKey"),
        "effects_list" => t("assistant.toolEffects"),
        "sounds_list" => t("assistant.toolSounds"),
        "sound_add" => t("assistant.toolSoundAdd"),
        "timeline_read" => t("assistant.toolReadTimeline"),
        "timeline_background" => t("assistant.toolBackground"),
        "track_add" => t("assistant.toolTrack"),
        "media_import" => t("assistant.toolImport"),
        "media_probe" => t("assistant.toolProbe"),
        "project_get" | "project_open" => t("assistant.toolReadProject"),
        "project_save" => t("assistant.toolSave"),
        "project_set_video" => t("assistant.toolVideo"),
        "edit_undo" => t("assistant.toolUndo"),
        "edit_redo" => t("assistant.toolRedo"),
        "edit_apply" => t("assistant.toolEdit"),
        "export_start" => t("assistant.toolExport"),
        "export_status" | "export_wait" => t("assistant.toolExportWait"),
        "export_cancel" => t("assistant.toolExportCancel"),
        "concat_version" => t("assistant.toolVersion"),
        other => tf("assistant.usingTool", &[&other]),
    }
}

/// The second line of a tool that failed, in the person's words: the
/// tool's own words for why are the row's tip, and in English.
fn failed_label(activity: &Activity) -> String {
    if activity.step != Step::Failed {
        return String::new();
    }
    if activity.refused {
        t("assistant.toolRefused")
    } else if activity.tool == "edit_undo" {
        t("assistant.toolUndoFailed")
    } else {
        t("assistant.toolFailed")
    }
}

/// The time now, in Unix seconds.
fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// Light markdown, read as plain text: the bold marks and code ticks
/// dropped, a heading's hashes and a code fence's line taken out, a list's
/// dash a bullet. The pane draws one face; the marks would only be noise.
pub fn plain(text: &str) -> String {
    let mut lines = Vec::new();
    let mut fenced = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            lines.push(line.to_owned());
            continue;
        }
        let indent = &line[..line.len() - trimmed.len()];
        let hashes = trimmed.chars().take_while(|c| *c == '#').count();
        let line = if (1..=6).contains(&hashes) && trimmed[hashes..].starts_with(' ') {
            trimmed[hashes + 1..].to_owned()
        } else if let Some(item) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            format!("{indent}• {item}")
        } else {
            line.to_owned()
        };
        lines.push(unbold(&line).replace('`', ""));
    }
    lines.join("\n").trim().to_owned()
}

/// `line` with the `**` taken off each pair that wraps words -
/// `**Xong.**` - and every other left as written: `2**3`, a lone `**`.
fn unbold(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(open) = rest.find("**") {
        let after = &rest[open + 2..];
        // An opening pair is followed by a word, and its closing pair,
        // later on the line, comes straight after one.
        let close = after
            .chars()
            .next()
            .filter(|c| !c.is_whitespace())
            .and_then(|_| {
                after
                    .match_indices("**")
                    .map(|(at, _)| at)
                    .find(|&at| at > 0 && !after[..at].ends_with(char::is_whitespace))
            });
        match close {
            Some(close) => {
                out.push_str(&rest[..open]);
                out.push_str(&after[..close]);
                rest = &after[close + 2..];
            }
            None => {
                out.push_str(&rest[..open + 2]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    /// A conversation of one question, two tools and an answer, then a
    /// notice of the window's.
    fn kept_chat() -> Chat {
        let mut chat = Chat::default();
        chat.send("Cắt khoảng lặng giúp anh");
        chat.items.push(Item::Activity(Activity {
            id: "toolu_1".into(),
            tool: "timeline_read".into(),
            step: Step::Done,
            error: String::new(),
            refused: false,
        }));
        chat.items.push(Item::Activity(Activity {
            id: "toolu_2".into(),
            tool: "clip_cut_silences".into(),
            step: Step::Failed,
            error: "busy".into(),
            refused: false,
        }));
        chat.items.push(Item::Reply("Em đã **cắt** xong.".into()));
        chat.running = false;
        chat.notice(Notice::Stopped);
        chat
    }

    /// What a project keeps is the question, the tools and the answer -
    /// never the window's notices - and it comes back on screen as it was,
    /// in front of what is there, under a line saying it is from before;
    /// a conversation in which nothing was asked keeps nothing.
    #[test]
    fn a_kept_conversation_comes_back_as_it_was() {
        assert!(Chat::default().saved(10).is_empty());
        let chat = kept_chat();
        let saved = chat.saved(400);
        assert_eq!(saved.len(), 4, "{saved:?}");
        assert_eq!(
            saved[0],
            Saved::User {
                text: "Cắt khoảng lặng giúp anh".into()
            }
        );
        assert!(
            matches!(&saved[2], Saved::Tool { step, error, .. } if step == "failed" && error == "busy")
        );
        assert_eq!(chat.saved(2).len(), 2, "the latest kept");
        let json = serde_json::to_string(&saved).unwrap();
        let read: Vec<Saved> = serde_json::from_str(&json).unwrap();
        assert_eq!(read, saved);

        let mut again = Chat::default();
        again.notice(Notice::NewProject("Mắt".into()));
        again.restore(read);
        assert!(again.asked());
        assert_eq!(again.items.len(), 6);
        assert_eq!(again.items[4], Item::Notice(Notice::Earlier));
        assert_eq!(
            again.items[5],
            Item::Notice(Notice::NewProject("Mắt".into()))
        );
        assert_eq!(again.saved(400), saved, "kept again unchanged");
        // A tool of the new process never answers one from before.
        assert!(again.items.iter().all(
            |item| !matches!(item, Item::Activity(activity) if activity.id.starts_with("toolu_"))
        ));
    }

    /// What a new process is told: oldest first, the tools used between
    /// the question and the answer, the answer's markdown gone; from the
    /// end back until the budget, the latest message always in.
    #[test]
    fn the_latest_of_a_conversation_is_told_in_order() {
        assert_eq!(Chat::default().earlier(1000), None);
        let mut chat = kept_chat();
        let told = chat.earlier(10_000).expect("something asked");
        assert_eq!(
            told,
            "User: Cắt khoảng lặng giúp anh\n\n\
             [tools used: timeline_read, clip_cut_silences]\n\n\
             Assistant: Em đã cắt xong."
        );
        chat.send("Thêm nhạc nền");
        let latest = chat.earlier(20).expect("the latest");
        assert_eq!(latest, "User: Thêm nhạc nền");
    }

    /// The CLI's recorded lines (concat-assistant's fixtures), read as the
    /// session reads them: every event in order, `Other` left out.
    fn fixture(name: &str) -> Vec<Event> {
        let path = fixtures().join(name);
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        text.lines()
            .filter(|line| !line.trim().is_empty())
            .flat_map(|line| concat_assistant::parse_line(line).expect("a fixture line parses"))
            .filter(|event| !matches!(event, Event::Other))
            .collect()
    }

    fn fixtures() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../concat-assistant/tests/fixtures")
    }

    /// `events` folded into a chat that sent `asked` first, up to and
    /// including the first turn's end; what is left is returned.
    fn turn(chat: &mut Chat, asked: &str, events: &mut Vec<Event>) -> Vec<Effect> {
        chat.send(asked);
        assert!(chat.running);
        let mut effects = Vec::new();
        while !events.is_empty() {
            let event = events.remove(0);
            let end = matches!(event, Event::TurnFinished { .. });
            let effect = chat.apply(event);
            if effect != Effect::None {
                effects.push(effect);
            }
            if end {
                break;
            }
        }
        effects
    }

    fn activities(chat: &Chat) -> Vec<(String, Step)> {
        chat.items
            .iter()
            .filter_map(|item| match item {
                Item::Activity(activity) => Some((activity.tool.clone(), activity.step)),
                _ => None,
            })
            .collect()
    }

    fn notices(chat: &Chat) -> Vec<Notice> {
        chat.items
            .iter()
            .filter_map(|item| match item {
                Item::Notice(notice) => Some(notice.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_turn_with_a_tool_reads_as_asked_used_and_answered() {
        let mut events = fixture("multi-turn.jsonl");
        let mut chat = Chat::default();
        let effects = turn(&mut chat, "Phiên bản Concat là gì?", &mut events);
        assert!(effects.is_empty(), "{effects:?}");
        assert!(!chat.running, "the turn is over");
        assert_eq!(chat.connected, Some(true));
        assert_eq!(chat.model.as_deref(), Some("claude-haiku-5-5"));
        assert_eq!(
            activities(&chat),
            vec![("concat_version".to_owned(), Step::Done)]
        );
        // Asked, the tool, then the answer: in the order it happened.
        assert!(matches!(&chat.items[0], Item::User(text) if text == "Phiên bản Concat là gì?"));
        assert!(matches!(&chat.items[1], Item::Activity(_)));
        let Item::Reply(reply) = &chat.items[2] else {
            panic!("the answer after the tool: {:?}", chat.items);
        };
        // Every delta, and the finished block not added again.
        assert_eq!(
            reply,
            "Concat đang chạy phiên bản **0.2.8** (API phiên bản 0.2). Máy chủ MCP đang ở chế độ headless, và các khả năng hiện có là `events` và `mcp`."
        );
        assert_eq!(chat.items.len(), 3);
        // The marks go when it is read.
        assert_eq!(
            chat.replies(),
            "Concat đang chạy phiên bản 0.2.8 (API phiên bản 0.2). Máy chủ MCP đang ở chế độ headless, và các khả năng hiện có là events và mcp."
        );

        // The second turn: a reply of its own, the first left as it was.
        let effects = turn(&mut chat, "Còn bây giờ?", &mut events);
        assert!(effects.is_empty());
        assert!(events.is_empty(), "the fixture is two turns");
        assert!(
            matches!(chat.items.last(), Some(Item::Reply(text)) if text == "Phiên bản Concat hiện tại là 0.2.8.")
        );
        assert_eq!(chat.items.len(), 5);
        assert!(notices(&chat).is_empty());
    }

    #[test]
    fn the_usage_warning_comes_from_the_rate_limit_event() {
        let mut events = fixture("multi-turn.jsonl");
        let mut chat = Chat::default();
        turn(&mut chat, "?", &mut events);
        let usage = chat
            .usage
            .clone()
            .expect("the fixture says where usage stands");
        assert_eq!(usage.status, "allowed_warning");
        assert_eq!(usage.kind.as_deref(), Some("seven_day"));
        let now = usage.resets_at.unwrap() - 2 * 86_400 - 3 * 3_600;
        let warning = chat.usage_warning(now).expect("allowed_warning warns");
        assert!(warning.contains("69"), "{warning}");
        // Below the warning line and allowed, nothing is said.
        chat.usage = Some(Usage {
            status: "allowed".to_owned(),
            utilization: Some(0.5),
            ..usage.clone()
        });
        assert_eq!(chat.usage_warning(now), None);
        // At 80% it warns whatever the status.
        chat.usage = Some(Usage {
            status: "allowed".to_owned(),
            utilization: Some(0.8),
            ..usage
        });
        assert!(chat.usage_warning(now).is_some());
        // A new conversation keeps it: the limit is the account's.
        chat.clear();
        assert!(chat.items.is_empty());
        assert!(chat.usage.is_some());
    }

    #[test]
    fn a_failed_call_is_marked_with_why_and_the_turn_still_answers() {
        let mut events = fixture("tool-error.jsonl");
        let mut chat = Chat::default();
        turn(&mut chat, "Mở /tmp/khong-co", &mut events);
        assert_eq!(
            activities(&chat),
            vec![
                ("project_open".to_owned(), Step::Failed),
                ("timeline_read".to_owned(), Step::Failed),
            ]
        );
        let errors: Vec<String> = chat
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Activity(activity) => Some(activity.error.clone()),
                _ => None,
            })
            .collect();
        assert!(errors[0].contains("No such file"), "{errors:?}");
        assert!(errors[1].contains("is not open"), "{errors:?}");
        assert!(
            !errors[1].contains("(code:"),
            "the code is the parser's, not the person's: {errors:?}"
        );
        assert!(chat.replies().starts_with("Lỗi: không mở được"));
        assert!(notices(&chat).is_empty(), "the turn itself succeeded");
    }

    #[test]
    fn a_tool_refused_by_the_cli_is_a_failed_row() {
        let mut events = fixture("prompt-tool-denied.jsonl");
        let mut chat = Chat::default();
        turn(&mut chat, "?", &mut events);
        assert_eq!(
            activities(&chat),
            vec![("concat_version".to_owned(), Step::Failed)]
        );
    }

    #[test]
    fn a_preview_frame_is_a_tool_row_and_the_picture_stays_out_of_the_text() {
        let mut events = fixture("image.jsonl");
        let mut chat = Chat::default();
        turn(
            &mut chat,
            "Mở dự án và xem khung hình ở giây 1",
            &mut events,
        );
        assert_eq!(
            activities(&chat),
            vec![
                ("project_open".to_owned(), Step::Done),
                ("preview_frame".to_owned(), Step::Done),
            ]
        );
        let reply = chat.replies();
        assert!(reply.starts_with("Khung hình ở giây 1"), "{reply}");
        assert!(reply.contains("\n\nProject probe đã được mở"), "{reply}");
        assert!(!reply.contains("iVBOR"), "no base64 in the words");
    }

    #[test]
    fn a_stopped_turn_says_so_and_the_next_one_still_runs() {
        let mut events = fixture("interrupt-control.jsonl");
        let mut chat = Chat::default();
        turn(&mut chat, "50 ý tưởng video", &mut events);
        assert!(!chat.running);
        assert_eq!(notices(&chat), vec![Notice::Stopped]);
        assert!(chat.replies().starts_with("Dưới đây là 50 ý tưởng video:"));
        turn(&mut chat, "Trả lời OK", &mut events);
        assert!(matches!(chat.items.last(), Some(Item::Reply(text)) if text == "OK"));
        assert_eq!(notices(&chat), vec![Notice::Stopped], "only the one");
    }

    #[test]
    fn missing_tools_are_asked_to_be_acted_on_and_said_by_the_pane_alone() {
        let mut events = fixture("no-mcp.jsonl");
        let mut chat = Chat::default();
        let effects = turn(&mut chat, "?", &mut events);
        assert_eq!(effects, vec![Effect::ToolsMissing]);
        assert_eq!(chat.connected, Some(false));
        // The pane's problem card says it; a row would say it twice.
        assert!(notices(&chat).is_empty(), "{:?}", notices(&chat));
        let again = chat.apply(Event::Init {
            session_id: "s".to_owned(),
            model: "claude-haiku-5-5".to_owned(),
            mcp_connected: false,
            tools: Vec::new(),
        });
        assert_eq!(again, Effect::ToolsMissing);
        assert!(notices(&chat).is_empty());
    }

    #[test]
    fn a_failed_api_call_is_one_notice_with_the_cli_s_reason() {
        let mut events = fixture("api-error-404.jsonl");
        let mut chat = Chat::default();
        turn(&mut chat, "?", &mut events);
        assert!(chat.replies().is_empty(), "the reason is not also a reply");
        // Recorded with no MCP server at all: the missing tools are the
        // pane's to say; the failure is said once.
        let notices = notices(&chat);
        assert_eq!(notices.len(), 1, "{notices:?}");
        let Notice::TurnFailed(failure) = &notices[0] else {
            panic!("{notices:?}");
        };
        assert_eq!(failure.status, Some(404));
        assert!(!failure.limited);
        assert!(failure.reason.contains("claude-khong-ton-tai"));
        let rows = chat.rows(0);
        let row = rows.last().unwrap();
        assert_eq!((row.kind, row.tone), (RowKind::Notice, Tone::Error));
        assert!(row.detail.contains("claude-khong-ton-tai"), "{row:?}");
    }

    /// A turn that ended in an API error of `status` and `kind`, saying
    /// `result`.
    fn failed(status: Option<u64>, kind: Option<&str>, result: &str) -> Event {
        Event::TurnFinished {
            subtype: "success".to_owned(),
            is_error: true,
            result: Some(result.to_owned()),
            api_error_status: status,
            api_error_type: kind.map(str::to_owned),
            api_error_code: None,
            num_turns: 1,
            duration_api_ms: 0,
            session_id: "s".to_owned(),
            terminal_reason: Some("api_error".to_owned()),
            errors: Vec::new(),
        }
    }

    /// The CLI's word that the five-hour limit is reached, resetting at
    /// `resets_at`.
    fn rejected(resets_at: u64) -> Event {
        Event::RateLimit {
            status: "rejected".to_owned(),
            utilization: Some(1.0),
            kind: Some("five_hour".to_owned()),
            resets_at: Some(resets_at),
        }
    }

    fn last_failure(chat: &Chat) -> Failure {
        match chat.items.last() {
            Some(Item::Notice(Notice::TurnFailed(failure))) => failure.clone(),
            other => panic!("the last line is not a failure: {other:?}"),
        }
    }

    #[test]
    fn the_plan_s_limit_is_said_as_such_with_when_it_resets() {
        // The rows are compared with the words: no other test's language.
        let _language = crate::i18n::language_lock();
        let mut chat = Chat::default();
        chat.send("?");
        chat.apply_at(rejected(10_000 + 2 * 3_600), 10_000);
        chat.apply_at(
            failed(
                Some(429),
                Some("rate_limit_error"),
                "Claude AI usage limit reached",
            ),
            10_000,
        );
        let rows = chat.rows(10_000);
        let row = rows.last().unwrap();
        assert_eq!(row.text, t("assistant.planLimitReached"));
        assert_eq!(
            row.detail,
            tf(
                "assistant.planLimitResets",
                &[&crate::format::span(7_200.0)]
            )
        );
        assert!(chat.usage_warning(10_000).is_some());
        // Once the limit has reset, the status line drops it, and the row
        // no longer says when.
        let later = 10_000 + 2 * 3_600;
        assert_eq!(chat.usage_warning(later), None);
        let rows = chat.rows(later);
        assert_eq!(rows.last().unwrap().text, t("assistant.planLimitReached"));
        assert_eq!(rows.last().unwrap().detail, "");
    }

    #[test]
    fn an_overloaded_api_stays_overloaded_when_the_limit_s_word_comes_after() {
        let _language = crate::i18n::language_lock();
        let mut chat = Chat::default();
        chat.send("?");
        chat.apply_at(
            failed(Some(529), Some("overloaded_error"), "Overloaded"),
            10_000,
        );
        chat.apply_at(rejected(20_000), 10_000);
        assert!(!last_failure(&chat).limited);
        let rows = chat.rows(10_000);
        assert_eq!(rows.last().unwrap().text, t("assistant.overloaded"));
        // Nor is a 529 a limit when the limit was already said to be
        // reached as it failed.
        chat.send("?");
        chat.apply_at(
            failed(Some(529), Some("overloaded_error"), "Overloaded"),
            10_000,
        );
        assert!(!last_failure(&chat).limited);
    }

    #[test]
    fn a_late_word_of_the_limit_explains_the_last_failure_and_no_other() {
        let mut chat = Chat::default();
        chat.send("?");
        chat.apply_at(failed(None, None, "Request failed"), 10_000);
        chat.send("?");
        chat.apply_at(failed(None, None, "Request failed"), 10_000);
        chat.apply_at(rejected(20_000), 10_000);
        let failures: Vec<(bool, Option<u64>)> = notices(&chat)
            .into_iter()
            .filter_map(|notice| match notice {
                Notice::TurnFailed(failure) => Some((failure.limited, failure.resets_at)),
                _ => None,
            })
            .collect();
        assert_eq!(failures, vec![(false, None), (true, Some(20_000))]);
        // Nor once the person has asked again: it is the new turn's.
        let mut chat = Chat::default();
        chat.send("?");
        chat.apply_at(failed(None, None, "Request failed"), 10_000);
        chat.send("again");
        chat.apply_at(rejected(20_000), 10_000);
        let Some(Notice::TurnFailed(failure)) = notices(&chat).pop() else {
            panic!("{:?}", chat.items);
        };
        assert!(!failure.limited);
    }

    #[test]
    fn a_limit_that_has_reset_is_no_reason_and_no_warning() {
        let mut chat = Chat::default();
        chat.send("?");
        // Reached, and reset at 9 000: kept across conversations, it says
        // nothing at 10 000.
        chat.apply_at(rejected(9_000), 8_000);
        chat.clear();
        assert!(chat.usage.is_some(), "the usage is the account's");
        assert_eq!(chat.usage_warning(10_000), None);
        chat.send("?");
        chat.apply_at(failed(None, None, "Request failed"), 10_000);
        assert!(!last_failure(&chat).limited);
        // A late word of a limit that has already reset changes nothing.
        chat.apply_at(rejected(9_500), 10_000);
        assert!(!last_failure(&chat).limited);
    }

    #[test]
    fn an_exit_mid_turn_ends_the_turn_and_its_calls() {
        let mut chat = Chat::default();
        chat.send("?");
        chat.apply(Event::ToolUse {
            id: "t1".to_owned(),
            name: "mcp__pao__timeline_read".to_owned(),
            input: serde_json::Value::Null,
        });
        // The same call on a second line of one message is one row.
        chat.apply(Event::ToolUse {
            id: "t1".to_owned(),
            name: "mcp__pao__timeline_read".to_owned(),
            input: serde_json::Value::Null,
        });
        assert_eq!(
            chat.apply(Event::Exited { code: Some(1) }),
            Effect::Exited(Some(1))
        );
        assert!(!chat.running);
        assert_eq!(
            activities(&chat),
            vec![("timeline_read".to_owned(), Step::Stopped)]
        );
    }

    #[test]
    fn every_tool_has_words_and_an_unknown_one_is_named() {
        let tools = [
            "clips_split",
            "clip_trim",
            "clips_move",
            "clips_remove",
            "title_add",
            "captions_add",
            "captions_transcribe",
            "captions_cancel",
            "captions_place",
            "titles_read_aloud",
            "voiceover_add",
            "keyframe_set",
            "clip_animate",
            "effect_layer_add",
            "sounds_list",
            "sound_add",
            "preview_frame",
            "export_start",
            "timeline_read",
            "edit_undo",
        ];
        for tool in tools {
            let label = tool_label(tool);
            assert!(
                !label.is_empty() && !label.contains(tool),
                "{tool}: {label}"
            );
        }
        assert!(tool_label("template_list").contains("template_list"));
    }

    #[test]
    fn markdown_reads_as_plain_text() {
        assert_eq!(
            plain("**Xong.** Đã tách `clip 1`."),
            "Xong. Đã tách clip 1."
        );
        assert_eq!(
            plain("## Kết quả\n- một\n  * hai\n```\nlet x = 1;\n```"),
            "Kết quả\n• một\n  • hai\nlet x = 1;"
        );
        assert_eq!(plain("  \n3 * 4 = 12\n"), "3 * 4 = 12");
        // Only a pair around words is bold.
        assert_eq!(plain("2**3 = 8"), "2**3 = 8");
        assert_eq!(plain("a ** b, **c**"), "a ** b, c");
        assert_eq!(plain("**một** và **hai**"), "một và hai");
        assert_eq!(plain("** không **"), "** không **");
        assert_eq!(plain("**"), "**");
    }

    #[test]
    fn a_failed_tool_says_so_in_words_and_keeps_its_own_for_the_tip() {
        let _language = crate::i18n::language_lock();
        let mut chat = Chat::default();
        chat.send("?");
        for (id, name) in [("u", "edit_undo"), ("s", "clips_split"), ("p", "clip_trim")] {
            chat.apply(Event::ToolUse {
                id: id.to_owned(),
                name: format!("mcp__pao__{name}"),
                input: serde_json::Value::Null,
            });
        }
        for id in ["u", "s"] {
            chat.apply(Event::ToolResult {
                tool_use_id: id.to_owned(),
                is_error: true,
                text: "Nothing was undone: the newest step".to_owned(),
                has_image: false,
                error_code: None,
            });
        }
        chat.apply(Event::PermissionDenied {
            tool_name: "mcp__pao__clip_trim".to_owned(),
            tool_use_id: "p".to_owned(),
            message: "denied".to_owned(),
        });
        let rows = chat.rows(0);
        let tools: Vec<(String, String)> = rows[1..]
            .iter()
            .map(|row| (row.detail.clone(), row.tip.clone()))
            .collect();
        assert_eq!(
            tools,
            vec![
                (
                    t("assistant.toolUndoFailed"),
                    "Nothing was undone: the newest step".to_owned()
                ),
                (
                    t("assistant.toolFailed"),
                    "Nothing was undone: the newest step".to_owned()
                ),
                (t("assistant.toolRefused"), "denied".to_owned()),
            ]
        );
    }

    #[test]
    fn a_text_block_after_another_starts_a_paragraph() {
        let mut chat = Chat::default();
        chat.send("?");
        chat.apply(Event::TextDelta("Một.".to_owned()));
        chat.apply(Event::AssistantText("Một.".to_owned()));
        chat.apply(Event::TextDelta("Hai.".to_owned()));
        assert_eq!(chat.replies(), "Một.\n\nHai.");
    }
}
