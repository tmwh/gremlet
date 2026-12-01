//! The app-server's notifications and requests as contract events (architecture sections 3.3
//! and 11.1). The lead is one thread; each subagent is a thread of its own whose items arrive on
//! the same connection, named by the lead's `subAgentActivity` items. The role a subagent was
//! spawned as is only in its rollout file (spike workaround W2), and the brief the lead gave it
//! is not readable at all (D38). A resumed lead may message a subagent it spawned in an earlier
//! run instead of spawning a new one (`interacted`); that is the subagent's start in this run.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use gremlet_harness::{
    AdapterOutput, AgentRef, Brief, CompactionTrigger, ContextRestore, Delta, DeltaKind, EndReason,
    EndReport, Event, EventKind, InputSource, LimitWindow, NoticeLevel, PermissionId,
    PermissionRequest, RestoreVia, ToolOrigin, ToolStatus, Usage, UsageTotals,
};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::session::child_role;

/// How a server request is answered, by kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Answer {
    Decision,
    Permissions,
    Elicitation,
    Legacy,
}

/// State the session and the mapper share.
#[derive(Debug, Default)]
pub(crate) struct Shared {
    pub(crate) lead: String,
    pub(crate) active_turn: Option<String>,
    pub(crate) permissions: HashMap<String, (Value, Answer)>,
    /// Steer texts sent and not yet seen as a user message.
    pub(crate) steers: Vec<String>,
    /// The message to start a new turn with once the interrupted one has ended.
    pub(crate) after_interrupt: Option<String>,
    /// `thread/compact/start` was sent and its compaction has not arrived yet.
    pub(crate) compact_requested: bool,
}

/// The standing context to steer to the lead after a compaction, and the event that reports it
/// once the steer is accepted (D69).
pub(crate) struct Redelivery {
    pub(crate) steer: Value,
    pub(crate) restored: Event,
}

pub(crate) fn lock(shared: &Mutex<Shared>) -> std::sync::MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Debug, Default)]
struct Child {
    handle: Option<String>,
    model: Option<String>,
    usage: UsageTotals,
}

pub(crate) struct Mapper {
    shared: Arc<Mutex<Shared>>,
    tx: mpsc::UnboundedSender<AdapterOutput>,
    home: PathBuf,
    children: HashMap<String, Child>,
    active_children: HashSet<String>,
    lead_model: Option<String>,
    lead_done: Option<EndReason>,
    totals: UsageTotals,
    ended: bool,
    /// The changes of each file-change item, for its approval request.
    file_changes: HashMap<String, Value>,
    /// The input tokens of the lead's last request: the context a compaction starts from.
    lead_context: Option<u64>,
    /// Steered to the lead after each compaction with the always text (D69): whether Codex keeps
    /// the developer instructions through a compaction is not verified.
    pub(crate) restore: Option<(ContextRestore, String)>,
    redelivery: Option<Redelivery>,
}

pub(crate) fn tool_origin(server: &str) -> ToolOrigin {
    if server == "gremlet" {
        ToolOrigin::Gremlet
    } else {
        ToolOrigin::Mcp(server.to_string())
    }
}

