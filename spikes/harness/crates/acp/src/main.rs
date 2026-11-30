//! Generic ACP adapter for the spike: any agent that speaks the Agent Client Protocol (v1) as
//! JSON-RPC over stdio (docs/research/harness-acp.md). Driven against oh-my-pi's `omp acp`.
//!
//! Everything the adapter needs beyond ACP is in `Launch`, the equivalent of a Zed
//! `agent_servers` entry (command, args, env), plus the omp-specific launch arguments listed in
//! `workarounds()`. With `GREMLET_SPIKE_ACP_PURE=1` those extra arguments are left out.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use async_trait::async_trait;
use futures::stream::BoxStream;
use serde_json::{json, Value};
use spike_core::owner::{OwnerKind, OwnerPath};
use spike_core::process::{JsonlChild, JsonlWriter, NativeLine};
use spike_core::*;
use tokio::sync::{mpsc, oneshot};

/// The agent server this spike drives: oh-my-pi's ACP mode.
const VERSION: &str = "19.2.1";
const PROTOCOL_VERSION: u64 = 1;

struct Acp;

fn pure() -> bool {
    std::env::var("GREMLET_SPIKE_ACP_PURE").as_deref() == Ok("1")
}

fn program(host: &Host) -> PathBuf {
    if let Ok(p) = std::env::var("GREMLET_SPIKE_ACP_COMMAND") {
        return PathBuf::from(p);
    }
    let pinned = host.home.join(".gremlet-spike/bin").join(format!("omp-{VERSION}"));
    if pinned.exists() { pinned } else { PathBuf::from("omp") }
}

/// The omp account home is shared with the omp adapter (`accounts/omp-<label>`), so that one
/// sign-in serves both adapters.
fn agent_home(account: &Account) -> PathBuf {
    match std::env::var("GREMLET_SPIKE_ACP_HOME") {
        Ok(p) => PathBuf::from(p),
        Err(_) => account.home.with_file_name(format!("omp-{}", account.label)),
    }
}

fn agent_env(home: &std::path::Path, account: &Account) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    env.insert("PI_CODING_AGENT_DIR".into(), home.to_string_lossy().into_owned());
    env.insert("PI_SKIP_VERSION_CHECK".into(), "1".into());
    if let Credential::ApiKey { key, .. } = &account.credential {
        env.insert("OPENAI_API_KEY".into(), key.0.clone());
    }
    env
}

/// The agent server command, as an ACP client's configuration holds it, for one run.
fn launch(cx: &RunCx) -> Result<ProcessSpec> {
    let sc = &cx.session;
    let mut args = vec!["acp".to_string()];
    if !pure() {
        let ext = cx.run_dir.join("ext");
        std::fs::create_dir_all(ext.join("agents"))?;
        for a in &cx.team.roster {
            std::fs::write(ext.join("agents").join(format!("{}.md", a.handle)), front_matter(a))?;
        }
        let overlay = cx.run_dir.join("overlay.yml");
        std::fs::write(&overlay, "mcp:\n  shared: false\ntools:\n  commands: false\n")?;
        let append = cx.run_dir.join("append-system-prompt.md");
        std::fs::write(&append, &cx.team.lead_instructions)?;
        args.extend(["--config".into(), overlay.to_string_lossy().into_owned(), "--no-extensions".into(), "-e".into(), ext.to_string_lossy().into_owned()]);
        args.extend(["--append-system-prompt".into(), append.to_string_lossy().into_owned()]);
        args.extend(["--approval-mode".into(), match cx.permission { PermissionMode::Ask => "always-ask".into(), PermissionMode::Bypass => "yolo".into() }]);
    }
    Ok(ProcessSpec { program: program(&sc.host), args, env: agent_env(&agent_home(&sc.account), &sc.account), cwd: Some(sc.workspace_root.clone()) })
}

fn front_matter(a: &RosterAgent) -> String {
    let mut s = format!("---\nname: {}\ndescription: {}\n", a.handle, a.description.replace('\n', " "));
    if let Some(m) = &a.model {
        s.push_str(&format!("model: {m}\n"));
    }
    if let Some(e) = &a.effort {
        s.push_str(&format!("thinking-level: {e}\n"));
    }
    if let Some(t) = &a.tools {
        s.push_str(&format!("tools: {}\n", t.join(", ")));
    }
    s.push_str("---\n");
    s.push_str(&a.instructions);
    s.push('\n');
    s
}

