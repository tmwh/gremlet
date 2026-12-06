//! oh-my-pi's RPC frames as contract events (architecture sections 3.3 and 11.1). The lead's
//! session events arrive as frames of their own; each subagent's arrive wrapped in
//! `subagent_event` once the adapter subscribes, and `subagent_lifecycle` names the subagent by
//! its agent name and the lead's `task` call, whose arguments carry the brief.
//!
//! Tool calls are asked about through the Gremlet gate extension (`gate.ts`): a `select` UI
//! request whose title is a JSON request naming the tool, its input, and the session file of the
//! agent that called it. Its answer is `allow` or `deny:` and the text the agent reads.
//!
//! Durable events take their item ids from the message itself (role and timestamp, the tool call
//! id), which the session files carry too, so that backfill returns only what the stream missed.
//! RPC mode's own `messageId` exists only in the stream.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use gremlet_harness::process::JsonlWriter;
use gremlet_harness::{
    AdapterOutput, AgentRef, Brief, CompactionTrigger, ContextRestore, Delta, DeltaKind, EndReason,
    EndReport, Event, EventKind, FileChange, InputSource, NoticeLevel, PermissionId,
    PermissionRequest, RestoreVia, ToolOrigin, ToolStatus, Usage, UsageTotals,
};
use serde_json::{Value, json};
use tokio::sync::mpsc;

/// The id of the `get_state` request that reports the session id.
pub(crate) const STATE_REQUEST: &str = "gremlet-state";

/// The version of the gate extension, which it announces in its status and puts in every request.
/// Version 2 also refuses a provider request for a model of another provider than the run's
/// credential's, so a gate file of version 1 fails the handshake.
pub(crate) const GATE_VERSION: u64 = 2;
/// The status key under which the gate announces itself.
pub(crate) const GATE_STATUS_KEY: &str = "gremlet-gate";
/// The status key under which the gate reports a provider request it refused.
pub(crate) const GATE_REFUSAL_KEY: &str = "gremlet-gate-refusal";

/// The built-in tools of oh-my-pi 19.2.1 in a Gremlet run. A request for any other tool that is
/// not an MCP tool is reported in the transcript; the worker's rules send it to the platform.
pub(crate) const KNOWN_TOOLS: [&str; 11] = [
    "read",
    "bash",
    "edit",
    "eval",
    "glob",
    "grep",
    "task",
    "wait",
    "todo",
    "web_search",
    "write",
];

/// The status text the gate announces itself with: its version and the provider of the run's
/// credential, the only one whose models it lets oh-my-pi call.
pub(crate) fn gate_status(provider: &str) -> String {
    json!({ "gate": GATE_VERSION, "provider": provider }).to_string()
}

/// The end of a run whose gate refused a provider request, if this frame reports one: oh-my-pi
/// moved to a model of another provider than the run's credential is for (a subagent's model,
/// a task's model override, or a fallback), and the gate aborted the request before it was sent.
pub(crate) fn gate_refusal(frame: &Value) -> Option<EndReason> {
    if frame["type"] != "extension_ui_request"
        || frame["method"] != "setStatus"
        || frame["statusKey"] != GATE_REFUSAL_KEY
    {
        return None;
    }
    let refusal: Value =
        serde_json::from_str(frame["statusText"].as_str().unwrap_or_default()).unwrap_or_default();
    let text = |key: &str| {
        refusal[key]
            .as_str()
            .unwrap_or("an unknown one")
            .to_string()
    };
    Some(EndReason::HarnessError {
        code: "provider_switch_refused".into(),
        message: format!(
            "oh-my-pi asked for {}, a model of {}, but this run's credential is for {}: the \
             Gremlet permission gate refused the request and ended the run",
            text("model"),
            text("provider"),
            text("expected"),
        ),
        retryable: false,
    })
}

/// The status a gate announced in this frame, if it is the gate's `setStatus`.
pub(crate) fn gate_announcement(frame: &Value) -> Option<&str> {
    (frame["type"] == "extension_ui_request"
        && frame["method"] == "setStatus"
        && frame["statusKey"] == GATE_STATUS_KEY)
        .then(|| frame["statusText"].as_str().unwrap_or_default())
}

/// A gate request from a `select` title: the tool, its input, and the caller's session file.
#[derive(Debug, PartialEq)]
pub(crate) struct GateRequest {
    pub(crate) tool: String,
    pub(crate) input: Value,
    pub(crate) session: Option<String>,
}

pub(crate) fn gate_request(title: &str) -> Option<GateRequest> {
    let request: Value = serde_json::from_str(title).ok()?;
    if request["gremlet_gate"].as_u64()? != GATE_VERSION {
        return None;
    }
    Some(GateRequest {
        tool: request["tool"].as_str()?.to_string(),
        input: request["input"].clone(),
        session: request["session"].as_str().map(str::to_string),
    })
}

/// State the session and the mapper share.
#[derive(Debug, Default)]
pub(crate) struct Shared {
    /// A prompt is running or the session has not settled yet.
    pub(crate) running: bool,
    /// The worker stopped the process; a run that had not ended is a harness error.
    pub(crate) stopped: bool,
    /// Pending gate requests by UI request id.
    pub(crate) permissions: HashSet<String>,
    /// Steer texts sent and not yet seen as a user message.
    pub(crate) steers: Vec<String>,
    /// The message to prompt with once the interrupted prompt has ended.
    pub(crate) after_interrupt: Option<String>,
}

