//! Claude Code's stream-json output and its session files, mapped to the contract's outputs.
//! The live stream and backfill share [`map_record`], so that both give an item the same id: a
//! text or thinking block is `<message id>:<block index>`, a tool call and its result are the
//! tool-use id.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gremlet_harness::process::NativeLine;
use gremlet_harness::{
    AdapterOutput, AgentRef, Brief, CompactionTrigger, Delta, DeltaKind, EndReason, EndReport,
    Event, EventKind, FileChange, InputSource, LimitWindow, NoticeLevel, PermissionId,
    PermissionRequest, RESUME_REFUSED, RestoreOutcome, RestoreVia, ToolOrigin, ToolStatus, Usage,
    UsageTotals,
};
use serde_json::Value;
use tokio::sync::mpsc;

/// How long a run waits, after a result, for the compaction it asked for or for a steer sent
/// after one, measured from the last line Claude Code wrote: a compaction that never comes must
/// not hold the run (D69).
pub(crate) const COMPACTION_WAIT: Duration = Duration::from_secs(300);

/// What the session and the stream reader both see.
#[derive(Default)]
pub(crate) struct Shared {
    /// A turn is running, so a message is read by it rather than starting a new one.
    pub turn_active: bool,
    /// Tool inputs of pending permission prompts, which an allow answer must echo.
    pub pending_inputs: BTreeMap<String, Value>,
    /// Steer texts sent and not yet seen back in the stream.
    pub steers: Vec<String>,
    /// Interrupts that carried a message: the aborted turn is followed by the message's turn.
    pub interrupts_with_message: usize,
    /// Compactions asked for and not yet begun: `/compact` runs after the turn that asked for
    /// it, so that turn's result does not end the run.
    pub compacts_asked: usize,
}

pub(crate) fn tool_origin(name: &str) -> ToolOrigin {
    let Some(rest) = name.strip_prefix("mcp__") else {
        return ToolOrigin::Builtin;
    };
    match rest.split("__").next().unwrap_or_default() {
        "gremlet" => ToolOrigin::Gremlet,
        server => ToolOrigin::Mcp(server.to_string()),
    }
}