fn tool_origin(name: &str) -> String {
    if name.starts_with("mcp__gremlet") || name.starts_with("gremlet") {
        "gremlet".into()
    } else if let Some(rest) = name.strip_prefix("mcp__") {
        format!("mcp:{}", rest.split('_').next().unwrap_or(""))
    } else {
        "builtin".into()
    }
}

/// Text of ACP tool call content: `[{type: "content", content: {type: "text", text}}, ...]`.
fn tool_output(u: &Value) -> String {
    let text: Vec<&str> = u["content"].as_array().into_iter().flatten().filter_map(|c| c["content"]["text"].as_str().or(c["text"].as_str())).collect();
    if !text.is_empty() {
        return text.join("\n");
    }
    match &u["rawOutput"] {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        v => v.to_string(),
    }
}

fn end_reason(stop: &str) -> EndReason {
    match stop {
        "end_turn" => EndReason::Completed,
        "cancelled" => EndReason::Interrupted,
        other => EndReason::HarnessError { code: other.into(), message: format!("stopReason {other}"), retryable: false },
    }
}

fn error_reason(e: &Value) -> EndReason {
    let text = e.to_string().to_lowercase();
    if e["code"].as_i64() == Some(-32000) || text.contains("auth_required") || text.contains("unauthorized") {
        EndReason::AuthRequired
    } else if text.contains("429") || text.contains("rate limit") || text.contains("usage limit") {
        EndReason::Limit { resets_at: None }
    } else if text.contains("context") && text.contains("overflow") {
        EndReason::ContextOverflow
    } else {
        EndReason::HarnessError { code: format!("jsonrpc:{}", e["code"]), message: e["message"].as_str().unwrap_or(&e.to_string()).into(), retryable: false }
    }
}

type Reply = std::result::Result<Value, Value>;

/// An approval the agent is waiting for, with the response bodies for each answer.
struct Pending {
    id: Value,
    allow: Value,
    deny: Value,
    cancel: Value,
}

#[derive(Default)]
struct Shared {
    next_id: u64,
    pending: HashMap<u64, oneshot::Sender<Reply>>,
    /// The id of the running `session/prompt`: its response ends the run.
    prompt_id: Option<u64>,
    /// While set, `session/update`s are a `session/load` replay of history already emitted.
    replay_until: Option<u64>,
    session_id: String,
    model: Option<String>,
    running: bool,
    permissions: HashMap<String, Pending>,
}

#[derive(Clone)]
struct Rpc {
    writer: JsonlWriter,
    shared: Arc<Mutex<Shared>>,
}

impl Rpc {
    async fn call(&self, method: &str, params: Value, timeout: Duration, replay: bool) -> Result<Value> {
        let (tx, rx) = oneshot::channel();
        let id = {
            let mut s = self.shared.lock().unwrap();
            s.next_id += 1;
            let id = s.next_id;
            s.pending.insert(id, tx);
            if replay {
                s.replay_until = Some(id);
            }
            id
        };
        self.writer.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})).await?;
        match tokio::time::timeout(timeout, rx).await {
            Err(_) => bail!("{method}: no response in {timeout:?}"),
            Ok(Err(_)) => bail!("{method}: the agent exited before answering"),
            Ok(Ok(Ok(v))) => Ok(v),
            Ok(Ok(Err(e))) => Err(anyhow::anyhow!("{method} failed: {e}")),
        }
    }
    async fn request(&self, method: &str, params: Value) -> Result<Value> {
        self.call(method, params, Duration::from_secs(120), false).await
    }
    async fn notify(&self, method: &str, params: Value) -> Result<()> {
        self.writer.send(&json!({"jsonrpc": "2.0", "method": method, "params": params})).await
    }
    async fn respond(&self, id: Value, result: Value) -> Result<()> {
        self.writer.send(&json!({"jsonrpc": "2.0", "id": id, "result": result})).await
    }
    async fn respond_error(&self, id: Value, code: i64, message: &str) -> Result<()> {
        self.writer.send(&json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})).await
    }
}

/// A message or thought being streamed in chunks, emitted as one event when it ends.
struct Open {
    kind: DeltaKind,
    agent: AgentRef,
    item: String,
    text: String,
}