pub(crate) fn lock(shared: &Mutex<Shared>) -> std::sync::MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

/// `builtin`, the Gremlet toolset, or another MCP server, from oh-my-pi's tool name
/// `mcp__<server>_<tool>` and the servers attached to the run.
pub(crate) fn tool_origin(name: &str, servers: &[String]) -> ToolOrigin {
    let Some(rest) = name.strip_prefix("mcp__") else {
        return ToolOrigin::Builtin;
    };
    match servers
        .iter()
        .filter(|s| rest.starts_with(&format!("{s}_")))
        .max_by_key(|s| s.len())
    {
        Some(s) if s == "gremlet" => ToolOrigin::Gremlet,
        Some(s) => ToolOrigin::Mcp(s.clone()),
        None => ToolOrigin::Mcp(rest.split('_').next().unwrap_or_default().to_string()),
    }
}

/// The files an `edit` changed, from its result's details: one file's `path`, `op`, `sourcePath`
/// (when it moved) and `diff`, or several under `perFileResults`. oh-my-pi's diff numbers every
/// line (`+3|text` by the new file, `-3|text` and ` 3|text` by the old one) and starts a new hunk
/// where the numbers jump (or after a `…` line); it becomes unified hunks. The input of an `edit` names lines without the text they replace, so
/// this is the only place the removed lines appear.
fn file_changes(details: &Value) -> Vec<FileChange> {
    let files = match details["perFileResults"].as_array() {
        Some(files) => files.iter().collect(),
        None => vec![details],
    };
    FileChange::within_limit(files.into_iter().filter_map(file_change).collect())
}

fn file_change(file: &Value) -> Option<FileChange> {
    let path = file["path"].as_str()?;
    let diff = file["diff"].as_str().filter(|diff| !diff.is_empty())?;
    let mut hunks: Vec<(u64, u64, Vec<String>)> = Vec::new();
    let mut texts = Vec::new();
    let (mut next, mut delta) = (None, 0i64);
    for line in diff.lines() {
        if line == "\u{2026}" {
            next = None;
            continue;
        }
        let mark = line
            .chars()
            .next()
            .filter(|c| matches!(c, '+' | '-' | ' '))?;
        let (number, text) = line[1..].split_once('|')?;
        let number: u64 = number.trim().parse().ok()?;
        let at = match mark {
            '+' => (number.checked_add_signed(-delta)?, number),
            _ => (number, number.checked_add_signed(delta)?),
        };
        if next != Some(at) {
            hunks.push((at.0, at.1, Vec::new()));
        }
        next = Some(match mark {
            '+' => (at.0, at.1 + 1),
            '-' => (at.0 + 1, at.1),
            _ => (at.0 + 1, at.1 + 1),
        });
        delta += match mark {
            '+' => 1,
            '-' => -1,
            _ => 0,
        };
        hunks.last_mut()?.2.push(format!("{mark}{text}"));
        texts.push((mark, text));
    }
    let kind = match file["op"].as_str() {
        Some("create" | "add") => "add",
        Some("delete") => "delete",
        _ => "update",
    };
    let whole = |wanted: char| {
        texts
            .iter()
            .filter(|(mark, _)| *mark == wanted || *mark == ' ')
            .map(|(_, text)| format!("{text}\n"))
            .collect::<String>()
    };
    let diff = match kind {
        "add" => whole('+'),
        "delete" => whole('-'),
        _ => FileChange::unified(&hunks),
    };
    let moved_from = file["sourcePath"].as_str();
    Some(FileChange {
        path: moved_from.unwrap_or(path).to_owned(),
        kind: kind.into(),
        move_path: moved_from.map(|_| path.to_owned()),
        diff,
    })
}