fn texts(content: &Value) -> String {
    content
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// A tool item's name, origin, and input.
fn item_tool(item: &Value) -> Option<(String, ToolOrigin, Value)> {
    Some(match item["type"].as_str()? {
        "commandExecution" => (
            "shell".into(),
            ToolOrigin::Builtin,
            json!({"command": item["command"], "cwd": item["cwd"]}),
        ),
        "fileChange" => (
            "apply_patch".into(),
            ToolOrigin::Builtin,
            item["changes"].clone(),
        ),
        "mcpToolCall" => {
            let server = item["server"].as_str().unwrap_or_default();
            (
                item["tool"].as_str().unwrap_or_default().to_string(),
                tool_origin(server),
                item["arguments"].clone(),
            )
        }
        "dynamicToolCall" => (
            item["tool"].as_str().unwrap_or("dynamic").into(),
            ToolOrigin::Builtin,
            item["arguments"].clone(),
        ),
        "collabAgentToolCall" => (
            format!("agent.{}", item["tool"].as_str().unwrap_or_default()),
            ToolOrigin::Builtin,
            json!({"receivers": item["receiverThreadIds"]}),
        ),
        "webSearch" => (
            "web_search".into(),
            ToolOrigin::Builtin,
            json!({"query": item["query"]}),
        ),
        "imageView" => (
            "view_image".into(),
            ToolOrigin::Builtin,
            json!({"path": item["path"]}),
        ),
        _ => return None,
    })
}

fn item_output(item: &Value) -> String {
    match item["type"].as_str().unwrap_or_default() {
        "commandExecution" => item["aggregatedOutput"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
        "mcpToolCall" => {
            let text = texts(&item["result"]["content"]);
            if text.is_empty() && !item["error"].is_null() {
                item["error"].to_string()
            } else {
                text
            }
        }
        _ => String::new(),
    }
}

fn item_status(item: &Value) -> ToolStatus {
    match item["status"].as_str() {
        Some("failed") => ToolStatus::Error,
        Some("declined") => ToolStatus::Denied,
        Some("interrupted") => ToolStatus::Interrupted,
        _ if !item["error"].is_null() => ToolStatus::Error,
        _ => ToolStatus::Ok,
    }
}

/// How a failed lead turn ended (`turn.error.codexErrorInfo` is a string or a one-key object).
pub(crate) fn failure(turn: &Value) -> EndReason {
    let info = &turn["error"]["codexErrorInfo"];
    let code = info
        .as_str()
        .map(str::to_string)
        .or_else(|| info.as_object().and_then(|o| o.keys().next().cloned()))
        .unwrap_or_default();
    match code.as_str() {
        "usageLimitExceeded" => EndReason::Limit { resets_at: None },
        "unauthorized" => EndReason::AuthRequired,
        "contextWindowExceeded" => EndReason::ContextOverflow,
        _ => EndReason::HarnessError {
            retryable: matches!(
                code.as_str(),
                "serverOverloaded" | "httpConnectionFailed" | "responseStreamDisconnected"
            ),
            code,
            message: turn["error"]["message"].as_str().unwrap_or_default().into(),
        },
    }
}

/// The limit windows of a `rateLimits` snapshot: a primary and a secondary window, each with
/// `usedPercent`, `windowDurationMins` and `resetsAt` in Unix seconds.
pub(crate) fn limit_windows(rate_limits: &Value, status: Option<String>) -> Vec<LimitWindow> {
    ["primary", "secondary"]
        .into_iter()
        .filter(|w| rate_limits[*w].is_object())
        .map(|w| {
            let window = &rate_limits[w];
            LimitWindow {
                name: format!("{w}:{}min", window["windowDurationMins"]),
                used_fraction: window["usedPercent"].as_f64().map(|p| p / 100.0),
                resets_at: window["resetsAt"].as_i64().map(|t| t.to_string()),
                status: status.clone(),
            }
        })
        .collect()
}

impl Mapper {
    pub(crate) fn new(
        shared: Arc<Mutex<Shared>>,
        tx: mpsc::UnboundedSender<AdapterOutput>,
        home: PathBuf,
        lead_model: Option<String>,
    ) -> Self {
        Self {
            shared,
            tx,
            home,
            children: HashMap::new(),
            active_children: HashSet::new(),
            lead_model,
            lead_done: None,
            totals: UsageTotals::default(),
            ended: false,
            file_changes: HashMap::new(),
            lead_context: None,
            restore: None,
            redelivery: None,
        }
    }

    /// The steer to send after a compaction, taken once.
    pub(crate) fn take_redelivery(&mut self) -> Option<Redelivery> {
        self.redelivery.take()
    }

    fn on_compaction(&mut self, agent: AgentRef, id: Option<String>) {
        let manual = std::mem::take(&mut lock(&self.shared).compact_requested);
        let lead = agent.is_lead();
        self.event(
            agent,
            id,
            EventKind::Compaction {
                trigger: if manual && lead {
                    CompactionTrigger::Manual
                } else {
                    CompactionTrigger::Auto
                },
                tokens_before: if lead { self.lead_context } else { None },
                tokens_after: None,
                summary: None,
            },
        );
        let Some((restore, always)) = self.restore.as_ref().filter(|_| lead) else {
            return;
        };
        let (text, outcome) = restore.delivery(Some(always));
        let (thread, turn) = {
            let mut shared = lock(&self.shared);
            shared.steers.push(text.clone());
            (shared.lead.clone(), shared.active_turn.clone())
        };
        self.redelivery = Some(Redelivery {
            steer: json!({
                "threadId": thread,
                "expectedTurnId": turn,
                "input": [{"type": "text", "text": text}],
            }),
            restored: Event {
                agent: AgentRef::Lead,
                item_id: None,
                backfilled: false,
                kind: EventKind::ContextRestored {
                    hash: restore.hash.clone(),
                    outcome,
                    via: RestoreVia::Steer,
                },
            },
        });
    }

    fn send(&self, output: AdapterOutput) {
        let _ = self.tx.send(output);
    }

    fn is_lead(&self, thread: &str) -> bool {
        thread.is_empty() || thread == lock(&self.shared).lead
    }

    fn agent(&self, thread: &str) -> AgentRef {
        if self.is_lead(thread) {
            return AgentRef::Lead;
        }
        AgentRef::Subagent {
            native_ref: thread.to_string(),
            handle: self.children.get(thread).and_then(|c| c.handle.clone()),
        }
    }

    fn event(&self, agent: AgentRef, item_id: Option<String>, kind: EventKind) {
        self.send(AdapterOutput::Event(Event {
            agent,
            item_id,
            backfilled: false,
            kind,
        }));
    }

    fn maybe_end(&mut self) {
        if self.ended {
            return;
        }
        let Some(reason) = self.lead_done.clone() else {
            return;
        };
        if reason == EndReason::Completed && !self.active_children.is_empty() {
            return;
        }
        self.ended = true;
        let harness_session_id = {
            let mut shared = lock(&self.shared);
            shared.active_turn = None;
            shared.lead.clone()
        };
        self.send(AdapterOutput::Ended(EndReport {
            reason,
            harness_session_id,
            usage: self.totals.clone(),
        }));
    }

    /// Ends the run now, as when the process exits.
    pub(crate) fn end(&mut self, reason: EndReason) {
        self.lead_done = Some(reason);
        self.active_children.clear();
        self.maybe_end();
    }

    /// A server request. Returns false when it is not a prompt the adapter routes, so that the
    /// caller refuses it.
    pub(crate) fn on_request(&mut self, id: Value, method: &str, p: &Value) -> bool {
        let (tool, input, answer) = match method {
            "item/commandExecution/requestApproval" => (
                "shell".to_string(),
                json!({
                    "command": p["command"],
                    "cwd": p["cwd"],
                    "reason": p["reason"],
                    "kind": p["kind"],
                    "networkApprovalContext": p["networkApprovalContext"],
                }),
                Answer::Decision,
            ),
            "item/fileChange/requestApproval" => {
                let changes = p["itemId"]
                    .as_str()
                    .and_then(|item| self.file_changes.get(item));
                let paths: Vec<Value> = changes
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .flat_map(|change| [&change["path"], &change["kind"]["move_path"]])
                    .filter(|path| path.is_string())
                    .cloned()
                    .collect();
                (
                    "apply_patch".to_string(),
                    json!({
                        "reason": p["reason"],
                        "grantRoot": p["grantRoot"],
                        "paths": paths,
                    }),
                    Answer::Decision,
                )
            }
            "item/permissions/requestApproval" => (
                "permissions".to_string(),
                p["permissions"].clone(),
                Answer::Permissions,
            ),
            "mcpServer/elicitation/request" => (
                format!("mcp:{}", p["serverName"].as_str().unwrap_or_default()),
                p.clone(),
                Answer::Elicitation,
            ),
            "execCommandApproval" | "applyPatchApproval" => {
                (method.to_string(), p.clone(), Answer::Legacy)
            }
            _ => return false,
        };
        let agent = self.agent(p["threadId"].as_str().unwrap_or_default());
        let pid = PermissionId(match &id {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        });
        lock(&self.shared)
            .permissions
            .insert(pid.0.clone(), (id, answer));
        self.event(
            agent.clone(),
            p["itemId"].as_str().map(str::to_string),
            EventKind::PermissionRequested {
                id: pid.clone(),
                tool: tool.clone(),
                input: input.clone(),
            },
        );
        self.send(AdapterOutput::Permission(PermissionRequest {
            id: pid,
            agent,
            tool,
            input,
        }));
        true
    }

    /// A notification. Returns the text of a turn to start, after an interrupt with a message.
    pub(crate) fn on_notification(&mut self, method: &str, p: &Value) -> Option<String> {
        if self.ended {
            return None;
        }
        let thread = p["threadId"].as_str().unwrap_or_default().to_string();
        match method {
            "item/started" | "item/completed" => {
                self.on_item(&thread, &p["item"], method == "item/started")
            }
            "item/agentMessage/delta" => self.delta(&thread, p, DeltaKind::Text),
            "item/reasoning/summaryTextDelta" | "item/reasoning/textDelta" => {
                self.delta(&thread, p, DeltaKind::Reasoning)
            }
            "thread/tokenUsage/updated" => self.on_usage(&thread, &p["tokenUsage"]["last"]),
            "account/rateLimits/updated" => {
                let rate_limits = &p["rateLimits"];
                let status = rate_limits["rateLimitReachedType"]
                    .as_str()
                    .map(str::to_string);
                for window in limit_windows(rate_limits, status) {
                    self.event(AgentRef::Lead, None, EventKind::Limit(window));
                }
            }
            "thread/status/changed" if !self.is_lead(&thread) => {
                if p["status"]["type"] == "active" {
                    self.active_children.insert(thread);
                } else {
                    self.active_children.remove(&thread);
                    self.maybe_end();
                }
            }
            "turn/started" => {
                let turn = p["turn"]["id"].as_str().map(str::to_string);
                if self.is_lead(&thread) {
                    lock(&self.shared).active_turn.clone_from(&turn);
                }
                if let Some(turn) = turn {
                    let agent = self.agent(&thread);
                    self.event(
                        agent,
                        Some(format!("turn:{turn}")),
                        EventKind::Raw {
                            native_type: "turn/started".into(),
                            native: p.clone(),
                        },
                    );
                }
            }
            "turn/completed" if self.is_lead(&thread) => return self.on_turn_completed(&p["turn"]),
            "error" => self.event(
                AgentRef::Lead,
                None,
                EventKind::Notice {
                    level: NoticeLevel::Error,
                    code: "harness_error".into(),
                    text: p["error"]["message"]
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| p.to_string()),
                },
            ),
            "thread/status/changed"
            | "turn/completed"
            | "thread/started"
            | "turn/moderationMetadata"
            | "mcpServer/startupStatus/updated"
            | "remoteControl/status/changed"
            | "thread/readState/changed"
            | "thread/settings/updated"
            | "account/updated"
            | "item/commandExecution/outputDelta"
            | "item/reasoning/summaryPartAdded"
            | "turn/diff/updated"
            | "turn/plan/updated" => {}
            _ => self.event(
                AgentRef::Lead,
                None,
                EventKind::Raw {
                    native_type: method.into(),
                    native: p.clone(),
                },
            ),
        }
        None
    }

    fn delta(&self, thread: &str, p: &Value, kind: DeltaKind) {
        self.send(AdapterOutput::Delta(Delta {
            agent: self.agent(thread),
            item_id: p["itemId"].as_str().map(str::to_string),
            kind,
            text: p["delta"].as_str().unwrap_or_default().into(),
        }));
    }

    fn on_usage(&mut self, thread: &str, last: &Value) {
        let cached = last["cachedInputTokens"].as_u64().unwrap_or(0);
        let lead = self.is_lead(thread);
        let usage = Usage {
            model: if lead {
                self.lead_model.clone()
            } else {
                self.children.get(thread).and_then(|c| c.model.clone())
            },
            input_tokens: last["inputTokens"]
                .as_u64()
                .unwrap_or(0)
                .saturating_sub(cached),
            output_tokens: last["outputTokens"].as_u64().unwrap_or(0),
            cached_input_tokens: cached,
            cost_usd: None,
        };
        self.totals.add(&usage);
        if lead {
            self.lead_context = last["inputTokens"].as_u64();
        }
        if let Some(child) = self.children.get_mut(thread) {
            child.usage.add(&usage);
        }
        self.event(self.agent(thread), None, EventKind::Usage(usage));
    }

    fn on_turn_completed(&mut self, turn: &Value) -> Option<String> {
        let reason = match turn["status"].as_str() {
            Some("completed") => EndReason::Completed,
            Some("interrupted") => {
                let next = lock(&self.shared).after_interrupt.take();
                if let Some(text) = next {
                    lock(&self.shared).active_turn = None;
                    return Some(text);
                }
                EndReason::Interrupted
            }
            _ => failure(turn),
        };
        lock(&self.shared).active_turn = None;
        self.lead_done = Some(reason);
        self.maybe_end();
        None
    }

    fn on_item(&mut self, thread: &str, item: &Value, started: bool) {
        let agent = self.agent(thread);
        let id = item["id"].as_str().map(str::to_string);
        if item["type"] == "fileChange"
            && let Some(id) = &id
        {
            self.file_changes
                .insert(id.clone(), item["changes"].clone());
        }
        match item["type"].as_str().unwrap_or_default() {
            "userMessage" if started => {
                let text = texts(&item["content"]);
                let steered = {
                    let mut shared = lock(&self.shared);
                    let pos = shared.steers.iter().position(|s| text.contains(s.as_str()));
                    pos.map(|i| shared.steers.remove(i))
                };
                let kind = if steered.is_some() {
                    EventKind::SteerAccepted { text }
                } else {
                    let source = if agent.is_lead() {
                        InputSource::Trigger
                    } else {
                        InputSource::System
                    };
                    EventKind::Input { source, text }
                };
                self.event(agent, id, kind);
            }
            "agentMessage" if !started => {
                let phase = &item["phase"];
                self.event(
                    agent,
                    id,
                    EventKind::Message {
                        text: item["text"].as_str().unwrap_or_default().into(),
                        is_final: phase.is_null() || phase == "final_answer",
                    },
                );
            }
            "reasoning" if !started => {
                let text = item["summary"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|s| s.as_str().or(s["text"].as_str()))
                    .collect::<Vec<_>>()
                    .join("\n");
                if !text.is_empty() {
                    self.event(agent, id, EventKind::Reasoning { text });
                }
            }
            "subAgentActivity" if !started => self.on_subagent(agent, id, item),
            "contextCompaction" if !started => self.on_compaction(agent, id),
            "userMessage" | "agentMessage" | "reasoning" | "subAgentActivity"
            | "contextCompaction" => {}
            ty => match item_tool(item) {
                Some((name, origin, input)) if started => {
                    self.event(
                        agent,
                        id,
                        EventKind::ToolCall {
                            name,
                            origin,
                            input,
                        },
                    );
                }
                Some(_) => self.event(
                    agent,
                    id,
                    EventKind::ToolResult {
                        status: item_status(item),
                        output: item_output(item),
                        duration_ms: item["durationMs"].as_u64(),
                        changes: Vec::new(),
                    },
                ),
                None if !started => self.event(
                    agent,
                    id,
                    EventKind::Raw {
                        native_type: format!("item:{ty}"),
                        native: item.clone(),
                    },
                ),
                None => {}
            },
        }
    }

    fn on_subagent(&mut self, agent: AgentRef, id: Option<String>, item: &Value) {
        let child = item["agentThreadId"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let kind = item["kind"].as_str();
        let first_in_run = kind == Some("started")
            || (kind == Some("interacted") && !self.children.contains_key(&child));
        match kind {
            _ if first_in_run => {
                let handle = child_role(&self.home, &child).or_else(|| {
                    item["agentPath"]
                        .as_str()
                        .and_then(|p| p.rsplit('/').next())
                        .map(str::to_string)
                });
                self.children.insert(
                    child.clone(),
                    Child {
                        handle: handle.clone(),
                        model: item["model"].as_str().map(str::to_string),
                        usage: UsageTotals::default(),
                    },
                );
                self.event(
                    agent,
                    id,
                    EventKind::SubagentStarted {
                        handle,
                        native_ref: child,
                        brief: Brief::Unavailable,
                    },
                );
            }
            Some("completed" | "interrupted") => {
                let usage = self.children.get(&child).map(|c| c.usage.clone());
                self.event(
                    agent,
                    id,
                    EventKind::SubagentEnded {
                        native_ref: child,
                        result: None,
                        usage,
                    },
                );
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mapper(
        home: &std::path::Path,
    ) -> (
        Mapper,
        Arc<Mutex<Shared>>,
        mpsc::UnboundedReceiver<AdapterOutput>,
    ) {
        let shared = Arc::new(Mutex::new(Shared {
            lead: "lead".into(),
            ..Default::default()
        }));
        let (tx, rx) = mpsc::unbounded_channel();
        let m = Mapper::new(
            shared.clone(),
            tx,
            home.to_path_buf(),
            Some("gpt-6.1-terra".into()),
        );
        (m, shared, rx)
    }

    fn drain(rx: &mut mpsc::UnboundedReceiver<AdapterOutput>) -> Vec<AdapterOutput> {
        let mut out = Vec::new();
        while let Ok(o) = rx.try_recv() {
            out.push(o);
        }
        out
    }

    fn completed(thread: &str, item: Value) -> Value {
        json!({"threadId": thread, "item": item})
    }

    fn subagent(kind: &str, child: &str) -> Value {
        completed(
            "lead",
            json!({"type": "subAgentActivity", "id": format!("a-{kind}"), "kind": kind, "agentThreadId": child, "agentPath": "/root/task_name", "model": "gpt-6-luna"}),
        )
    }

    /// D69: a `contextCompaction` item on the lead is the compaction, sized from the lead's last
    /// request; the always text and the restore text are steered into the running turn, and the
    /// steer comes back as the steer and not as a trigger.
    #[test]
    fn a_compaction_is_reported_and_the_standing_context_is_steered_again() {
        use gremlet_harness::{ContextRestore, RestoreOutcome};
        let dir = tempfile::tempdir().unwrap();
        let (mut m, shared, mut rx) = mapper(dir.path());
        m.restore = Some((
            ContextRestore {
                hash: "ab12".into(),
                text: "Compacted: read the plan.".into(),
            },
            "Always text.".into(),
        ));
        m.on_notification(
            "turn/started",
            &json!({"threadId": "lead", "turn": {"id": "t1"}}),
        );
        m.on_notification(
            "thread/tokenUsage/updated",
            &json!({"threadId": "lead", "tokenUsage": {"last": {"inputTokens": 150_000, "outputTokens": 10}}}),
        );
        lock(&shared).compact_requested = true;
        m.on_notification(
            "item/completed",
            &completed("lead", json!({"type": "contextCompaction", "id": "c1"})),
        );
        let redelivery = m.take_redelivery().expect("a steer after the compaction");
        assert!(m.take_redelivery().is_none());
        assert_eq!(redelivery.steer["expectedTurnId"], "t1");
        let text = redelivery.steer["input"][0]["text"].as_str().unwrap();
        assert_eq!(text, "Always text.\n\nCompacted: read the plan.");
        assert!(matches!(
            &redelivery.restored.kind,
            EventKind::ContextRestored { hash, outcome: RestoreOutcome::Redelivered, via: RestoreVia::Steer } if hash == "ab12"
        ));
        let kinds: Vec<EventKind> = drain(&mut rx)
            .into_iter()
            .filter_map(|o| match o {
                AdapterOutput::Event(e) => Some(e.kind),
                _ => None,
            })
            .collect();
        assert!(
            kinds.iter().any(|k| matches!(
                k,
                EventKind::Compaction {
                    trigger: CompactionTrigger::Manual,
                    tokens_before: Some(150_000),
                    ..
                }
            )),
            "{kinds:?}"
        );
        assert!(!lock(&shared).compact_requested);
        m.on_notification(
            "item/started",
            &completed("lead", json!({"type": "userMessage", "id": "u2", "content": [{"type": "text", "text": text}]})),
        );
        assert!(drain(&mut rx).iter().any(|o| matches!(
            o,
            AdapterOutput::Event(Event {
                kind: EventKind::SteerAccepted { .. },
                ..
            })
        )),);
    }

    #[test]
    fn a_subagent_is_named_by_its_role_and_holds_the_end_until_it_is_idle() {
        let dir = tempfile::tempdir().unwrap();
        let rollout = dir.path().join("sessions/2026/12/01/rollout-x-child.jsonl");
        std::fs::create_dir_all(rollout.parent().unwrap()).unwrap();
        std::fs::write(&rollout, "{\"type\":\"session_meta\",\"payload\":{\"id\":\"child\",\"agent_role\":\"g-scout\"}}\n").unwrap();
        let (mut m, _, mut rx) = mapper(dir.path());
        m.on_notification("item/completed", &subagent("started", "child"));
        m.on_notification(
            "thread/status/changed",
            &json!({"threadId": "child", "status": {"type": "active"}}),
        );
        m.on_notification("thread/tokenUsage/updated", &json!({"threadId": "child", "tokenUsage": {"last": {"inputTokens": 100, "cachedInputTokens": 40, "outputTokens": 5}}}));
        m.on_notification("item/completed", &completed("child", json!({"type": "agentMessage", "id": "m1", "text": "SCOUT", "phase": "final_answer"})));
        m.on_notification(
            "turn/completed",
            &json!({"threadId": "lead", "turn": {"id": "t1", "status": "completed"}}),
        );
        assert!(
            !drain(&mut rx)
                .iter()
                .any(|o| matches!(o, AdapterOutput::Ended(_))),
            "ended while the subagent was active"
        );
        m.on_notification("item/completed", &subagent("completed", "child"));
        m.on_notification(
            "thread/status/changed",
            &json!({"threadId": "child", "status": {"type": "idle"}}),
        );
        let out = drain(&mut rx);
        let AdapterOutput::Ended(end) = out.last().unwrap() else {
            panic!("no end: {out:?}")
        };
        assert_eq!(end.reason, EndReason::Completed);
        assert_eq!(end.harness_session_id, "lead");
        assert_eq!(end.usage.input_tokens, 60);
    }

    #[test]
    fn subagent_events_carry_the_handle_the_model_and_no_brief() {
        let dir = tempfile::tempdir().unwrap();
        let (mut m, _, mut rx) = mapper(dir.path());
        m.on_notification("item/completed", &subagent("started", "child"));
        m.on_notification("thread/tokenUsage/updated", &json!({"threadId": "child", "tokenUsage": {"last": {"inputTokens": 10, "outputTokens": 1}}}));
        m.on_notification(
            "item/completed",
            &completed(
                "child",
                json!({"type": "agentMessage", "id": "m1", "text": "SCOUT"}),
            ),
        );
        let out = drain(&mut rx);
        let events: Vec<&Event> = out
            .iter()
            .filter_map(|o| match o {
                AdapterOutput::Event(e) => Some(e),
                _ => None,
            })
            .collect();
        assert!(
            matches!(&events[0].kind, EventKind::SubagentStarted { handle: Some(h), native_ref, brief: Brief::Unavailable } if h == "task_name" && native_ref == "child")
        );
        assert!(
            matches!(&events[1].kind, EventKind::Usage(u) if u.model.as_deref() == Some("gpt-6-luna"))
        );
        assert_eq!(events[2].agent.handle(), Some("task_name"));
    }

    #[test]
    fn a_resumed_lead_messaging_an_earlier_subagent_starts_it_in_this_run_once() {
        let dir = tempfile::tempdir().unwrap();
        let (mut m, _, mut rx) = mapper(dir.path());
        m.on_notification("item/completed", &subagent("interacted", "child"));
        m.on_notification("item/completed", &subagent("interacted", "child"));
        let starts = drain(&mut rx)
            .iter()
            .filter(|o| {
                matches!(
                    o,
                    AdapterOutput::Event(Event {
                        kind: EventKind::SubagentStarted { .. },
                        ..
                    })
                )
            })
            .count();
        assert_eq!(starts, 1);
    }

    #[test]
    fn approvals_become_permission_requests_and_unknown_requests_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (mut m, shared, mut rx) = mapper(dir.path());
        assert!(m.on_request(
            json!(0),
            "item/commandExecution/requestApproval",
            &json!({"threadId": "lead", "itemId": "c1", "command": "touch x"})
        ));
        assert!(!m.on_request(json!(1), "item/tool/requestUserInput", &json!({})));
        assert_eq!(lock(&shared).permissions["0"], (json!(0), Answer::Decision));
        let out = drain(&mut rx);
        assert!(
            matches!(&out[1], AdapterOutput::Permission(p) if p.tool == "shell" && p.agent.is_lead() && p.id.0 == "0")
        );
    }

    #[test]
    fn a_started_turn_is_marked_so_that_backfill_can_skip_it() {
        let dir = tempfile::tempdir().unwrap();
        let (mut m, shared, mut rx) = mapper(dir.path());
        m.on_notification(
            "turn/started",
            &json!({"threadId": "lead", "turn": {"id": "t1"}}),
        );
        assert_eq!(lock(&shared).active_turn.as_deref(), Some("t1"));
        let out = drain(&mut rx);
        assert!(matches!(
            &out[..],
            [AdapterOutput::Event(Event { item_id: Some(item), kind: EventKind::Raw { .. }, .. })] if item == "turn:t1"
        ));
    }

    #[test]
    fn an_approval_carries_what_the_worker_rules_judge() {
        let dir = tempfile::tempdir().unwrap();
        let (mut m, _shared, mut rx) = mapper(dir.path());
        m.on_notification(
            "item/started",
            &completed(
                "lead",
                json!({"type": "fileChange", "id": "f1", "status": "inProgress", "changes": [
                    {"path": "/ws/a.txt", "kind": {"type": "add"}, "diff": ""},
                    {"path": "/ws/b.txt", "kind": {"type": "update", "move_path": "/ws/c.txt"}, "diff": ""}
                ]}),
            ),
        );
        assert!(m.on_request(
            json!(0),
            "item/fileChange/requestApproval",
            &json!({"threadId": "lead", "itemId": "f1"})
        ));
        assert!(m.on_request(
            json!(1),
            "item/commandExecution/requestApproval",
            &json!({"threadId": "lead", "itemId": "c1", "command": "curl x", "cwd": "/ws",
                    "networkApprovalContext": {"host": "x", "protocol": "https"}})
        ));
        let prompts: Vec<_> = drain(&mut rx)
            .into_iter()
            .filter_map(|o| match o {
                AdapterOutput::Permission(p) => Some(p.input),
                _ => None,
            })
            .collect();
        assert_eq!(
            prompts[0]["paths"],
            json!(["/ws/a.txt", "/ws/b.txt", "/ws/c.txt"])
        );
        assert_eq!(prompts[0]["grantRoot"], Value::Null);
        assert_eq!(prompts[1]["cwd"], "/ws");
        assert_eq!(prompts[1]["networkApprovalContext"]["host"], "x");
    }

    #[test]
    fn a_steer_is_acknowledged_and_an_interrupt_with_a_message_starts_the_next_turn() {
        let dir = tempfile::tempdir().unwrap();
        let (mut m, shared, mut rx) = mapper(dir.path());
        lock(&shared).steers.push("Also say PINEAPPLE.".into());
        m.on_notification("item/started", &completed("lead", json!({"type": "userMessage", "id": "u1", "content": [{"type": "text", "text": "Also say PINEAPPLE."}]})));
        assert!(matches!(
            &drain(&mut rx)[0],
            AdapterOutput::Event(Event {
                kind: EventKind::SteerAccepted { .. },
                ..
            })
        ));
        lock(&shared).after_interrupt = Some("Stop and say HI.".into());
        let next = m.on_notification(
            "turn/completed",
            &json!({"threadId": "lead", "turn": {"id": "t1", "status": "interrupted"}}),
        );
        assert_eq!(next.as_deref(), Some("Stop and say HI."));
        assert!(drain(&mut rx).is_empty());
        m.on_notification(
            "turn/completed",
            &json!({"threadId": "lead", "turn": {"id": "t2", "status": "interrupted"}}),
        );
        assert!(
            matches!(drain(&mut rx).last(), Some(AdapterOutput::Ended(e)) if e.reason == EndReason::Interrupted)
        );
    }

    #[test]
    fn failed_turns_map_to_end_reasons() {
        let turn = |info: Value| json!({"status": "failed", "error": {"message": "m", "codexErrorInfo": info}});
        assert_eq!(
            failure(&turn(json!("usageLimitExceeded"))),
            EndReason::Limit { resets_at: None }
        );
        assert_eq!(
            failure(&turn(json!("unauthorized"))),
            EndReason::AuthRequired
        );
        assert_eq!(
            failure(&turn(json!({"contextWindowExceeded": {}}))),
            EndReason::ContextOverflow
        );
        assert!(matches!(
            failure(&turn(json!({"responseStreamDisconnected": {}}))),
            EndReason::HarnessError {
                retryable: true,
                ..
            }
        ));
    }
}