struct Mapper {
    rpc: Rpc,
    tx: mpsc::UnboundedSender<AdapterOutput>,
    /// Child sessions announced with subagent_update: id -> title.
    children: HashMap<String, Option<String>>,
    open: Option<Open>,
    counter: u64,
    totals: UsageTotals,
    /// The session's cumulative cost from the last usage_update; Some(0) for a new session.
    last_cost: Option<f64>,
    turn_cost: Option<f64>,
    ended: bool,
}

impl Mapper {
    fn send(&self, o: AdapterOutput) {
        let _ = self.tx.send(o);
    }
    fn event(&self, agent: AgentRef, item: Option<String>, kind: EventKind) {
        self.send(AdapterOutput::Event(Event { agent, item_id: item, backfilled: false, kind }));
    }
    fn agent_of(&self, session_id: &str) -> AgentRef {
        let main = self.rpc.shared.lock().unwrap().session_id.clone();
        if session_id.is_empty() || session_id == main {
            return AgentRef::Lead;
        }
        AgentRef::Subagent { native_ref: session_id.to_string(), handle: self.children.get(session_id).cloned().flatten() }
    }
    fn flush(&mut self, is_final: bool) {
        let Some(o) = self.open.take() else { return };
        let kind = match o.kind {
            DeltaKind::Text => EventKind::Message { text: o.text, is_final: is_final && o.agent.is_lead() },
            DeltaKind::Reasoning => EventKind::Reasoning { text: o.text },
        };
        self.event(o.agent, Some(o.item), kind);
    }

    fn end(&mut self, reason: EndReason, usage: Option<Usage>) {
        if self.ended {
            return;
        }
        self.flush(reason == EndReason::Completed);
        if let Some(u) = usage {
            self.totals.add(&u);
            self.event(AgentRef::Lead, None, EventKind::Usage(u));
        }
        self.ended = true;
        let session_id = {
            let mut s = self.rpc.shared.lock().unwrap();
            s.running = false;
            s.prompt_id = None;
            s.session_id.clone()
        };
        self.send(AdapterOutput::Ended(EndReport { reason, harness_session_id: session_id, usage: self.totals.clone() }));
    }

    async fn on_line(&mut self, v: Value) {
        let method = v["method"].as_str().map(|s| s.to_string());
        match (method, v.get("id").cloned()) {
            (Some(m), Some(id)) => self.on_request(&m, id, &v["params"]).await,
            (Some(m), None) => {
                if m == "session/update" {
                    self.on_update(&v["params"]);
                }
            }
            (None, Some(id)) => self.on_response(id.as_u64().unwrap_or(0), &v),
            (None, None) => {}
        }
    }

    fn on_response(&mut self, id: u64, v: &Value) {
        let reply: Reply = match v.get("error") {
            Some(e) if !e.is_null() => Err(e.clone()),
            _ => Ok(v["result"].clone()),
        };
        let (is_prompt, sender, model) = {
            let mut s = self.rpc.shared.lock().unwrap();
            if s.replay_until == Some(id) {
                s.replay_until = None;
            }
            (s.prompt_id == Some(id), s.pending.remove(&id), s.model.clone())
        };
        if let Some(tx) = sender {
            let _ = tx.send(reply.clone());
        }
        if !is_prompt {
            return;
        }
        match reply {
            Ok(r) => {
                // End-turn usage is the draft RFD omp implements; the cost comes from usage_update.
                let usage = r.get("usage").filter(|u| !u.is_null()).map(|u| Usage {
                    model: model.clone(),
                    input_tokens: u["inputTokens"].as_u64().unwrap_or(0) + u["cachedWriteTokens"].as_u64().unwrap_or(0),
                    output_tokens: u["outputTokens"].as_u64().unwrap_or(0),
                    cached_input_tokens: u["cachedReadTokens"].as_u64().unwrap_or(0),
                    cost_usd: self.turn_cost,
                });
                self.end(end_reason(r["stopReason"].as_str().unwrap_or("")), usage);
            }
            Err(e) => self.end(error_reason(&e), None),
        }
    }