pub(crate) fn content_text(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// The key a message has in the stream and in the session files alike.
fn message_key(message: &Value) -> Option<String> {
    Some(format!(
        "{}:{}",
        message["role"].as_str()?,
        message["timestamp"].as_i64()?
    ))
}

fn usage_of(message: &Value) -> Option<Usage> {
    let u = message.get("usage")?;
    Some(Usage {
        model: message["model"]
            .as_str()
            .map(|m| format!("{}/{m}", message["provider"].as_str().unwrap_or_default())),
        input_tokens: u["input"].as_u64().unwrap_or(0) + u["cacheWrite"].as_u64().unwrap_or(0),
        output_tokens: u["output"].as_u64().unwrap_or(0),
        cached_input_tokens: u["cacheRead"].as_u64().unwrap_or(0),
        cost_usd: u["cost"]["total"].as_f64(),
    })
}

/// A finished message, from a `message_end` frame or a session file, as events. Tool calls and
/// results come from the stream's tool frames live, and from the message only in backfill.
pub(crate) fn map_message(
    message: &Value,
    agent: &AgentRef,
    servers: &[String],
    backfilled: bool,
    steers: &mut Vec<String>,
) -> Vec<Event> {
    let key = message_key(message);
    let sub = |suffix: &str| key.as_ref().map(|k| format!("{k}:{suffix}"));
    let event = |item_id: Option<String>, kind: EventKind| Event {
        agent: agent.clone(),
        item_id,
        backfilled,
        kind,
    };
    let mut out = Vec::new();
    match message["role"].as_str().unwrap_or_default() {
        "assistant" => {
            let is_final = message["stopReason"] == "stop";
            for (i, block) in message["content"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
            {
                match block["type"].as_str().unwrap_or_default() {
                    "text" => out.push(event(
                        sub(&i.to_string()),
                        EventKind::Message {
                            text: block["text"].as_str().unwrap_or_default().to_string(),
                            is_final,
                        },
                    )),
                    "thinking" => {
                        if let Some(text) = block["thinking"].as_str().filter(|t| !t.is_empty()) {
                            out.push(event(
                                sub(&i.to_string()),
                                EventKind::Reasoning { text: text.into() },
                            ));
                        }
                    }
                    "toolCall" if backfilled => {
                        let name = block["name"].as_str().unwrap_or_default().to_string();
                        out.push(event(
                            block["id"].as_str().map(str::to_string),
                            EventKind::ToolCall {
                                origin: tool_origin(&name, servers),
                                name,
                                input: block["arguments"].clone(),
                            },
                        ));
                    }
                    _ => {}
                }
            }
            if message["stopReason"] == "error" {
                out.push(event(
                    sub("error"),
                    EventKind::Notice {
                        level: NoticeLevel::Error,
                        code: "model_error".into(),
                        text: message["errorMessage"].as_str().unwrap_or_default().into(),
                    },
                ));
            }
            if let Some(usage) = usage_of(message) {
                out.push(event(sub("usage"), EventKind::Usage(usage)));
            }
        }
        "user" => {
            let text = content_text(&message["content"]);
            let kind = match steers.iter().position(|s| text.contains(s.as_str())) {
                Some(pos) => {
                    steers.remove(pos);
                    EventKind::SteerAccepted { text }
                }
                None => EventKind::Input {
                    source: InputSource::Trigger,
                    text,
                },
            };
            out.push(event(key, kind));
        }
        "toolResult" if backfilled => out.push(event(
            message["toolCallId"].as_str().map(str::to_string),
            EventKind::ToolResult {
                status: if message["isError"].as_bool().unwrap_or(false) {
                    ToolStatus::Error
                } else {
                    ToolStatus::Ok
                },
                output: content_text(&message["content"]),
                duration_ms: None,
                changes: file_changes(&message["details"]),
            },
        )),
        _ => {}
    }
    out
}

#[derive(Debug, Default)]
struct Child {
    handle: Option<String>,
    usage: UsageTotals,
}

pub(crate) struct Mapper {
    shared: Arc<Mutex<Shared>>,
    tx: mpsc::UnboundedSender<AdapterOutput>,
    writer: JsonlWriter,
    servers: Vec<String>,
    session_id: String,
    totals: UsageTotals,
    /// Per agent and RPC message id, the message's key, for the item id of its deltas.
    streaming: HashMap<(AgentRef, String), String>,
    tools_started: HashMap<String, Instant>,
    /// The lead's `task` calls by tool call id: their arguments hold the briefs.
    task_calls: HashMap<String, Value>,
    children: HashMap<String, Child>,
    /// Subagent ids by their session files, which gate requests name.
    session_files: HashMap<String, String>,
    /// The team's compaction threshold, when it sets one.
    pub(crate) threshold_tokens: Option<u64>,
    /// Whether the session's first request has been seen; the opening context is judged once.
    pub(crate) saw_usage: bool,
    pending: Option<EndReason>,
    settled: bool,
    prompts: u64,
    ended: bool,
    /// Steered to the lead after each compaction (D69). oh-my-pi keeps the appended system
    /// prompt through a compaction (spike S14), so the restore text alone goes again.
    pub(crate) restore: Option<ContextRestore>,
}

impl Mapper {
    pub(crate) fn new(
        shared: Arc<Mutex<Shared>>,
        tx: mpsc::UnboundedSender<AdapterOutput>,
        writer: JsonlWriter,
        servers: Vec<String>,
        session_id: Option<String>,
    ) -> Self {
        Self {
            shared,
            tx,
            writer,
            servers,
            session_id: session_id.unwrap_or_default(),
            totals: UsageTotals::default(),
            streaming: HashMap::new(),
            tools_started: HashMap::new(),
            task_calls: HashMap::new(),
            children: HashMap::new(),
            session_files: HashMap::new(),
            pending: None,
            settled: false,
            prompts: 0,
            ended: false,
            restore: None,
            threshold_tokens: None,
            saw_usage: false,
        }
    }

    /// Asks oh-my-pi to compact when the session's first request already reports a context past the
    /// team's threshold. oh-my-pi compacts when its context *crosses* the threshold, so a session
    /// that opens above it — which a run's roster, toolset and instructions make normal — would
    /// never compact at all. It is asked once, at the opening: after that the harness compacts on
    /// its own as the context grows.
    async fn ask_compaction(&mut self, usage: &Usage) {
        if !compaction_due(self.threshold_tokens, self.saw_usage, usage) {
            return;
        }
        self.saw_usage = true;
        self.writer.send(&json!({"type": "compact"})).await.ok();
    }

    /// A compaction oh-my-pi committed: the event, then for the lead the restore text as a steer
    /// (D69).
    async fn compacted(&mut self, frame: &Value, agent: &AgentRef) {
        let Some(kind) = compaction_of(frame) else {
            return;
        };
        let committed = matches!(kind, EventKind::Compaction { .. });
        self.event(agent.clone(), None, kind);
        if !committed {
            return;
        }
        let Some(restore) = self.restore.as_ref().filter(|_| agent.is_lead()) else {
            return;
        };
        let (text, outcome) = restore.delivery(None);
        lock(&self.shared).steers.push(text.clone());
        if self
            .writer
            .send(&json!({"type": "steer", "message": text}))
            .await
            .is_ok()
        {
            self.event(
                AgentRef::Lead,
                None,
                EventKind::ContextRestored {
                    hash: restore.hash.clone(),
                    outcome,
                    via: RestoreVia::Steer,
                },
            );
        }
    }

    fn send(&self, output: AdapterOutput) {
        let _ = self.tx.send(output);
    }

    fn event(&self, agent: AgentRef, item_id: Option<String>, kind: EventKind) {
        self.send(AdapterOutput::Event(Event {
            agent,
            item_id,
            backfilled: false,
            kind,
        }));
    }

    /// The session settings every run starts with, once oh-my-pi is ready: message updates as
    /// deltas, subagents' events in the stream, a steer read after the running tool, and the
    /// session id.
    pub(crate) async fn configure(&mut self) {
        for command in [
            json!({"type": "set_event_filter", "events": null, "messageUpdates": "delta"}),
            json!({"type": "set_subagent_subscription", "level": "events"}),
            json!({"type": "set_interrupt_mode", "mode": "wait"}),
            json!({"id": STATE_REQUEST, "type": "get_state"}),
        ] {
            let _ = self.writer.send(&command).await;
        }
    }

    /// Sends the prompt that starts a run, or the message an interrupt carried.
    pub(crate) async fn prompt(&mut self, text: &str) {
        self.prompts += 1;
        self.settled = false;
        let command = json!({"id": format!("gremlet-prompt-{}", self.prompts), "type": "prompt", "message": text});
        if let Err(e) = self.writer.send(&command).await {
            self.end(EndReason::HarnessError {
                code: "process_exited".into(),
                message: e.to_string(),
                retryable: true,
            });
        }
    }

    /// Emits the one `Ended`. A run the worker stopped before it ended is a harness error.
    pub(crate) fn end(&mut self, reason: EndReason) {
        if self.ended {
            return;
        }
        self.ended = true;
        let reason = {
            let mut shared = lock(&self.shared);
            shared.running = false;
            if shared.stopped {
                EndReason::HarnessError {
                    code: "process_exited".into(),
                    message: "the worker stopped oh-my-pi before the run ended".into(),
                    retryable: true,
                }
            } else {
                reason
            }
        };
        self.send(AdapterOutput::Ended(EndReport {
            reason,
            harness_session_id: self.session_id.clone(),
            usage: self.totals.clone(),
        }));
    }

    fn agent_of(&self, id: &str, payload: &Value) -> AgentRef {
        AgentRef::Subagent {
            native_ref: id.to_string(),
            handle: self
                .children
                .get(id)
                .and_then(|c| c.handle.clone())
                .or_else(|| payload["agent"].as_str().map(str::to_string)),
        }
    }

    /// One session event of the lead or of a subagent.
    async fn on_session_event(&mut self, frame: &Value, agent: &AgentRef) {
        match frame["type"].as_str().unwrap_or_default() {
            "message_start" => {
                if let (Some(id), Some(key)) =
                    (frame["messageId"].as_str(), message_key(&frame["message"]))
                {
                    self.streaming.insert((agent.clone(), id.to_string()), key);
                }
            }
            "message_update" => {
                let update = &frame["assistantMessageEvent"];
                let kind = match update["type"].as_str() {
                    Some("text_delta") => DeltaKind::Text,
                    Some("thinking_delta") => DeltaKind::Reasoning,
                    _ => return,
                };
                let key = frame["messageId"]
                    .as_str()
                    .and_then(|id| self.streaming.get(&(agent.clone(), id.to_string())))
                    .cloned()
                    .or_else(|| message_key(&frame["message"]));
                self.send(AdapterOutput::Delta(Delta {
                    agent: agent.clone(),
                    item_id: key
                        .map(|k| format!("{k}:{}", update["contentIndex"].as_u64().unwrap_or(0))),
                    kind,
                    text: update["delta"].as_str().unwrap_or_default().to_string(),
                }));
            }
            "message_end" => {
                if let Some(id) = frame["messageId"].as_str() {
                    self.streaming.remove(&(agent.clone(), id.to_string()));
                }
                let mut steers = std::mem::take(&mut lock(&self.shared).steers);
                let events =
                    map_message(&frame["message"], agent, &self.servers, false, &mut steers);
                lock(&self.shared).steers.extend(steers);
                for event in events {
                    let usage = if let EventKind::Usage(usage) = &event.kind {
                        self.totals.add(usage);
                        if let AgentRef::Subagent { native_ref, .. } = agent {
                            self.children
                                .entry(native_ref.clone())
                                .or_default()
                                .usage
                                .add(usage);
                        }
                        Some(usage.clone())
                    } else {
                        None
                    };
                    self.send(AdapterOutput::Event(event));
                    if let Some(usage) = usage {
                        self.ask_compaction(&usage).await;
                    }
                }
            }
            "tool_execution_start" => {
                let name = frame["toolName"].as_str().unwrap_or_default().to_string();
                let id = frame["toolCallId"].as_str().unwrap_or_default().to_string();
                self.tools_started.insert(id.clone(), Instant::now());
                if name == "task" && agent.is_lead() {
                    self.task_calls.insert(id.clone(), frame["args"].clone());
                }
                self.event(
                    agent.clone(),
                    Some(id),
                    EventKind::ToolCall {
                        origin: tool_origin(&name, &self.servers),
                        name,
                        input: frame["args"].clone(),
                    },
                );
            }
            "tool_execution_end" => {
                let id = frame["toolCallId"].as_str().unwrap_or_default().to_string();
                let duration_ms = self
                    .tools_started
                    .remove(&id)
                    .map(|t| t.elapsed().as_millis() as u64);
                let status = if frame["isError"].as_bool().unwrap_or(false) {
                    ToolStatus::Error
                } else {
                    ToolStatus::Ok
                };
                self.event(
                    agent.clone(),
                    Some(id),
                    EventKind::ToolResult {
                        status,
                        output: content_text(&frame["result"]["content"]),
                        duration_ms,
                        changes: file_changes(&frame["result"]["details"]),
                    },
                );
            }
            "auto_compaction_end" | "manual_compaction_end" => self.compacted(frame, agent).await,
            "auto_retry_start" | "notice" => self.event(
                agent.clone(),
                None,
                EventKind::Notice {
                    level: NoticeLevel::Warning,
                    code: frame["type"].as_str().unwrap_or_default().into(),
                    text: frame.to_string(),
                },
            ),
            "tool_execution_update"
            | "turn_start"
            | "turn_end"
            | "agent_start"
            | "agent_end"
            | "advisor_cost_changed"
            | "available_commands_update"
            | "auto_retry_end"
            | "auto_compaction_start"
            | "manual_compaction_start"
            | "queue_update" => {}
            other => self.event(
                agent.clone(),
                None,
                EventKind::Raw {
                    native_type: other.into(),
                    native: frame.clone(),
                },
            ),
        }
    }

    fn brief(&self, payload: &Value) -> Brief {
        let Some(args) = payload["parentToolCallId"]
            .as_str()
            .and_then(|id| self.task_calls.get(id))
        else {
            return Brief::Unavailable;
        };
        let index = payload["index"].as_u64().unwrap_or(0) as usize;
        let Some(task) = args["tasks"][index]["task"].as_str() else {
            return Brief::Unavailable;
        };
        match args["context"].as_str().filter(|c| !c.trim().is_empty()) {
            Some(context) => Brief::Text(format!("{context}\n\n{task}")),
            None => Brief::Text(task.to_string()),
        }
    }

    fn on_lifecycle(&mut self, payload: &Value) {
        let Some(id) = payload["id"].as_str() else {
            return;
        };
        if let Some(file) = payload["sessionFile"].as_str() {
            self.session_files.insert(file.to_string(), id.to_string());
        }
        match payload["status"].as_str().unwrap_or_default() {
            "started" | "running" => {
                if self.children.get(id).is_some_and(|c| c.handle.is_some()) {
                    return;
                }
                let handle = payload["agent"].as_str().map(str::to_string);
                self.children.entry(id.to_string()).or_default().handle = handle.clone();
                self.event(
                    AgentRef::Lead,
                    None,
                    EventKind::SubagentStarted {
                        handle,
                        native_ref: id.to_string(),
                        brief: self.brief(payload),
                    },
                );
            }
            status => {
                let usage = self.children.get(id).map(|c| c.usage.clone());
                self.event(
                    AgentRef::Lead,
                    None,
                    EventKind::SubagentEnded {
                        native_ref: id.to_string(),
                        result: Some(status.to_string()),
                        usage,
                    },
                );
            }
        }
    }

    /// The agent a gate request came from, by its session file: a subagent's is announced in
    /// its lifecycle frames, and any other is the lead's.
    fn agent_of_session(&self, session: Option<&str>) -> AgentRef {
        match session.and_then(|file| self.session_files.get(file)) {
            Some(id) => self.agent_of(id, &Value::Null),
            None => AgentRef::Lead,
        }
    }

    async fn on_ui_request(&mut self, frame: &Value) {
        if let Some(reason) = gate_refusal(frame) {
            self.end(reason);
            return;
        }
        let id = frame["id"].as_str().unwrap_or_default().to_string();
        let method = frame["method"].as_str().unwrap_or_default();
        if method == "cancel" {
            if let Some(target) = frame["targetId"].as_str() {
                lock(&self.shared).permissions.remove(target);
            }
            return;
        }
        let request = (method == "select")
            .then(|| gate_request(frame["title"].as_str().unwrap_or_default()))
            .flatten();
        let Some(request) = request else {
            if matches!(method, "select" | "confirm" | "input" | "editor" | "form") {
                let _ = self
                    .writer
                    .send(&json!({"type": "extension_ui_response", "id": id, "cancelled": true}))
                    .await;
                self.event(
                    AgentRef::Lead,
                    None,
                    EventKind::Raw {
                        native_type: format!("extension_ui_request:{method}"),
                        native: frame.clone(),
                    },
                );
            }
            return;
        };
        let agent = self.agent_of_session(request.session.as_deref());
        if !request.tool.starts_with("mcp__") && !KNOWN_TOOLS.contains(&request.tool.as_str()) {
            self.event(
                agent.clone(),
                None,
                EventKind::Notice {
                    level: NoticeLevel::Warning,
                    code: "unknown_tool".into(),
                    text: format!(
                        "oh-my-pi asked to run {:?}, which is not a tool of oh-my-pi {}; the platform decides.",
                        request.tool,
                        crate::TESTED_VERSION
                    ),
                },
            );
        }
        lock(&self.shared).permissions.insert(id.clone());
        self.event(
            agent.clone(),
            None,
            EventKind::PermissionRequested {
                id: PermissionId(id.clone()),
                tool: request.tool.clone(),
                input: request.input.clone(),
            },
        );
        self.send(AdapterOutput::Permission(PermissionRequest {
            id: PermissionId(id),
            agent,
            tool: request.tool,
            input: request.input,
        }));
    }

    async fn finish(&mut self, reason: EndReason) {
        let next = lock(&self.shared).after_interrupt.take();
        match (next, &reason) {
            (Some(text), EndReason::Interrupted) => self.prompt(&text).await,
            _ => self.end(reason),
        }
    }

    /// One frame from oh-my-pi's standard output.
    pub(crate) async fn on_frame(&mut self, frame: Value) {
        if self.ended {
            return;
        }
        match frame["type"].as_str().unwrap_or_default() {
            "ready" | "subagent_progress" => {}
            "response" => {
                if frame["id"] == STATE_REQUEST {
                    if let Some(id) = frame["data"]["sessionId"].as_str() {
                        self.session_id = id.to_string();
                    }
                } else if frame["success"] == false {
                    self.event(
                        AgentRef::Lead,
                        None,
                        EventKind::Notice {
                            level: NoticeLevel::Error,
                            code: format!(
                                "command_failed:{}",
                                frame["command"].as_str().unwrap_or_default()
                            ),
                            text: frame["error"].to_string(),
                        },
                    );
                }
            }
            "prompt_result" => {
                let reason = prompt_result_reason(&frame);
                // Quiescence (section 3.5): detached subagents can still run after the prompt.
                if frame["sessionSettled"].as_bool().unwrap_or(false)
                    || self.settled
                    || reason != EndReason::Completed
                {
                    self.finish(reason).await;
                } else {
                    self.pending = Some(reason);
                }
            }
            "session_settled" => {
                self.settled = true;
                if let Some(reason) = self.pending.take() {
                    self.finish(reason).await;
                }
            }
            "subagent_lifecycle" => self.on_lifecycle(&frame["payload"]),
            "subagent_event" => {
                let payload = &frame["payload"];
                let id = payload["id"].as_str().unwrap_or_default().to_string();
                let agent = self.agent_of(&id, payload);
                self.on_session_event(&payload["event"], &agent).await;
            }
            "extension_ui_request" => self.on_ui_request(&frame).await,
            _ => self.on_session_event(&frame, &AgentRef::Lead).await,
        }
    }
}

/// How a prompt ended, from its `prompt_result`.
pub(crate) fn prompt_result_reason(frame: &Value) -> EndReason {
    match frame["status"].as_str() {
        Some("completed") => EndReason::Completed,
        Some("aborted") => EndReason::Interrupted,
        _ => {
            let error = &frame["error"];
            match error["httpStatus"].as_i64() {
                Some(429) => EndReason::Limit { resets_at: None },
                Some(401 | 403) => EndReason::AuthRequired,
                _ => EndReason::HarnessError {
                    code: error["code"].as_str().unwrap_or("error").into(),
                    message: error["message"]
                        .as_str()
                        .map_or_else(|| error.to_string(), str::to_string),
                    retryable: error["retryable"].as_bool().unwrap_or(false),
                },
            }
        }
    }
}

/// Whether the adapter must ask for a compaction: this is the session's first request and the
/// context it reports is at or past the team's threshold.
pub(crate) fn compaction_due(
    threshold_tokens: Option<u64>,
    saw_usage: bool,
    usage: &Usage,
) -> bool {
    match threshold_tokens {
        Some(threshold) if !saw_usage => {
            usage.input_tokens + usage.cached_input_tokens >= threshold
        }
        _ => false,
    }
}

/// What a `*_compaction_end` frame reports: the compaction it committed, a warning when it
/// failed, or nothing when there was nothing to compact.
fn compaction_of(frame: &Value) -> Option<EventKind> {
    let result = &frame["result"];
    if !result.is_object() || frame["aborted"] == true {
        let error = frame["errorMessage"]
            .as_str()
            .filter(|_| frame["skipped"] != true)?;
        return Some(EventKind::Notice {
            level: NoticeLevel::Warning,
            code: "compaction_failed".into(),
            text: error.into(),
        });
    }
    Some(EventKind::Compaction {
        trigger: if frame["type"] == "manual_compaction_end" {
            CompactionTrigger::Manual
        } else {
            CompactionTrigger::Auto
        },
        tokens_before: result["tokensBefore"].as_u64(),
        tokens_after: None,
        summary: result["summary"].as_str().map(str::to_owned),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A session whose context opens above the team's threshold never crosses it, so the adapter
    /// asks for a compaction itself, once, when it sees the opening context.
    #[test]
    fn a_context_already_past_the_threshold_is_asked_to_compact() {
        let usage = |input_tokens, cached_input_tokens| Usage {
            model: None,
            input_tokens,
            output_tokens: 0,
            cached_input_tokens,
            cost_usd: None,
        };
        assert!(compaction_due(Some(30_000), false, &usage(24_000, 8_000)));
        assert!(!compaction_due(Some(30_000), false, &usage(24_000, 5_000)));
        assert!(!compaction_due(Some(30_000), true, &usage(24_000, 24_000)));
        assert!(!compaction_due(None, false, &usage(24_000, 24_000)));
    }

    /// The frames the pinned oh-my-pi sent in spike S14: a manual and an automatic compaction,
    /// one with nothing to compact, and one that failed.
    #[test]
    fn compaction_frames_map_to_the_compaction_or_a_warning() {
        let manual = json!({"type": "manual_compaction_end", "aborted": false, "result": {"summary": "OK", "shortSummary": "OK", "firstKeptEntryId": "ae13f07f", "tokensBefore": 1007}});
        assert!(matches!(
            compaction_of(&manual),
            Some(EventKind::Compaction { trigger: CompactionTrigger::Manual, tokens_before: Some(1007), tokens_after: None, summary: Some(s) }) if s == "OK"
        ));
        let auto = json!({"type": "auto_compaction_end", "action": "snapcompact", "aborted": false, "willRetry": false, "result": {"summary": "Resume prior conversation.", "tokensBefore": 60_007}});
        assert!(matches!(
            compaction_of(&auto),
            Some(EventKind::Compaction {
                trigger: CompactionTrigger::Auto,
                tokens_before: Some(60_007),
                ..
            })
        ));
        let small = json!({"type": "manual_compaction_end", "skipped": true, "aborted": false, "errorMessage": "Nothing to compact (session too small)"});
        assert!(compaction_of(&small).is_none());
        let failed = json!({"type": "auto_compaction_end", "aborted": true, "errorMessage": "provider error"});
        assert!(matches!(
            compaction_of(&failed),
            Some(EventKind::Notice { code, .. }) if code == "compaction_failed"
        ));
    }

    /// An edit's result carries the lines it removed, which its input does not; they reach the
    /// event as unified hunks. The details are oh-my-pi 19.2.1's, from a real run.
    #[test]
    fn an_edit_result_carries_its_diff_as_unified_hunks() {
        let details = json!({
            "diff": " 1|hello\n 2|steered\n-3|\n 4|again",
            "firstChangedLine": 3,
            "op": "update",
            "path": "/ws/app/hello.txt",
            "oldText": "hello\nsteered\n\nagain\n",
            "newText": "hello\nsteered\nagain\n"
        });
        assert_eq!(
            file_changes(&details),
            [FileChange {
                path: "/ws/app/hello.txt".into(),
                kind: "update".into(),
                move_path: None,
                diff: "@@ -1,4 +1,3 @@\n hello\n steered\n-\n again\n".into(),
            }]
        );

        let several = json!({
            "diff": "ignored when there are several files",
            "perFileResults": [
                {
                    "path": "/ws/app/b.rs",
                    "sourcePath": "/ws/app/a.rs",
                    "op": "update",
                    "diff": " 1|line1\n+2|first\n 2|line2\n 3|line3\n 39|line39\n-40|line40\n 41|line41\n 61|line61\n+62|added\n 62|line62"
                },
                {"path": "/ws/app/new.rs", "op": "create", "diff": "+1|fn main() {}"},
                {"path": "/ws/app/old.rs", "op": "delete", "diff": "-1|old"}
            ]
        });
        let changes = file_changes(&several);
        assert_eq!(changes.len(), 3);
        assert_eq!(
            (changes[0].path.as_str(), changes[0].move_path.as_deref()),
            ("/ws/app/a.rs", Some("/ws/app/b.rs"))
        );
        assert_eq!(
            changes[0].diff,
            concat!(
                "@@ -1,3 +1,4 @@\n line1\n+first\n line2\n line3\n",
                "@@ -39,3 +40,2 @@\n line39\n-line40\n line41\n",
                "@@ -61,2 +61,3 @@\n line61\n+added\n line62\n",
            ),
            "a jump in the numbers starts a hunk; the numbers are oh-my-pi 19.2.1's own"
        );
        let apart = json!({"path": "/ws/a", "diff": "-3|gone\n\u{2026}\n+9|new"});
        assert_eq!(
            file_changes(&apart)[0].diff,
            "@@ -3,1 +2,0 @@\n-gone\n@@ -9,0 +9,1 @@\n+new\n"
        );
        assert_eq!(
            (changes[1].kind.as_str(), changes[1].diff.as_str()),
            ("add", "fn main() {}\n")
        );
        assert_eq!(
            (changes[2].kind.as_str(), changes[2].diff.as_str()),
            ("delete", "old\n")
        );

        assert!(file_changes(&json!({"resolvedPath": "/ws/app/hello.txt"})).is_empty());
        assert!(file_changes(&json!({"path": "/x", "diff": "not numbered"})).is_empty());
    }

    #[test]
    fn tool_origins_follow_the_attached_servers() {
        let servers = vec!["gremlet".to_string(), "git_hub".to_string()];
        assert_eq!(tool_origin("bash", &servers), ToolOrigin::Builtin);
        assert_eq!(
            tool_origin("mcp__gremlet_issue_comment", &servers),
            ToolOrigin::Gremlet
        );
        assert_eq!(
            tool_origin("mcp__git_hub_list", &servers),
            ToolOrigin::Mcp("git_hub".into())
        );
    }

    #[test]
    fn an_assistant_message_keeps_its_item_ids_in_the_stream_and_in_the_files() {
        let message = json!({
            "role": "assistant", "provider": "openai-codex", "model": "gpt-6-luna",
            "timestamp": 17, "stopReason": "stop",
            "content": [{"type": "text", "text": "OK"}, {"type": "toolCall", "id": "call_1", "name": "bash", "arguments": {"command": "ls"}}],
            "usage": {"input": 10, "output": 2, "cacheRead": 5, "cacheWrite": 1, "cost": {"total": 0.25}},
        });
        let live = map_message(&message, &AgentRef::Lead, &[], false, &mut Vec::new());
        let ids: Vec<_> = live.iter().map(|e| e.item_id.clone().unwrap()).collect();
        assert_eq!(ids, ["assistant:17:0", "assistant:17:usage"]);
        assert!(
            matches!(&live[0].kind, EventKind::Message { text, is_final: true } if text == "OK")
        );
        assert!(matches!(&live[1].kind, EventKind::Usage(u)
            if u.model.as_deref() == Some("openai-codex/gpt-6-luna") && u.input_tokens == 11 && u.cached_input_tokens == 5 && u.cost_usd == Some(0.25)));
        let files = map_message(&message, &AgentRef::Lead, &[], true, &mut Vec::new());
        assert_eq!(files[1].item_id.as_deref(), Some("call_1"));
        assert!(files.iter().all(|e| e.backfilled));
    }

    #[test]
    fn a_user_message_with_a_sent_steer_is_the_steer() {
        let message = json!({"role": "user", "timestamp": 9, "content": [{"type": "text", "text": "Also say PINEAPPLE."}]});
        let mut steers = vec!["Also say PINEAPPLE.".to_string()];
        let events = map_message(&message, &AgentRef::Lead, &[], false, &mut steers);
        assert!(matches!(&events[0].kind, EventKind::SteerAccepted { .. }));
        assert_eq!(events[0].item_id.as_deref(), Some("user:9"));
        assert!(steers.is_empty());
    }

    #[test]
    fn a_refused_provider_request_ends_the_run_and_is_not_retried() {
        let refusal = json!({
            "type": "extension_ui_request", "id": "7", "method": "setStatus",
            "statusKey": GATE_REFUSAL_KEY,
            "statusText": json!({"provider": "xai-oauth", "model": "xai-oauth/grok-4.7", "expected": "openai-codex"}).to_string(),
        });
        match gate_refusal(&refusal) {
            Some(EndReason::HarnessError {
                code,
                message,
                retryable,
            }) => {
                assert_eq!(code, "provider_switch_refused");
                assert!(!retryable);
                assert!(message.contains("xai-oauth/grok-4.7"), "{message}");
                assert!(
                    message.contains("credential is for openai-codex"),
                    "{message}"
                );
            }
            other => panic!("not a refusal: {other:?}"),
        }
        let announcement = json!({"type": "extension_ui_request", "id": "1", "method": "setStatus", "statusKey": GATE_STATUS_KEY, "statusText": gate_status("openai-codex")});
        assert_eq!(gate_refusal(&announcement), None);
    }

    #[test]
    fn a_gate_request_is_read_from_its_json_title_only() {
        let title = json!({
            "gremlet_gate": GATE_VERSION, "tool": "write", "tool_call_id": "call_1",
            "input": {"path": "a.txt", "content": "x"}, "session": "/s/1/sub1.jsonl",
        })
        .to_string();
        assert_eq!(
            gate_request(&title),
            Some(GateRequest {
                tool: "write".into(),
                input: json!({"path": "a.txt", "content": "x"}),
                session: Some("/s/1/sub1.jsonl".into()),
            })
        );
        assert_eq!(gate_request("Allow tool: write\nPath: a.txt"), None);
        let other = json!({"gremlet_gate": GATE_VERSION + 1, "tool": "write"}).to_string();
        assert_eq!(gate_request(&other), None);
        let status = json!({"type": "extension_ui_request", "id": "1", "method": "setStatus", "statusKey": GATE_STATUS_KEY, "statusText": gate_status("openai-codex")});
        assert_eq!(
            gate_announcement(&status),
            Some(r#"{"gate":2,"provider":"openai-codex"}"#)
        );
        let other = json!({"type": "extension_ui_request", "id": "1", "method": "setStatus", "statusKey": "other", "statusText": "x"});
        assert_eq!(gate_announcement(&other), None);
    }

    #[test]
    fn prompt_results_map_to_end_reasons() {
        assert_eq!(
            prompt_result_reason(&json!({"status": "completed"})),
            EndReason::Completed
        );
        assert_eq!(
            prompt_result_reason(&json!({"status": "aborted"})),
            EndReason::Interrupted
        );
        assert_eq!(
            prompt_result_reason(&json!({"status": "error", "error": {"httpStatus": 429}})),
            EndReason::Limit { resets_at: None }
        );
        assert_eq!(
            prompt_result_reason(&json!({"status": "error", "error": {"httpStatus": 401}})),
            EndReason::AuthRequired
        );
    }
}