pub(crate) fn text_of(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(items) => items
            .iter()
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn string(v: &Value) -> Option<String> {
    v.as_str().map(str::to_string)
}

/// One transcript-shaped record, a stream line or a session-file line, as events: the text,
/// thinking, and tool calls of an assistant message, and the tool results of a user message.
pub(crate) fn map_record(record: &Value, agent: &AgentRef, backfilled: bool) -> Vec<Event> {
    let event = |item_id: Option<String>, kind: EventKind| Event {
        agent: agent.clone(),
        item_id,
        backfilled,
        kind,
    };
    let blocks = record["message"]["content"].as_array();
    let mut out = Vec::new();
    match record["type"].as_str() {
        Some("assistant") => {
            let id = record["message"]["id"].as_str().unwrap_or_default();
            for (i, block) in blocks.into_iter().flatten().enumerate() {
                let item = Some(format!("{id}:{i}"));
                match block["type"].as_str() {
                    Some("text") => out.push(event(
                        item,
                        EventKind::Message {
                            text: block["text"].as_str().unwrap_or_default().into(),
                            is_final: false,
                        },
                    )),
                    Some("thinking") => {
                        let text = block["thinking"].as_str().unwrap_or_default();
                        if !text.is_empty() {
                            out.push(event(item, EventKind::Reasoning { text: text.into() }));
                        }
                    }
                    Some("tool_use") => {
                        let name = block["name"].as_str().unwrap_or_default().to_string();
                        out.push(event(
                            string(&block["id"]),
                            EventKind::ToolCall {
                                origin: tool_origin(&name),
                                name,
                                input: block["input"].clone(),
                            },
                        ));
                    }
                    _ => {}
                }
            }
        }
        Some("user") => {
            let results = blocks
                .into_iter()
                .flatten()
                .filter(|block| block["type"] == "tool_result")
                .count();
            for block in blocks.into_iter().flatten() {
                if block["type"] != "tool_result" {
                    continue;
                }
                let status = if block["is_error"].as_bool().unwrap_or(false) {
                    ToolStatus::Error
                } else {
                    ToolStatus::Ok
                };
                out.push(event(
                    string(&block["tool_use_id"]),
                    EventKind::ToolResult {
                        status,
                        output: text_of(&block["content"]),
                        duration_ms: None,
                        changes: if results == 1 {
                            file_changes(record)
                        } else {
                            Vec::new()
                        },
                    },
                ));
            }
        }
        _ => {}
    }
    out
}

/// The file an `Edit`, `MultiEdit` or `Write` changed, from the record's `tool_use_result` (in
/// the stream) or `toolUseResult` (in the session file), which belongs to the record's one tool
/// result. Its `structuredPatch` numbers the hunks, which the call's input (`old_string`,
/// `new_string`) does not; a new file's text is its `content`.
fn file_changes(record: &Value) -> Vec<FileChange> {
    let result = match &record["tool_use_result"] {
        Value::Object(_) => &record["tool_use_result"],
        _ => &record["toolUseResult"],
    };
    let Some(path) = result["filePath"].as_str() else {
        return Vec::new();
    };
    let change = |kind: &str, diff: String| {
        FileChange::within_limit(vec![FileChange {
            path: path.to_owned(),
            kind: kind.into(),
            move_path: None,
            diff,
        }])
    };
    if result["type"] == "create" {
        return result["content"]
            .as_str()
            .map(|content| change("add", content.to_owned()))
            .unwrap_or_default();
    }
    let hunks: Vec<(u64, u64, Vec<String>)> = result["structuredPatch"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|hunk| {
            let lines = hunk["lines"]
                .as_array()?
                .iter()
                .filter_map(|line| line.as_str().map(str::to_owned))
                .collect();
            Some((
                hunk["oldStart"].as_u64()?,
                hunk["newStart"].as_u64()?,
                lines,
            ))
        })
        .collect();
    if hunks.is_empty() {
        return Vec::new();
    }
    change("update", FileChange::unified(&hunks))
}

/// The control request whose answer is the session's usage before this process's first turn:
/// on a resumed session Claude Code restores the cumulative cost of the earlier processes.
pub(crate) const USAGE_BASE_REQUEST: &str = "gremlet-usage-base";

/// What Claude Code says when it is asked to resume a session it does not have.
const NO_CONVERSATION: &str = "No conversation found with session ID";

fn usage_of(message: &Value) -> Usage {
    usage_from(&message["usage"], string(&message["model"]))
}

/// A message's usage: an `assistant` record carries the snapshot taken when the message
/// started, so its output tokens are only the first few; `message_delta` carries the final one.
fn usage_from(u: &Value, model: Option<String>) -> Usage {
    let n = |k: &str| u[k].as_u64().unwrap_or(0);
    Usage {
        model,
        input_tokens: n("input_tokens") + n("cache_creation_input_tokens"),
        output_tokens: n("output_tokens"),
        cached_input_tokens: n("cache_read_input_tokens"),
        cost_usd: None,
    }
}

fn is_tool_result(record: &Value) -> bool {
    record["message"]["content"]
        .as_array()
        .is_some_and(|a| a.iter().any(|b| b["type"] == "tool_result"))
}

/// Turns the live stream into outputs and decides when the run is over: at a `result` with no
/// background subagent left (section 3.5).
pub(crate) struct Mapper {
    shared: Arc<Mutex<Shared>>,
    tx: mpsc::UnboundedSender<AdapterOutput>,
    session_id: String,
    /// Roster handle per tool-use id of an `Agent` call.
    handles: BTreeMap<String, String>,
    /// Tool-use id of the `Agent` call per subagent task id.
    tasks: BTreeMap<String, String>,
    background: BTreeSet<String>,
    /// Usage per (agent, message id), emitted once the message is complete.
    usage: BTreeMap<(String, String), (AgentRef, Usage)>,
    emitted_usage: BTreeSet<(String, String)>,
    /// The message each agent is streaming, with its model, from `message_start`.
    open: BTreeMap<String, (String, Option<String>)>,
    /// Messages that started streaming and whose final usage has not arrived yet.
    streaming: BTreeSet<(String, String)>,
    /// The sum of the emitted usages; the cost is set when the run ends.
    totals: UsageTotals,
    /// The session's cumulative cost as of the latest `result`.
    cost: Option<f64>,
    /// The session's cumulative cost before this process's first turn: zero for a new session,
    /// the answer to [`USAGE_BASE_REQUEST`] for a resumed one, unknown until it arrives.
    cost_base: Option<f64>,
    /// Whether the process was started to resume a session.
    resumed: bool,
    /// The lead's latest text, held until it is known whether it ends the run.
    pending: Option<Event>,
    ended: bool,
    /// The compiled bundle's hash when the run's settings carry the hook that restores the
    /// standing context after a compaction (D69).
    pub(crate) restore_hash: Option<String>,
    /// A compaction whose summary, the synthetic user message after the boundary, may follow.
    compaction: Option<EventKind>,
    /// The restore hook ran for the compaction under way.
    restored: bool,
    /// A compaction happened since the last result: a steer sent after it starts the next turn
    /// once the compaction's own result is in.
    compacted_since_result: bool,
    /// A result left the run going for a compaction or a steer after one, and no turn has
    /// started since: [`pump`] ends the run when nothing comes within its wait.
    waiting: bool,
    /// The run was asked to stop: a result ends it instead of waiting.
    stop_asked: bool,
}

/// Feeds Claude Code's lines to the mapper until standard output closes. A stop reaches a run
/// that waits for a compaction, and a wait with nothing written ends the run (D69).
pub(crate) async fn pump(
    mut lines: mpsc::UnboundedReceiver<NativeLine>,
    mut stops: mpsc::UnboundedReceiver<()>,
    mut mapper: Mapper,
    wait: Duration,
) {
    loop {
        let waiting = mapper.waiting();
        tokio::select! {
            line = lines.recv() => match line {
                Some(NativeLine::Json(v)) => mapper.on_line(v),
                Some(NativeLine::Text(t)) => mapper.on_text(t),
                Some(NativeLine::Eof) | None => break,
            },
            Some(()) = stops.recv() => mapper.stop(),
            () = tokio::time::sleep(wait), if waiting => mapper.give_up_waiting(),
        }
    }
    mapper.end(EndReason::HarnessError {
        code: "process_exited".into(),
        message: "the harness process exited before the run ended".into(),
        retryable: true,
    });
}

fn agent_key(agent: &AgentRef) -> String {
    match agent {
        AgentRef::Lead => "lead".into(),
        AgentRef::Subagent { native_ref, .. } => native_ref.clone(),
    }
}

impl Mapper {
    pub(crate) fn new(
        shared: Arc<Mutex<Shared>>,
        tx: mpsc::UnboundedSender<AdapterOutput>,
        session_id: String,
        resumed: bool,
    ) -> Self {
        Self {
            shared,
            tx,
            session_id,
            handles: BTreeMap::new(),
            tasks: BTreeMap::new(),
            background: BTreeSet::new(),
            usage: BTreeMap::new(),
            emitted_usage: BTreeSet::new(),
            open: BTreeMap::new(),
            streaming: BTreeSet::new(),
            totals: UsageTotals::default(),
            cost: None,
            resumed,
            cost_base: (!resumed).then_some(0.0),
            pending: None,
            ended: false,
            restore_hash: None,
            compaction: None,
            restored: false,
            compacted_since_result: false,
            waiting: false,
            stop_asked: false,
        }
    }

    /// Emits the compaction with its summary, then the restore its hook delivered.
    fn flush_compaction(&mut self, summary: Option<String>) {
        let Some(mut kind) = self.compaction.take() else {
            return;
        };
        if let EventKind::Compaction { summary: s, .. } = &mut kind {
            *s = summary;
        }
        self.event(AgentRef::Lead, None, kind);
        if let Some(hash) = self.restore_hash.clone().filter(|_| self.restored) {
            self.event(
                AgentRef::Lead,
                None,
                EventKind::ContextRestored {
                    hash,
                    outcome: RestoreOutcome::InForce,
                    via: RestoreVia::Hook,
                },
            );
        }
        self.restored = false;
    }

    fn shared(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn waiting(&self) -> bool {
        self.waiting && !self.ended
    }

    fn agent(&self, line: &Value) -> AgentRef {
        match line["parent_tool_use_id"].as_str() {
            None => AgentRef::Lead,
            Some(id) => AgentRef::Subagent {
                native_ref: id.to_string(),
                handle: string(&line["subagent_type"]).or_else(|| self.handles.get(id).cloned()),
            },
        }
    }

    fn flush_pending(&mut self, is_final: bool) {
        if let Some(mut event) = self.pending.take() {
            if let EventKind::Message { is_final: f, .. } = &mut event.kind {
                *f = is_final;
            }
            let _ = self.tx.send(AdapterOutput::Event(event));
        }
    }

    fn emit(&mut self, event: Event) {
        let holds = matches!(event.kind, EventKind::Message { .. }) && event.agent.is_lead();
        let continues = !matches!(
            event.kind,
            EventKind::Usage(_)
                | EventKind::Limit(_)
                | EventKind::Notice { .. }
                | EventKind::Raw { .. }
        );
        if continues {
            self.flush_pending(false);
        }
        if holds {
            self.pending = Some(event);
        } else {
            let _ = self.tx.send(AdapterOutput::Event(event));
        }
    }

    fn event(&mut self, agent: AgentRef, item_id: Option<String>, kind: EventKind) {
        self.emit(Event {
            agent,
            item_id,
            backfilled: false,
            kind,
        });
    }

    /// Emits the usage of every message that is complete. While the run goes on, a message still
    /// streaming waits for its `message_delta`; at the end, what is known is emitted.
    fn flush_usage(&mut self, keep_open: Option<&(String, String)>) {
        let ending = keep_open.is_none();
        let ready: Vec<(String, String)> = self
            .usage
            .keys()
            .filter(|k| {
                Some(*k) != keep_open
                    && !self.emitted_usage.contains(*k)
                    && (ending || !self.streaming.contains(*k))
            })
            .cloned()
            .collect();
        for key in ready {
            self.emit_usage(key);
        }
    }

    fn emit_usage(&mut self, key: (String, String)) {
        if self.emitted_usage.contains(&key) {
            return;
        }
        if let Some((agent, usage)) = self.usage.get(&key).cloned() {
            self.emitted_usage.insert(key);
            self.totals.add(&usage);
            self.event(agent, None, EventKind::Usage(usage));
        }
    }

    pub(crate) fn end(&mut self, reason: EndReason) {
        if self.ended {
            return;
        }
        self.flush_pending(reason == EndReason::Completed);
        self.flush_usage(None);
        self.totals.cost_usd = self
            .cost
            .zip(self.cost_base)
            .map(|(cost, base)| (cost - base).max(0.0));
        self.ended = true;
        self.shared().turn_active = false;
        let _ = self.tx.send(AdapterOutput::Ended(EndReport {
            reason,
            harness_session_id: self.session_id.clone(),
            usage: self.totals.clone(),
        }));
    }

    pub(crate) fn on_text(&mut self, text: String) {
        self.event(
            AgentRef::Lead,
            None,
            EventKind::Raw {
                native_type: "stdout_text".into(),
                native: Value::String(text),
            },
        );
    }

    pub(crate) fn on_line(&mut self, line: Value) {
        if self.ended {
            return;
        }
        if let Some(id) = line["session_id"].as_str() {
            self.session_id = id.to_string();
        }
        let kind = line["type"].as_str().unwrap_or_default().to_string();
        let subtype = line["subtype"].as_str().unwrap_or_default().to_string();
        if self.compaction.is_some() {
            if kind == "user" && line["isSynthetic"] == true {
                self.flush_compaction(Some(text_of(&line["message"]["content"])));
                return;
            }
            self.flush_compaction(None);
        }
        match (kind.as_str(), subtype.as_str()) {
            ("stream_event", _) => self.on_delta(&line),
            ("assistant", _) => self.on_assistant(&line),
            ("user", _) => self.on_user(&line),
            ("system", "task_started") => {
                let tool_use = line["tool_use_id"].as_str().unwrap_or_default().to_string();
                let handle = string(&line["subagent_type"]);
                if let Some(h) = &handle {
                    self.handles.insert(tool_use.clone(), h.clone());
                }
                if let Some(task) = line["task_id"].as_str() {
                    self.background.insert(task.into());
                    self.tasks.insert(task.into(), tool_use.clone());
                }
                let brief = string(&line["prompt"])
                    .or_else(|| string(&line["description"]))
                    .map_or(Brief::Unavailable, Brief::Text);
                self.event(
                    AgentRef::Lead,
                    Some(format!("task:{tool_use}")),
                    EventKind::SubagentStarted {
                        handle,
                        native_ref: tool_use,
                        brief,
                    },
                );
            }
            ("system", "task_notification") => {
                let tool_use = line["tool_use_id"].as_str().unwrap_or_default().to_string();
                if let Some(task) = line["task_id"].as_str() {
                    self.background.remove(task);
                }
                self.event(
                    AgentRef::Lead,
                    Some(format!("task-end:{tool_use}")),
                    EventKind::SubagentEnded {
                        native_ref: tool_use,
                        result: string(&line["summary"]),
                        usage: None,
                    },
                );
            }
            ("system", "background_tasks_changed") => {
                self.background = line["tasks"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|t| string(&t["task_id"]))
                    .collect();
            }
            (
                "system",
                "init" | "status" | "thinking_tokens" | "task_progress" | "task_updated"
                | "hook_started",
            ) => {}
            ("system", "hook_response") if line["hook_name"] == "SessionStart:compact" => {
                self.restored = true;
            }
            ("system", "compact_boundary") => {
                self.compacted_since_result = true;
                let meta = &line["compact_metadata"];
                self.compaction = Some(EventKind::Compaction {
                    trigger: if meta["trigger"] == "manual" {
                        CompactionTrigger::Manual
                    } else {
                        CompactionTrigger::Auto
                    },
                    tokens_before: meta["pre_tokens"].as_u64(),
                    tokens_after: meta["post_tokens"].as_u64(),
                    summary: None,
                });
            }
            ("system", "api_retry") => self.event(
                AgentRef::Lead,
                None,
                EventKind::Notice {
                    level: NoticeLevel::Warning,
                    code: "api_retry".into(),
                    text: line.to_string(),
                },
            ),
            ("rate_limit_event", _) => {
                let info = &line["rate_limit_info"];
                self.event(
                    AgentRef::Lead,
                    None,
                    EventKind::Limit(LimitWindow {
                        name: info["rateLimitType"].as_str().unwrap_or("unknown").into(),
                        used_fraction: info["utilization"].as_f64(),
                        resets_at: info["resetsAt"].as_i64().map(|t| t.to_string()),
                        status: string(&info["status"]),
                    }),
                );
            }
            ("result", _) => self.on_result(&line),
            ("control_request", _) => self.on_control_request(&line),
            ("control_response", _) => {
                let response = &line["response"];
                if response["request_id"] == USAGE_BASE_REQUEST && response["subtype"] == "success"
                {
                    self.cost_base = Some(
                        response["response"]["session"]["total_cost_usd"]
                            .as_f64()
                            .unwrap_or(0.0),
                    );
                }
            }
            _ => self.event(
                AgentRef::Lead,
                None,
                EventKind::Raw {
                    native_type: format!("{kind}:{subtype}"),
                    native: line,
                },
            ),
        }
    }

    fn on_delta(&mut self, line: &Value) {
        let ev = &line["event"];
        match ev["type"].as_str() {
            Some("message_start") => {
                let agent = agent_key(&self.agent(line));
                let id = ev["message"]["id"].as_str().unwrap_or_default().to_string();
                self.streaming.insert((agent.clone(), id.clone()));
                self.open
                    .insert(agent, (id, string(&ev["message"]["model"])));
                return;
            }
            Some("message_delta") => {
                let agent = self.agent(line);
                let Some((id, model)) = self.open.remove(&agent_key(&agent)) else {
                    return;
                };
                let key = (agent_key(&agent), id);
                self.streaming.remove(&key);
                if !self.emitted_usage.contains(&key) {
                    self.usage
                        .insert(key.clone(), (agent, usage_from(&ev["usage"], model)));
                    self.emit_usage(key);
                }
                return;
            }
            Some("content_block_delta") => {}
            _ => return,
        }
        let (kind, text) = match ev["delta"]["type"].as_str() {
            Some("text_delta") => (DeltaKind::Text, ev["delta"]["text"].as_str()),
            Some("thinking_delta") => (DeltaKind::Reasoning, ev["delta"]["thinking"].as_str()),
            _ => return,
        };
        if let Some(text) = text {
            let _ = self.tx.send(AdapterOutput::Delta(Delta {
                agent: self.agent(line),
                item_id: None,
                kind,
                text: text.into(),
            }));
        }
    }

    fn on_assistant(&mut self, line: &Value) {
        let agent = self.agent(line);
        let key = (
            agent_key(&agent),
            line["message"]["id"]
                .as_str()
                .unwrap_or_default()
                .to_string(),
        );
        self.usage
            .entry(key.clone())
            .or_insert_with(|| (agent.clone(), usage_of(&line["message"])));
        self.flush_usage(Some(&key));
        for event in map_record(line, &agent, false) {
            self.emit(event);
        }
        if let Some(code) = line["error"].as_str() {
            self.event(
                agent,
                None,
                EventKind::Notice {
                    level: NoticeLevel::Error,
                    code: code.into(),
                    text: text_of(&line["message"]["content"]),
                },
            );
        }
    }

    fn on_user(&mut self, line: &Value) {
        let agent = self.agent(line);
        if is_tool_result(line) {
            for event in map_record(line, &agent, false) {
                self.emit(event);
            }
            return;
        }
        if !agent.is_lead() {
            return;
        }
        let text = text_of(&line["message"]["content"]);
        let item = string(&line["uuid"]);
        let steer = {
            let mut shared = self.shared();
            let found = shared.steers.iter().position(|s| text.contains(s.as_str()));
            found.map(|pos| shared.steers.remove(pos))
        };
        if steer.is_some() {
            self.waiting = false;
            self.event(AgentRef::Lead, item, EventKind::SteerAccepted { text });
        } else if text.contains("[Request interrupted") {
            self.event(
                AgentRef::Lead,
                None,
                EventKind::Notice {
                    level: NoticeLevel::Info,
                    code: "interrupted".into(),
                    text,
                },
            );
        } else {
            self.event(
                AgentRef::Lead,
                item,
                EventKind::Input {
                    source: InputSource::Trigger,
                    text,
                },
            );
        }
    }

    /// The run's tokens are the sum of its messages' usage: `modelUsage` is cumulative over the
    /// session, earlier processes included when it was resumed. Its cost is the difference of
    /// the session's cumulative cost from before the first turn (section 13).
    fn on_result(&mut self, line: &Value) {
        if let Some(cost) = line["total_cost_usd"].as_f64() {
            self.cost = Some(cost);
        }
        let terminal = line["terminal_reason"].as_str().unwrap_or_default();
        if terminal.starts_with("aborted") {
            let resume = {
                let mut shared = self.shared();
                let resume = shared.interrupts_with_message > 0;
                if resume {
                    shared.interrupts_with_message -= 1;
                }
                resume
            };
            if !resume {
                self.end(EndReason::Interrupted);
            }
            return;
        }
        let is_error = line["is_error"].as_bool().unwrap_or(false) || line["subtype"] != "success";
        if is_error {
            let message = line["result"].as_str().unwrap_or_default().to_string();
            let status = line["api_error_status"].as_i64();
            // A resume of a session Claude Code does not have is its startup error: a result
            // with the refusal in `errors`, before any turn.
            let refusal = line["errors"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .chain([message.as_str()])
                .find(|text| text.contains(NO_CONVERSATION))
                .filter(|_| self.resumed)
                .map(str::to_owned);
            let reason = match (status, refusal) {
                (Some(429), _) => EndReason::Limit { resets_at: None },
                (Some(401 | 403), _) => EndReason::AuthRequired,
                (_, Some(message)) => EndReason::HarnessError {
                    code: RESUME_REFUSED.into(),
                    message,
                    retryable: false,
                },
                _ if message.contains("Not logged in") => EndReason::AuthRequired,
                _ if message.contains("prompt is too long") => EndReason::ContextOverflow,
                _ => EndReason::HarnessError {
                    code: format!(
                        "{}:{terminal}",
                        line["subtype"].as_str().unwrap_or_default()
                    ),
                    message,
                    retryable: status.is_some_and(|s| s >= 500),
                },
            };
            self.end(reason);
            return;
        }
        let more = {
            let mut shared = self.shared();
            let asked = shared.compacts_asked > 0;
            shared.compacts_asked = shared.compacts_asked.saturating_sub(1);
            !self.stop_asked
                && (asked || (self.compacted_since_result && !shared.steers.is_empty()))
        };
        self.compacted_since_result = false;
        self.waiting = more && self.background.is_empty();
        if self.background.is_empty() && !more {
            self.end(if self.stop_asked {
                EndReason::Interrupted
            } else {
                EndReason::Completed
            });
        } else {
            self.flush_pending(false);
        }
    }

    /// The run was asked to stop. A run waiting for a compaction has no turn to interrupt, so
    /// it ends here; otherwise the interrupted turn's result ends it.
    pub(crate) fn stop(&mut self) {
        self.stop_asked = true;
        if self.waiting {
            self.end(EndReason::Interrupted);
        }
    }

    /// Nothing came within the wait after a result that left the run going: the compaction or
    /// the steer it waited for is not coming, and the run ends with what it has.
    pub(crate) fn give_up_waiting(&mut self) {
        if !self.waiting {
            return;
        }
        self.event(
            AgentRef::Lead,
            None,
            EventKind::Notice {
                level: NoticeLevel::Warning,
                code: "compaction_not_performed".into(),
                text: "Claude Code did not perform the compaction the run asked for".into(),
            },
        );
        self.end(EndReason::Completed);
    }

    fn on_control_request(&mut self, line: &Value) {
        let request = &line["request"];
        if request["subtype"] != "can_use_tool" {
            self.event(
                AgentRef::Lead,
                None,
                EventKind::Raw {
                    native_type: format!(
                        "control_request:{}",
                        request["subtype"].as_str().unwrap_or_default()
                    ),
                    native: line.clone(),
                },
            );
            return;
        }
        let id = line["request_id"].as_str().unwrap_or_default().to_string();
        let tool = request["tool_name"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let input = request["input"].clone();
        self.shared()
            .pending_inputs
            .insert(id.clone(), input.clone());
        let agent = match request["agent_id"].as_str() {
            Some(task) => {
                let native_ref = self.tasks.get(task).cloned().unwrap_or_else(|| task.into());
                AgentRef::Subagent {
                    handle: self.handles.get(&native_ref).cloned(),
                    native_ref,
                }
            }
            None => AgentRef::Lead,
        };
        let id = PermissionId(id);
        self.event(
            agent.clone(),
            string(&request["tool_use_id"]).map(|t| format!("permission:{t}")),
            EventKind::PermissionRequested {
                id: id.clone(),
                tool: tool.clone(),
                input: input.clone(),
            },
        );
        let _ = self.tx.send(AdapterOutput::Permission(PermissionRequest {
            id,
            agent,
            tool,
            input,
        }));
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// An `Edit`'s result numbers its hunks, which the call's input does not, and a `Write` of a
    /// new file carries its text; both reach the event, from the stream and from the session file.
    /// The records are Claude Code 2.1.286's, from a real run.
    #[test]
    fn an_edit_or_write_result_carries_its_change() {
        let edit = json!({
            "type": "user",
            "message": {"content": [{"type": "tool_result", "tool_use_id": "t1", "content": "The file has been updated.", "is_error": false}]},
            "tool_use_result": {
                "filePath": "/ws/app/hello.txt", "oldString": "hello", "newString": "hello\nsteered",
                "originalFile": "hello",
                "structuredPatch": [{"oldStart": 1, "oldLines": 1, "newStart": 1, "newLines": 2,
                    "lines": ["-hello", "\\ No newline at end of file", "+hello", "+steered", "\\ No newline at end of file"]}]
            }
        });
        let changes = |record: &Value| match &map_record(record, &AgentRef::Lead, false)[0].kind {
            EventKind::ToolResult { changes, .. } => changes.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(
            changes(&edit),
            [FileChange {
                path: "/ws/app/hello.txt".into(),
                kind: "update".into(),
                move_path: None,
                diff: "@@ -1,1 +1,2 @@\n-hello\n\\ No newline at end of file\n+hello\n+steered\n\\ No newline at end of file\n".into(),
            }]
        );
        let mut backfilled = edit.clone();
        backfilled["toolUseResult"] = backfilled["tool_use_result"].take();
        assert_eq!(changes(&backfilled), changes(&edit));

        let write = json!({
            "type": "user",
            "message": {"content": [{"type": "tool_result", "tool_use_id": "t2", "content": "File created", "is_error": false}]},
            "tool_use_result": {"type": "create", "filePath": "/ws/app/new.txt", "content": "hello", "structuredPatch": [], "originalFile": null}
        });
        assert_eq!(
            changes(&write)
                .first()
                .map(|c| (c.kind.as_str(), c.diff.as_str())),
            Some(("add", "hello"))
        );
        let read = json!({
            "type": "user",
            "message": {"content": [{"type": "tool_result", "tool_use_id": "t3", "content": "a.txt", "is_error": false}]},
            "tool_use_result": {"type": "text", "file": {"filePath": "/ws/app/a.txt"}}
        });
        assert!(changes(&read).is_empty());
    }

    fn run(lines: Vec<Value>) -> (Vec<AdapterOutput>, Arc<Mutex<Shared>>) {
        let shared = Arc::new(Mutex::new(Shared {
            turn_active: true,
            ..Default::default()
        }));
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut mapper = Mapper::new(shared.clone(), tx, "s-1".into(), false);
        for line in lines {
            mapper.on_line(line);
        }
        drop(mapper);
        let mut out = Vec::new();
        while let Ok(o) = rx.try_recv() {
            out.push(o);
        }
        (out, shared)
    }

    fn events(out: &[AdapterOutput]) -> Vec<&Event> {
        out.iter()
            .filter_map(|o| match o {
                AdapterOutput::Event(e) => Some(e),
                _ => None,
            })
            .collect()
    }

    fn assistant(id: &str, parent: Option<&str>, content: Value) -> Value {
        json!({"type": "assistant", "parent_tool_use_id": parent, "session_id": "s-1",
            "message": {"id": id, "model": "claude-haiku", "content": content,
                "usage": {"input_tokens": 10, "cache_creation_input_tokens": 5, "cache_read_input_tokens": 100, "output_tokens": 7}}})
    }

    fn result(cost: f64) -> Value {
        json!({"type": "result", "subtype": "success", "is_error": false, "session_id": "s-1", "result": "done",
            "total_cost_usd": cost, "modelUsage": {"claude-haiku": {"inputTokens": 20, "cacheCreationInputTokens": 10, "cacheReadInputTokens": 200, "outputTokens": 14}}})
    }

    /// D69 (spike S14 on 2.1.286): the restore hook runs before the boundary and the summary
    /// follows it as a synthetic user message; the compaction carries the sizes and the summary,
    /// then the restore the hook delivered.
    #[test]
    fn a_compaction_reports_its_sizes_summary_and_the_hooks_restore() {
        let shared = Arc::new(Mutex::new(Shared {
            turn_active: true,
            ..Default::default()
        }));
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut mapper = Mapper::new(shared, tx, "s-1".into(), false);
        mapper.restore_hash = Some("ab12".into());
        for line in [
            json!({"type": "system", "subtype": "status", "status": "compacting"}),
            json!({"type": "system", "subtype": "hook_started", "hook_name": "SessionStart:compact"}),
            json!({"type": "system", "subtype": "hook_response", "hook_name": "SessionStart:compact", "output": "{}"}),
            json!({"type": "system", "subtype": "compact_boundary", "compact_metadata": {"trigger": "auto", "pre_tokens": 190_012, "post_tokens": 829}}),
            json!({"type": "user", "isSynthetic": true, "message": {"role": "user", "content": "Summary:\nThe earlier turns."}}),
        ] {
            mapper.on_line(line);
        }
        drop(mapper);
        let mut kinds = Vec::new();
        while let Ok(AdapterOutput::Event(event)) = rx.try_recv() {
            kinds.push(event.kind);
        }
        assert!(
            matches!(
                &kinds[..],
                [
                    EventKind::Compaction {
                        trigger: CompactionTrigger::Auto,
                        tokens_before: Some(190_012),
                        tokens_after: Some(829),
                        summary: Some(summary),
                    },
                    EventKind::ContextRestored {
                        hash,
                        outcome: RestoreOutcome::InForce,
                        via: RestoreVia::Hook,
                    },
                ] if summary.contains("The earlier turns") && hash == "ab12"
            ),
            "{kinds:?}"
        );
    }

    #[test]
    fn a_turn_maps_to_deltas_tool_pairs_usage_and_one_final_message() {
        let (out, shared) = run(vec![
            json!({"type": "system", "subtype": "init", "session_id": "s-1"}),
            json!({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": "Run"}}}),
            assistant(
                "m1",
                None,
                json!([{"type": "tool_use", "id": "t1", "name": "Bash", "input": {"command": "ls"}}]),
            ),
            json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "t1", "content": "a.txt", "is_error": false}]}}),
            assistant(
                "m2",
                None,
                json!([{"type": "text", "text": "There is a.txt."}]),
            ),
            result(0.0123),
        ]);
        assert!(
            matches!(&out[0], AdapterOutput::Delta(d) if d.text == "Run" && d.kind == DeltaKind::Text)
        );
        let evs = events(&out);
        let call = evs
            .iter()
            .find(|e| matches!(e.kind, EventKind::ToolCall { .. }))
            .unwrap();
        let res = evs
            .iter()
            .find(|e| matches!(e.kind, EventKind::ToolResult { .. }))
            .unwrap();
        assert_eq!(call.item_id.as_deref(), Some("t1"));
        assert_eq!(res.item_id.as_deref(), Some("t1"));
        assert!(matches!(
            &call.kind,
            EventKind::ToolCall {
                origin: ToolOrigin::Builtin,
                ..
            }
        ));
        let finals: Vec<_> = evs
            .iter()
            .filter_map(|e| match &e.kind {
                EventKind::Message { text, is_final } => Some((text.as_str(), *is_final)),
                _ => None,
            })
            .collect();
        assert_eq!(finals, [("There is a.txt.", true)]);
        let usages = evs
            .iter()
            .filter(|e| matches!(e.kind, EventKind::Usage(_)))
            .count();
        assert_eq!(usages, 2);
        let AdapterOutput::Ended(end) = out.last().unwrap() else {
            panic!("no end")
        };
        assert_eq!(end.reason, EndReason::Completed);
        assert_eq!(end.harness_session_id, "s-1");
        assert_eq!(end.usage.model_requests, 2);
        assert_eq!(end.usage.input_tokens, 30);
        assert_eq!(end.usage.cached_input_tokens, 200);
        assert_eq!(end.usage.cost_usd, Some(0.0123));
        assert!(!shared.lock().unwrap().turn_active);
    }

    #[test]
    fn a_background_subagent_is_attributed_and_holds_the_end_until_it_reports() {
        let (out, _) = run(vec![
            assistant(
                "m1",
                None,
                json!([{"type": "tool_use", "id": "a1", "name": "Agent", "input": {"subagent_type": "g-scout"}}]),
            ),
            json!({"type": "system", "subtype": "task_started", "tool_use_id": "a1", "task_id": "k1", "subagent_type": "g-scout", "prompt": "Say your tag."}),
            assistant(
                "m2",
                None,
                json!([{"type": "text", "text": "Waiting for g-scout."}]),
            ),
            result(0.01),
            assistant(
                "m3",
                Some("a1"),
                json!([{"type": "text", "text": "SCOUT-TAG"}]),
            ),
            json!({"type": "system", "subtype": "task_notification", "tool_use_id": "a1", "task_id": "k1", "summary": "SCOUT-TAG"}),
            assistant(
                "m4",
                None,
                json!([{"type": "text", "text": "g-scout says SCOUT-TAG."}]),
            ),
            result(0.02),
        ]);
        let evs = events(&out);
        let started = evs.iter().find_map(|e| match &e.kind {
            EventKind::SubagentStarted {
                handle,
                native_ref,
                brief,
            } => Some((handle.clone(), native_ref.clone(), brief.clone())),
            _ => None,
        });
        assert_eq!(
            started,
            Some((
                Some("g-scout".into()),
                "a1".into(),
                Brief::Text("Say your tag.".into())
            ))
        );
        let sub = evs
            .iter()
            .find(|e| matches!(&e.kind, EventKind::Message { text, .. } if text == "SCOUT-TAG"))
            .unwrap();
        assert_eq!(sub.agent.handle(), Some("g-scout"));
        let ends = out
            .iter()
            .filter(|o| matches!(o, AdapterOutput::Ended(_)))
            .count();
        assert_eq!(ends, 1);
        let lead_messages: Vec<_> = evs
            .iter()
            .filter(|e| e.agent.is_lead())
            .filter_map(|e| match &e.kind {
                EventKind::Message { text, is_final } => Some((text.as_str(), *is_final)),
                _ => None,
            })
            .collect();
        assert_eq!(
            lead_messages,
            [
                ("Waiting for g-scout.", false),
                ("g-scout says SCOUT-TAG.", true)
            ]
        );
    }

    #[test]
    fn a_permission_prompt_becomes_a_request_attributed_to_its_agent() {
        let (out, shared) = run(vec![
            json!({"type": "system", "subtype": "task_started", "tool_use_id": "a1", "task_id": "k1", "subagent_type": "g-scout"}),
            json!({"type": "control_request", "request_id": "r1", "request": {"subtype": "can_use_tool", "tool_name": "Bash", "input": {"command": "touch x"}, "tool_use_id": "t9", "agent_id": "k1"}}),
        ]);
        let request = out
            .iter()
            .find_map(|o| match o {
                AdapterOutput::Permission(p) => Some(p),
                _ => None,
            })
            .unwrap();
        assert_eq!(request.id, PermissionId("r1".into()));
        assert_eq!(request.tool, "Bash");
        assert_eq!(request.agent.handle(), Some("g-scout"));
        assert!(
            matches!(&request.agent, AgentRef::Subagent { native_ref, .. } if native_ref == "a1")
        );
        assert_eq!(
            shared.lock().unwrap().pending_inputs["r1"],
            json!({"command": "touch x"})
        );
    }

    /// D69: `/compact` runs after the turn that asked for it, so that turn's result keeps the run
    /// going; a steer sent once the context is restored runs after the compaction's own result,
    /// and the run ends with the steer's turn.
    #[test]
    fn an_asked_compaction_and_a_steer_after_it_keep_the_run_going() {
        let shared = Arc::new(Mutex::new(Shared {
            turn_active: true,
            compacts_asked: 1,
            ..Default::default()
        }));
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut mapper = Mapper::new(shared.clone(), tx, "s-1".into(), false);
        let ended = |rx: &mut mpsc::UnboundedReceiver<AdapterOutput>| {
            let mut ended = false;
            while let Ok(output) = rx.try_recv() {
                ended |= matches!(output, AdapterOutput::Ended(_));
            }
            ended
        };
        mapper.on_line(result(0.01));
        assert!(!ended(&mut rx), "the asking turn's result ended the run");
        mapper.on_line(json!({"type": "system", "subtype": "compact_boundary", "compact_metadata": {"trigger": "manual", "pre_tokens": 23_000}}));
        assert_eq!(shared.lock().unwrap().compacts_asked, 0);
        shared.lock().unwrap().steers.push("Now quote.".into());
        mapper.on_line(result(0.02));
        assert!(
            !ended(&mut rx),
            "the compaction's result ended the run before the steer ran"
        );
        mapper.on_line(json!({"type": "user", "uuid": "u2", "message": {"content": "Now quote."}}));
        mapper.on_line(result(0.03));
        assert!(ended(&mut rx), "the steer's turn did not end the run");
    }

    /// The ways out of a run that waits for a compaction it asked for (D69): each ends it.
    struct Waiting {
        lines: mpsc::UnboundedSender<NativeLine>,
        stops: mpsc::UnboundedSender<()>,
        out: mpsc::UnboundedReceiver<AdapterOutput>,
    }

    /// A run whose turn asked for a compaction and ended: the turn's result leaves it waiting.
    fn waiting(wait: Duration) -> Waiting {
        let shared = Arc::new(Mutex::new(Shared {
            turn_active: true,
            compacts_asked: 1,
            ..Default::default()
        }));
        let (tx, out) = mpsc::unbounded_channel();
        let (lines, line_rx) = mpsc::unbounded_channel();
        let (stops, stop_rx) = mpsc::unbounded_channel();
        let mapper = Mapper::new(shared, tx, "s-1".into(), false);
        tokio::spawn(pump(line_rx, stop_rx, mapper, wait));
        lines.send(NativeLine::Json(result(0.01))).unwrap();
        Waiting { lines, stops, out }
    }

    impl Waiting {
        async fn ended(&mut self) -> (EndReport, Vec<EventKind>) {
            let mut kinds = Vec::new();
            loop {
                let output = tokio::time::timeout(Duration::from_secs(5), self.out.recv())
                    .await
                    .expect("the run ends")
                    .expect("an output");
                match output {
                    AdapterOutput::Ended(report) => return (report, kinds),
                    AdapterOutput::Event(event) => kinds.push(event.kind),
                    _ => {}
                }
            }
        }

        async fn still_running(&mut self) {
            tokio::time::sleep(Duration::from_millis(50)).await;
            while let Ok(output) = self.out.try_recv() {
                assert!(
                    !matches!(output, AdapterOutput::Ended(_)),
                    "the run ended early"
                );
            }
        }
    }

    #[tokio::test]
    async fn a_run_waiting_for_a_compaction_ends_when_the_process_exits() {
        let mut run = waiting(Duration::from_secs(60));
        run.still_running().await;
        run.lines.send(NativeLine::Eof).unwrap();
        let (report, _) = run.ended().await;
        assert!(
            matches!(&report.reason, EndReason::HarnessError { code, .. } if code == "process_exited"),
            "{report:?}"
        );
    }

    #[tokio::test]
    async fn a_run_waiting_for_a_compaction_ends_when_the_compaction_turn_errors() {
        let mut run = waiting(Duration::from_secs(60));
        run.lines
            .send(NativeLine::Json(json!({"type": "result", "subtype": "error_during_execution", "is_error": true, "result": "compaction failed"})))
            .unwrap();
        let (report, _) = run.ended().await;
        assert!(
            matches!(report.reason, EndReason::HarnessError { .. }),
            "{report:?}"
        );
    }

    #[tokio::test]
    async fn a_run_waiting_for_a_compaction_ends_when_claude_code_skips_it() {
        let mut run = waiting(Duration::from_secs(60));
        run.still_running().await;
        run.lines.send(NativeLine::Json(result(0.02))).unwrap();
        let (report, _) = run.ended().await;
        assert_eq!(report.reason, EndReason::Completed);
    }

    #[tokio::test]
    async fn a_run_waiting_for_a_compaction_ends_when_nothing_comes() {
        let mut run = waiting(Duration::from_millis(100));
        let (report, kinds) = run.ended().await;
        assert_eq!(report.reason, EndReason::Completed);
        assert!(
            kinds.iter().any(|k| matches!(k, EventKind::Notice { code, .. } if code == "compaction_not_performed")),
            "{kinds:?}"
        );
    }

    #[tokio::test]
    async fn a_stop_ends_a_run_waiting_for_a_compaction_at_once() {
        let mut run = waiting(Duration::from_secs(60));
        run.still_running().await;
        run.stops.send(()).unwrap();
        let (report, _) = run.ended().await;
        assert_eq!(report.reason, EndReason::Interrupted);
    }

    #[tokio::test]
    async fn a_stop_before_the_asking_turn_ends_keeps_the_run_from_waiting() {
        let shared = Arc::new(Mutex::new(Shared {
            turn_active: true,
            compacts_asked: 1,
            ..Default::default()
        }));
        let (tx, mut out) = mpsc::unbounded_channel();
        let mut mapper = Mapper::new(shared, tx, "s-1".into(), false);
        mapper.stop();
        mapper.on_line(result(0.01));
        let mut reason = None;
        while let Ok(output) = out.try_recv() {
            if let AdapterOutput::Ended(report) = output {
                reason = Some(report.reason);
            }
        }
        assert_eq!(reason, Some(EndReason::Interrupted));
    }

    #[test]
    fn a_steer_seen_back_is_acknowledged() {
        let shared = Arc::new(Mutex::new(Shared {
            turn_active: true,
            steers: vec!["Also say PINEAPPLE.".into()],
            ..Default::default()
        }));
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut mapper = Mapper::new(shared.clone(), tx, "s".into(), false);
        mapper.on_line(
            json!({"type": "user", "uuid": "u1", "message": {"content": "Also say PINEAPPLE."}}),
        );
        let AdapterOutput::Event(e) = rx.try_recv().unwrap() else {
            panic!()
        };
        assert!(matches!(e.kind, EventKind::SteerAccepted { .. }));
        assert!(shared.lock().unwrap().steers.is_empty());
    }

    #[test]
    fn an_aborted_turn_ends_interrupted_unless_a_message_follows_it() {
        let aborted = json!({"type": "result", "subtype": "error_during_execution", "is_error": true, "terminal_reason": "aborted_tools"});
        let (out, _) = run(vec![aborted.clone()]);
        assert!(
            matches!(out.last(), Some(AdapterOutput::Ended(e)) if e.reason == EndReason::Interrupted)
        );

        let shared = Arc::new(Mutex::new(Shared {
            turn_active: true,
            interrupts_with_message: 1,
            ..Default::default()
        }));
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut mapper = Mapper::new(shared.clone(), tx, "s".into(), false);
        mapper.on_line(aborted);
        assert!(rx.try_recv().is_err());
        assert!(shared.lock().unwrap().turn_active);
    }

    #[test]
    fn errors_map_to_end_reasons() {
        let error = |status: i64, text: &str| json!({"type": "result", "subtype": "error_during_execution", "is_error": true, "api_error_status": status, "result": text});
        for (line, reason) in [
            (
                error(429, "rate limited"),
                EndReason::Limit { resets_at: None },
            ),
            (error(401, "unauthorized"), EndReason::AuthRequired),
            (error(400, "prompt is too long"), EndReason::ContextOverflow),
            (
                error(0, "Not logged in · Please run /login"),
                EndReason::AuthRequired,
            ),
        ] {
            let (out, _) = run(vec![line]);
            assert!(matches!(out.last(), Some(AdapterOutput::Ended(e)) if e.reason == reason));
        }
    }

    #[test]
    fn a_resume_of_a_session_it_does_not_have_ends_as_a_refused_resume() {
        let refusal = json!({"type": "result", "subtype": "error_during_execution", "is_error": true,
            "errors": ["No conversation found with session ID: 01a2"]});
        let out = mapped(true, vec![refusal.clone()]);
        let [AdapterOutput::Ended(end)] = out.as_slice() else {
            panic!("the refusal is the only output: {out:?}");
        };
        assert_eq!(
            end.reason,
            EndReason::HarnessError {
                code: RESUME_REFUSED.into(),
                message: "No conversation found with session ID: 01a2".into(),
                retryable: false,
            }
        );
        let out = mapped(false, vec![refusal]);
        assert!(
            matches!(out.last(), Some(AdapterOutput::Ended(end))
                if matches!(&end.reason, EndReason::HarnessError { code, .. } if code != RESUME_REFUSED)),
            "a new session was not resumed, so nothing was refused: {out:?}"
        );
    }

    #[test]
    fn mcp_tools_name_their_origin() {
        assert_eq!(
            tool_origin("mcp__gremlet__issue_comment"),
            ToolOrigin::Gremlet
        );
        assert_eq!(
            tool_origin("mcp__github__search"),
            ToolOrigin::Mcp("github".into())
        );
        assert_eq!(tool_origin("Read"), ToolOrigin::Builtin);
    }

    fn mapped(resumed: bool, lines: Vec<Value>) -> Vec<AdapterOutput> {
        let shared = Arc::new(Mutex::new(Shared {
            turn_active: true,
            ..Default::default()
        }));
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut mapper = Mapper::new(shared, tx, "s-1".into(), resumed);
        for line in lines {
            mapper.on_line(line);
        }
        drop(mapper);
        let mut out = Vec::new();
        while let Ok(o) = rx.try_recv() {
            out.push(o);
        }
        out
    }

    fn streamed(id: &str, parent: Option<&str>, output: u64) -> Vec<Value> {
        vec![
            json!({"type": "stream_event", "parent_tool_use_id": parent, "event": {"type": "message_start",
                "message": {"id": id, "model": "claude-haiku", "usage": {"input_tokens": 10, "output_tokens": 1}}}}),
            assistant(
                id,
                parent,
                json!([{"type": "text", "text": format!("from {id}")}]),
            ),
            json!({"type": "stream_event", "parent_tool_use_id": parent, "event": {"type": "message_delta",
                "usage": {"input_tokens": 10, "cache_creation_input_tokens": 165, "cache_read_input_tokens": 23489, "output_tokens": output}}}),
        ]
    }

    fn usages(out: &[AdapterOutput]) -> Vec<(String, u64)> {
        events(out)
            .iter()
            .filter_map(|e| match &e.kind {
                EventKind::Usage(u) => Some((format!("{:?}", e.agent.is_lead()), u.output_tokens)),
                _ => None,
            })
            .collect()
    }

    fn cumulative(cost: f64) -> Value {
        json!({"type": "result", "subtype": "success", "is_error": false, "session_id": "s-1", "result": "done",
            "total_cost_usd": cost, "modelUsage": {"claude-haiku": {"inputTokens": 999, "outputTokens": 9999}}})
    }

    /// A message's usage is the final one of its `message_delta`, not the snapshot the
    /// `assistant` record carries; the run's tokens are the sum of its messages, never the
    /// session's cumulative `modelUsage`.
    #[test]
    fn usage_is_each_messages_final_count_and_the_run_total_is_their_sum() {
        let mut lines = streamed("m1", None, 192);
        lines.extend(streamed("m2", None, 417));
        lines.push(cumulative(0.02));
        let out = mapped(false, lines);
        assert_eq!(usages(&out), [("true".into(), 192), ("true".into(), 417)]);
        let AdapterOutput::Ended(end) = out.last().unwrap() else {
            panic!("no end")
        };
        assert_eq!(end.usage.model_requests, 2);
        assert_eq!(end.usage.output_tokens, 609);
        assert_eq!(end.usage.input_tokens, 350);
        assert_eq!(end.usage.cached_input_tokens, 46978);
        assert_eq!(end.usage.cost_usd, Some(0.02));
    }

    /// On a resumed session the cumulative cost includes the earlier processes: the run's cost
    /// is the difference from the base `get_usage` reported before the first turn, and unknown
    /// without it.
    #[test]
    fn a_resumed_runs_cost_is_the_difference_from_the_sessions_base() {
        let base = json!({"type": "control_response", "response": {"subtype": "success",
            "request_id": USAGE_BASE_REQUEST, "response": {"session": {"total_cost_usd": 0.0177993}}}});
        let mut lines = vec![base];
        lines.extend(streamed("m1", None, 40));
        lines.push(cumulative(0.0206193));
        let out = mapped(true, lines.clone());
        let AdapterOutput::Ended(end) = out.last().unwrap() else {
            panic!("no end")
        };
        assert!(
            (end.usage.cost_usd.unwrap() - 0.00282).abs() < 1e-9,
            "{:?}",
            end.usage
        );
        assert_eq!(end.usage.output_tokens, 40);
        let out = mapped(true, lines[1..].to_vec());
        let AdapterOutput::Ended(end) = out.last().unwrap() else {
            panic!("no end")
        };
        assert_eq!(end.usage.cost_usd, None, "no base, no cost");
        assert_eq!(end.usage.output_tokens, 40);
    }

    /// A subagent's message arriving while the lead's is still streaming does not emit the
    /// lead's usage early with the snapshot.
    #[test]
    fn a_streaming_message_waits_for_its_final_usage_while_a_subagent_speaks() {
        let lead = streamed("m1", None, 300);
        let mut lines = lead[..2].to_vec();
        lines.extend(streamed("k1", Some("t1"), 50));
        lines.push(lead[2].clone());
        lines.push(cumulative(0.01));
        let out = mapped(false, lines);
        assert_eq!(usages(&out), [("false".into(), 50), ("true".into(), 300)]);
    }
}