    fn on_update(&mut self, p: &Value) {
        if self.rpc.shared.lock().unwrap().replay_until.is_some() {
            return;
        }
        let u = &p["update"];
        let agent = self.agent_of(p["sessionId"].as_str().unwrap_or(""));
        let kind = u["sessionUpdate"].as_str().unwrap_or("");
        match kind {
            "agent_message_chunk" | "agent_thought_chunk" => {
                let dk = if kind == "agent_message_chunk" { DeltaKind::Text } else { DeltaKind::Reasoning };
                let Some(text) = u["content"]["text"].as_str() else { return };
                let item = u["messageId"].as_str().map(|s| s.to_string());
                let same = self.open.as_ref().map(|o| o.kind == dk && o.agent == agent && item.as_ref().map(|i| *i == o.item).unwrap_or(true)).unwrap_or(false);
                if !same {
                    self.flush(false);
                    self.counter += 1;
                    let item = item.unwrap_or_else(|| format!("chunk-{}", self.counter));
                    self.open = Some(Open { kind: dk, agent: agent.clone(), item, text: String::new() });
                }
                let o = self.open.as_mut().unwrap();
                o.text.push_str(text);
                let d = Delta { agent, item_id: Some(o.item.clone()), kind: dk, text: text.to_string() };
                self.send(AdapterOutput::Delta(d));
            }
            "tool_call" => {
                self.flush(false);
                let name = u["name"].as_str().or(u["title"].as_str()).unwrap_or("").to_string();
                self.event(agent, u["toolCallId"].as_str().map(|s| s.into()), EventKind::ToolCall { origin: tool_origin(&name), name, input: u["rawInput"].clone() });
            }
            "tool_call_update" => {
                let status = match u["status"].as_str() {
                    Some("completed") => "ok",
                    Some("failed") => "error",
                    _ => return,
                };
                self.flush(false);
                self.event(agent, u["toolCallId"].as_str().map(|s| s.into()), EventKind::ToolResult { status: status.into(), output: tool_output(u) });
            }
            "usage_update" => {
                if let Some(c) = u["cost"]["amount"].as_f64() {
                    if self.rpc.shared.lock().unwrap().running {
                        self.turn_cost = self.last_cost.map(|prev| c - prev);
                    }
                    self.last_cost = Some(c);
                }
                self.event(agent, None, EventKind::Raw { native_type: kind.into(), native: u.clone() });
            }
            "subagent_update" => {
                let child = u["sessionId"].as_str().unwrap_or("").to_string();
                let title = u["title"].as_str().map(|s| s.to_string());
                if !self.children.contains_key(&child) {
                    self.children.insert(child.clone(), title.clone());
                    self.event(agent.clone(), None, EventKind::SubagentStarted { handle: title, native_ref: child.clone(), task: u["description"].as_str().map(|s| s.into()) });
                } else if title.is_some() {
                    self.children.insert(child.clone(), title);
                }
                if u["state"]["state"] == "idle" {
                    self.event(agent, None, EventKind::SubagentEnded { native_ref: child, result: u["state"]["stopReason"].as_str().map(|s| s.into()) });
                }
            }
            "session_message" => {
                self.flush(false);
                let text = u["content"]["text"].as_str().unwrap_or("").to_string();
                self.event(agent, u["messageId"].as_str().map(|s| s.into()), EventKind::Input { source: format!("session:{}", u["senderSessionId"].as_str().unwrap_or("unknown")), text });
            }
            "notice" => {
                let text = format!("{} {}", u["title"].as_str().unwrap_or(""), u["description"].as_str().unwrap_or("")).trim().to_string();
                self.event(agent, None, EventKind::Notice { level: u["severity"].as_str().unwrap_or("info").into(), code: "acp_notice".into(), text });
            }
            "config_option_update" => {
                if let Some(m) = model_of(&u["configOptions"]) {
                    self.rpc.shared.lock().unwrap().model = Some(m);
                }
            }
            "user_message_chunk" | "available_commands_update" | "current_mode_update" | "session_info_update" | "session_message_chunk" => {}
            _ => self.event(agent, None, EventKind::Raw { native_type: kind.into(), native: u.clone() }),
        }
    }

    async fn on_request(&mut self, method: &str, id: Value, p: &Value) {
        let (tool, input, item, pending) = match method {
            "session/request_permission" => {
                let options: Vec<(String, String)> = p["options"].as_array().into_iter().flatten().map(|o| (o["optionId"].as_str().unwrap_or("").to_string(), o["kind"].as_str().unwrap_or("").to_string())).collect();
                let pick = |kinds: [&str; 2]| kinds.iter().find_map(|k| options.iter().find(|(_, kind)| kind == k).map(|(id, _)| id.clone()));
                let cancel = json!({"outcome": {"outcome": "cancelled"}});
                let answer = |o: Option<String>| o.map(|o| json!({"outcome": {"outcome": "selected", "optionId": o}})).unwrap_or_else(|| cancel.clone());
                let tc = &p["toolCall"];
                let tool = tc["name"].as_str().or(tc["title"].as_str()).unwrap_or("").to_string();
                let pending = Pending { id: id.clone(), allow: answer(pick(["allow_once", "allow_always"])), deny: answer(pick(["reject_once", "reject_always"])), cancel };
                (tool, tc["rawInput"].clone(), tc["toolCallId"].as_str().map(|s| s.to_string()), pending)
            }
            // omp asks approval for MCP and task tools through a form elicitation, not through
            // session/request_permission: a one-field form whose choices include an approval label.
            "elicitation/create" if p["mode"] == "form" => {
                let props = p["requestedSchema"]["properties"].as_object().cloned().unwrap_or_default();
                let field = props.iter().next().map(|(k, v)| (k.clone(), v.clone()));
                let choices: Vec<String> = field.as_ref().map(|(_, v)| v["enum"].as_array().into_iter().flatten().filter_map(|c| c.as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
                let approve = choices.iter().find(|c| c.as_str() == "Approve" || c.as_str() == "Approve Once").cloned();
                let deny = choices.iter().find(|c| c.as_str() == "Deny").cloned();
                let Some(((key, schema), approve)) = field.clone().zip(approve.map(Value::from).or_else(|| (field.as_ref().map(|(_, v)| v["type"] == "boolean") == Some(true)).then(|| json!(true)))) else {
                    let _ = self.rpc.respond(id, json!({"action": "cancel"})).await;
                    self.event(self.agent_of(p["sessionId"].as_str().unwrap_or("")), None, EventKind::Notice { level: "warn".into(), code: "elicitation_cancelled".into(), text: p["message"].as_str().unwrap_or("").into() });
                    return;
                };
                let deny = match deny {
                    Some(d) => json!({"action": "accept", "content": {key.clone(): d}}),
                    None if schema["type"] == "boolean" => json!({"action": "accept", "content": {key.clone(): false}}),
                    None => json!({"action": "decline"}),
                };
                let message = p["message"].as_str().unwrap_or("").to_string();
                let tool = message.lines().next().unwrap_or("").trim_start_matches("Allow tool:").trim().to_string();
                let pending = Pending { id: id.clone(), allow: json!({"action": "accept", "content": {key: approve}}), deny, cancel: json!({"action": "cancel"}) };
                (tool, json!({"message": message}), p["toolCallId"].as_str().map(|s| s.to_string()), pending)
            }
            _ => {
                let _ = self.rpc.respond_error(id, -32601, &format!("{method} is not supported by this client")).await;
                return;
            }
        };
        self.flush(false);
        let agent = self.agent_of(p["sessionId"].as_str().unwrap_or(""));
        let pid = format!("perm-{id}");
        self.rpc.shared.lock().unwrap().permissions.insert(pid.clone(), pending);
        self.event(agent.clone(), item, EventKind::PermissionRequested { id: PermissionId(pid.clone()), tool: tool.clone(), input: p.clone() });
        self.send(AdapterOutput::Permission(PermissionRequest { id: PermissionId(pid), agent, tool, input }));
    }
}

fn model_of(options: &Value) -> Option<String> {
    options.as_array()?.iter().find(|o| o["category"] == "model")?["currentValue"].as_str().map(|s| s.to_string())
}

struct AcpSession {
    child: JsonlChild,
    rpc: Rpc,
    tx: mpsc::UnboundedSender<AdapterOutput>,
    rx: Option<mpsc::UnboundedReceiver<AdapterOutput>>,
    /// The agent advertised the `_session/steering` extension (`_meta.steering.supported`).
    steering: bool,
}

impl AcpSession {
    fn session_id(&self) -> String {
        self.rpc.shared.lock().unwrap().session_id.clone()
    }
}

#[async_trait]
impl HarnessSession for AcpSession {
    fn events(&mut self) -> BoxStream<'static, AdapterOutput> {
        Box::pin(tokio_stream::wrappers::UnboundedReceiverStream::new(self.rx.take().expect("events() is taken once")))
    }

    async fn deliver(&mut self, message: Message, mode: DeliverMode) -> Result<Delivery> {
        if !self.rpc.shared.lock().unwrap().running {
            return Ok(Delivery::NotRunning);
        }
        if mode == DeliverMode::Interrupt {
            self.interrupt().await?;
            return Ok(Delivery::NotRunning);
        }
        // ACP v1 has no steer; `_session/steering` is the extension claude-agent-acp, codex-acp, and
        // omp share. Without it the worker keeps the message for the next prompt.
        if !self.steering {
            return Ok(Delivery::NotRunning);
        }
        let r = self.rpc.request("_session/steering", json!({"sessionId": self.session_id(), "prompt": [{"type": "text", "text": message.text}]})).await?;
        if r["outcome"] != "injected" {
            return Ok(Delivery::NotRunning);
        }
        let _ = self.tx.send(AdapterOutput::Event(Event { agent: AgentRef::Lead, item_id: None, backfilled: false, kind: EventKind::SteerAccepted { text: message.text } }));
        Ok(Delivery::Accepted)
    }

    async fn interrupt(&mut self) -> Result<()> {
        let pending: Vec<Pending> = self.rpc.shared.lock().unwrap().permissions.drain().map(|(_, p)| p).collect();
        self.rpc.notify("session/cancel", json!({"sessionId": self.session_id()})).await?;
        for p in pending {
            self.rpc.respond(p.id, p.cancel).await?;
        }
        Ok(())
    }

    async fn answer_permission(&mut self, request: PermissionId, decision: PermissionDecision) -> Result<()> {
        let p = self.rpc.shared.lock().unwrap().permissions.remove(&request.0).context("unknown permission request")?;
        let body = if matches!(decision, PermissionDecision::Allow) { p.allow } else { p.deny };
        self.rpc.respond(p.id, body).await
    }

    async fn shutdown(&mut self, grace: Duration) -> Result<()> {
        self.child.shutdown(grace).await?;
        Ok(())
    }

    fn pid(&self) -> Option<u32> {
        Some(self.child.pid)
    }
}

/// Start the agent server and the reader task, and run `initialize`.
async fn connect(host: &Host, spec: &ProcessSpec, run_dir: &std::path::Path, last_cost: Option<f64>) -> Result<(JsonlChild, Rpc, mpsc::UnboundedSender<AdapterOutput>, mpsc::UnboundedReceiver<AdapterOutput>, Value)> {
    let (child, mut native) = JsonlChild::spawn(host, spec, run_dir).await?;
    let rpc = Rpc { writer: child.writer.clone(), shared: Arc::new(Mutex::new(Shared::default())) };
    let (tx, rx) = mpsc::unbounded_channel();
    let mut mapper = Mapper { rpc: rpc.clone(), tx: tx.clone(), children: HashMap::new(), open: None, counter: 0, totals: UsageTotals::default(), last_cost, turn_cost: None, ended: false };
    tokio::spawn(async move {
        loop {
            match native.recv().await {
                Some(NativeLine::Json(v)) => mapper.on_line(v).await,
                Some(NativeLine::Text(_)) => {}
                Some(NativeLine::Eof) | None => {
                    mapper.rpc.shared.lock().unwrap().pending.clear();
                    mapper.end(EndReason::HarnessError { code: "process_exited".into(), message: "the agent exited before the turn ended".into(), retryable: true }, None);
                    break;
                }
            }
        }
    });
    let init = rpc
        .call(
            "initialize",
            json!({
                "protocolVersion": PROTOCOL_VERSION,
                "clientCapabilities": {"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false, "subagents": {}, "session": {"notices": {}}, "elicitation": {"form": {}}},
                "clientInfo": {"name": "gremlet-spike", "title": "Gremlet harness spike", "version": "0.0.0"},
            }),
            Duration::from_secs(60),
            false,
        )
        .await?;
    Ok((child, rpc, tx, rx, init))
}

#[async_trait]
impl HarnessAdapter for Acp {
    fn descriptor(&self) -> HarnessDescriptor {
        HarnessDescriptor {
            name: "acp".into(),
            tested_version: VERSION.into(),
            official_client_of: vec![],
            capabilities: Capabilities {
                text_deltas: true,
                reasoning: "agent_thought_chunk when the agent sends it".into(),
                steer: "only through the _session/steering extension (not in ACP v1)".into(),
                interrupt: true,
                subagent_events: "subagent_update child sessions when the agent exposes them (omp 19.2.1 does not)".into(),
                subagent_model: false,
                subagent_tools: "not expressible in ACP".into(),
                permission_prompts: "session/request_permission; per child session when exposed".into(),
                sandbox: "not expressible in ACP".into(),
                cost_reported: true,
                limit_report: "none".into(),
                relocation: "none: no session export in ACP".into(),
            },
        }
    }

    async fn probe(&self, host: &Host) -> Result<Installation> {
        // The version is what the agent reports in initialize.agentInfo.
        let tmp = std::env::temp_dir().join("gremlet-acp-probe");
        std::fs::create_dir_all(&tmp)?;
        let mut env = BTreeMap::new();
        env.insert("PI_CODING_AGENT_DIR".into(), tmp.to_string_lossy().into_owned());
        let spec = ProcessSpec { program: program(host), args: vec!["acp".into()], env, cwd: Some(tmp.clone()) };
        let (mut child, _rpc, _tx, _rx, init) = connect(host, &spec, &tmp.join("probe-run"), None).await?;
        let _ = child.shutdown(Duration::from_secs(3)).await;
        Ok(Installation { program: spec.program, version: init["agentInfo"]["version"].as_str().unwrap_or("unknown").to_string() })
    }

    async fn account_status(&self, _host: &Host, account: &Account) -> Result<AccountStatus> {
        Ok(AccountStatus {
            signed_in: false,
            notes: vec![
                "ACP v1 has no auth state query: the auth/status RFD is a Draft. initialize only lists authMethods.".into(),
                format!("ask the harness's own adapter for account home {}", agent_home(account).display()),
            ],
            ..Default::default()
        })
    }

    fn login_command(&self, host: &Host, account: &Account) -> Result<ProcessSpec> {
        // ACP terminal auth would give the agent's own login invocation; omp's is `omp login`.
        let home = agent_home(account);
        std::fs::create_dir_all(&home)?;
        let mut env = BTreeMap::new();
        env.insert("PI_CODING_AGENT_DIR".into(), home.to_string_lossy().into_owned());
        Ok(ProcessSpec { program: program(host), args: vec!["login".into(), "openai-codex".into()], env, cwd: Some(home) })
    }

    fn session_layout(&self, _cx: &SessionCx) -> Result<SessionLayout> {
        bail!("ACP has no session export: the protocol names sessions by id only and never says where or how the agent stores them")
    }

    async fn import_session(&self, _cx: &SessionCx, _bundle: &Bundle) -> Result<ImportReport> {
        bail!("ACP has no session import: session/load and session/resume only reopen sessions the agent already has")
    }

    async fn start(&self, cx: &RunCx, input: Input) -> Result<Box<dyn HarnessSession>> {
        let sc = &cx.session;
        let spec = launch(cx)?;
        let resumed = sc.harness_session_id.clone();
        let (child, rpc, tx, rx, init) = connect(&sc.host, &spec, &cx.run_dir, if resumed.is_some() { None } else { Some(0.0) }).await?;
        let caps = &init["agentCapabilities"];
        let steering = init["_meta"]["steering"]["supported"] == true;
        if init["protocolVersion"].as_u64() != Some(PROTOCOL_VERSION) {
            bail!("the agent answered protocol version {}", init["protocolVersion"]);
        }
        let cwd = sc.workspace_root.to_string_lossy().into_owned();
        let mcp: Vec<Value> = cx.shim.iter().map(|s| json!({"name": "gremlet", "command": s.command, "args": s.args, "env": []})).collect();
        let mut params = json!({"cwd": cwd, "mcpServers": mcp});
        if caps["sessionCapabilities"]["systemPrompt"].is_object() && pure() {
            params["systemPrompt"] = json!({"mode": "append", "content": [{"type": "text", "text": cx.team.lead_instructions}]});
        }
        let force_load = std::env::var("GREMLET_SPIKE_ACP_RESUME").as_deref() == Ok("load");
        let setup = match &resumed {
            None => rpc.request("session/new", params).await?,
            Some(id) => {
                params["sessionId"] = json!(id);
                if caps["sessionCapabilities"]["resume"].is_object() && !force_load {
                    rpc.request("session/resume", params).await?
                } else if caps["loadSession"] == true {
                    rpc.call("session/load", params, Duration::from_secs(120), true).await?
                } else {
                    bail!("the agent can neither resume nor load session {id}")
                }
            }
        };
        let session_id = setup["sessionId"].as_str().map(|s| s.to_string()).or(resumed.clone()).context("no sessionId")?;
        rpc.shared.lock().unwrap().session_id = session_id.clone();
        let options = setup["configOptions"].as_array().cloned().unwrap_or_default();
        let option = |category: &str| options.iter().find(|o| o["category"] == category).and_then(|o| o["id"].as_str().map(|s| s.to_string()));
        match option("model") {
            Some(id) => {
                rpc.request("session/set_config_option", json!({"sessionId": session_id, "configId": id, "value": cx.model})).await.with_context(|| format!("selecting model {}", cx.model))?;
            }
            None => bail!("the agent offers no model config option, so model {} cannot be selected over ACP", cx.model),
        }
        rpc.shared.lock().unwrap().model = Some(cx.model.clone());
        if let (Some(effort), Some(id)) = (&cx.effort, option("thought_level")) {
            if let Err(e) = rpc.request("session/set_config_option", json!({"sessionId": session_id, "configId": id, "value": effort})).await {
                let _ = tx.send(AdapterOutput::Event(Event { agent: AgentRef::Lead, item_id: None, backfilled: false, kind: EventKind::Notice { level: "warn".into(), code: "effort_not_set".into(), text: format!("{e:#}") } }));
            }
        }
        let Input::Prompt(text) = input;
        let id = {
            let mut s = rpc.shared.lock().unwrap();
            s.next_id += 1;
            s.prompt_id = Some(s.next_id);
            s.running = true;
            s.next_id
        };
        rpc.writer.send(&json!({"jsonrpc": "2.0", "id": id, "method": "session/prompt", "params": {"sessionId": session_id, "prompt": [{"type": "text", "text": text}]}})).await?;
        Ok(Box::new(AcpSession { child, rpc, tx, rx: Some(rx), steering }))
    }

    async fn backfill(&self, _cx: &SessionCx, _emitted: &EmittedIndex) -> Result<Vec<Event>> {
        bail!("ACP exposes no session files; the ACP substitute is a session/load replay, which this spike does not implement")
    }
}

impl SpikeProfile for Acp {
    fn accounts(&self) -> Vec<AccountSpec> {
        vec![AccountSpec { label: "sub", provider: "openai", key_env: None }]
    }
    fn models(&self, _credential: &Credential) -> Models {
        Models { smallest: "openai-codex/gpt-6-luna".into(), alternate: "openai-codex/gpt-6.1-terra".into(), effort: Some("low".into()) }
    }
    fn workarounds(&self) -> Vec<Workaround> {
        if pure() {
            return vec![];
        }
        vec![Workaround {
            tests: &["*"],
            text: "omp launch arguments outside ACP: roster files through -e, lead instructions through --append-system-prompt, --approval-mode, and a --config overlay (ACP has no roster, and omp 19.2.1 does not advertise sessionCapabilities.systemPrompt)",
        }]
    }
    fn shell_tool_names(&self) -> Vec<&'static str> {
        vec!["bash"]
    }
    fn owner_paths(&self, host: &Host) -> Vec<OwnerPath> {
        let o = host.home.join(".omp");
        let a = o.join("agent");
        let mut v = vec![OwnerPath { path: o.clone(), kind: OwnerKind::Volatile }];
        for p in ["config.yml", "models.yml", "agents", "extensions", "AGENTS.md", "SYSTEM.md"] {
            v.push(OwnerPath { path: a.join(p), kind: OwnerKind::Config });
        }
        v.push(OwnerPath { path: o.join("plugins/omp-plugins.lock.json"), kind: OwnerKind::Config });
        v.push(OwnerPath { path: o.join("marketplaces.json"), kind: OwnerKind::Config });
        v.push(OwnerPath { path: a.join("agent.db"), kind: OwnerKind::CredentialStore });
        v
    }
}

fn main() {
    spike_core::cli::main(Box::new(Acp))
}
