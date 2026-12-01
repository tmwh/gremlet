//! Codex CLI adapter for the spike: `codex app-server`, JSON-RPC over stdio
//! (docs/research/harness-codex-cli.md, section 4).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use async_trait::async_trait;
use futures::stream::BoxStream;
use serde_json::{json, Value};
use spike_core::owner::{OwnerKind, OwnerPath};
use spike_core::process::{run_capture, JsonlChild, JsonlWriter, NativeLine};
use spike_core::*;
use tokio::sync::{mpsc, oneshot};

const VERSION: &str = "0.172.0";

struct Codex;

fn program(host: &Host) -> PathBuf {
    if let Ok(p) = std::env::var("GREMLET_SPIKE_CODEX") {
        return PathBuf::from(p);
    }
    let pinned = host.home.join(".codex/packages/standalone/releases").join(format!("{VERSION}-aarch64-apple-darwin/bin/codex"));
    if pinned.exists() { pinned } else { PathBuf::from("codex") }
}

/// The managed configuration Gremlet writes into an account home (section 3.2): nothing of the
/// member's, the login kept as a file in the home (or only in memory for an API key).
fn write_managed_config(account: &Account) -> Result<()> {
    std::fs::create_dir_all(&account.home)?;
    let store = if account.credential.is_api_key() { "ephemeral" } else { "file" };
    let text = format!(
        "# Written by the Gremlet harness spike. Managed: do not edit.\ncli_auth_credentials_store = \"{store}\"\ncheck_for_update_on_startup = false\nnotify = []\n\n[analytics]\nenabled = false\n"
    );
    std::fs::write(account.home.join("config.toml"), text)?;
    Ok(())
}

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value>>>>>;

#[derive(Clone)]
struct Rpc {
    writer: JsonlWriter,
    pending: Pending,
    next: Arc<AtomicU64>,
}

impl Rpc {
    async fn call(&self, method: &str, params: Value, timeout: Duration) -> Result<Value> {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, tx);
        self.writer.send(&json!({"id": id, "method": method, "params": params})).await?;
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(r)) => r,
            Ok(Err(_)) => bail!("{method}: the app-server exited"),
            Err(_) => bail!("{method}: no response in {timeout:?}"),
        }
    }
    async fn notify(&self, method: &str, params: Option<Value>) -> Result<()> {
        let mut m = json!({"method": method});
        if let Some(p) = params {
            m["params"] = p;
        }
        self.writer.send(&m).await
    }
    async fn respond(&self, id: Value, result: Value) -> Result<()> {
        self.writer.send(&json!({"id": id, "result": result})).await
    }
}

fn fail_pending(pending: &Pending) {
    for (_, tx) in pending.lock().unwrap().drain() {
        let _ = tx.send(Err(anyhow!("app-server exited")));
    }
}

#[derive(Default)]
struct Shared {
    lead: String,
    active_turn: Option<String>,
    /// permission id -> (json-rpc id, kind of response)
    permissions: HashMap<String, (Value, &'static str)>,
}

struct Mapper {
    shared: Arc<Mutex<Shared>>,
    tx: mpsc::UnboundedSender<AdapterOutput>,
    children: HashMap<String, (Option<String>, Option<String>)>,
    active_children: HashSet<String>,
    lead_model: Option<String>,
    lead_done: Option<EndReason>,
    totals: UsageTotals,
    steers: Vec<String>,
    ended: bool,
    home: PathBuf,
}

fn item_tool(item: &Value) -> Option<(String, String, Value)> {
    let ty = item["type"].as_str()?;
    Some(match ty {
        "commandExecution" => ("shell".into(), "builtin".into(), json!({"command": item["command"], "cwd": item["cwd"]})),
        "fileChange" => ("apply_patch".into(), "builtin".into(), item["changes"].clone()),
        "mcpToolCall" => {
            let server = item["server"].as_str().unwrap_or("");
            (format!("{server}.{}", item["tool"].as_str().unwrap_or("")), if server == "gremlet" { "gremlet".into() } else { format!("mcp:{server}") }, item["arguments"].clone())
        }
        "dynamicToolCall" => (item["tool"].as_str().unwrap_or("dynamic").into(), "builtin".into(), item["arguments"].clone()),
        "collabAgentToolCall" => (format!("agent.{}", item["tool"].as_str().unwrap_or("")), "builtin".into(), json!({"prompt": item["prompt"], "receivers": item["receiverThreadIds"]})),
        "webSearch" => ("web_search".into(), "builtin".into(), json!({"query": item["query"]})),
        "imageView" => ("view_image".into(), "builtin".into(), json!({"path": item["path"]})),
        _ => return None,
    })
}

fn item_output(item: &Value) -> String {
    match item["type"].as_str().unwrap_or("") {
        "commandExecution" => item["aggregatedOutput"].as_str().unwrap_or("").to_string(),
        "mcpToolCall" => {
            let r = &item["result"]["content"];
            let text: Vec<&str> = r.as_array().into_iter().flatten().filter_map(|c| c["text"].as_str()).collect();
            if text.is_empty() { item["error"].to_string() } else { text.join("\n") }
        }
        _ => item["status"].to_string(),
    }
}

impl Mapper {
    fn send(&self, o: AdapterOutput) {
        let _ = self.tx.send(o);
    }
    fn agent(&self, thread: &str) -> AgentRef {
        if thread == self.shared.lock().unwrap().lead || thread.is_empty() {
            return AgentRef::Lead;
        }
        let handle = self.children.get(thread).and_then(|c| c.0.clone());
        AgentRef::Subagent { native_ref: thread.to_string(), handle }
    }
    fn event(&self, agent: AgentRef, item: Option<String>, kind: EventKind) {
        self.send(AdapterOutput::Event(Event { agent, item_id: item, backfilled: false, kind }));
    }
    fn maybe_end(&mut self) {
        if self.ended {
            return;
        }
        if let Some(reason) = self.lead_done.clone() {
            if self.active_children.is_empty() || reason != EndReason::Completed {
                self.ended = true;
                let sid = self.shared.lock().unwrap().lead.clone();
                self.shared.lock().unwrap().active_turn = None;
                self.send(AdapterOutput::Ended(EndReport { reason, harness_session_id: sid, usage: self.totals.clone() }));
            }
        }
    }
    fn end_now(&mut self, reason: EndReason) {
        self.lead_done = Some(reason);
        self.active_children.clear();
        self.maybe_end();
    }

    fn on_request(&mut self, id: Value, method: &str, p: &Value) {
        let thread = p["threadId"].as_str().unwrap_or("");
        let agent = self.agent(thread);
        let (tool, input, kind): (String, Value, &'static str) = match method {
            "item/commandExecution/requestApproval" => ("shell".into(), json!({"command": p["command"], "cwd": p["cwd"], "reason": p["reason"]}), "decision"),
            "item/fileChange/requestApproval" => ("apply_patch".into(), json!({"reason": p["reason"], "grantRoot": p["grantRoot"]}), "decision"),
            "item/permissions/requestApproval" => ("permissions".into(), p["permissions"].clone(), "permissions"),
            "mcpServer/elicitation/request" => (format!("mcp:{}", p["serverName"].as_str().unwrap_or("")), p.clone(), "elicitation"),
            "execCommandApproval" | "applyPatchApproval" => (method.into(), p.clone(), "legacy"),
            _ => {
                self.event(AgentRef::Lead, None, EventKind::Raw { native_type: format!("server_request:{method}"), native: p.clone() });
                return;
            }
        };
        let pid = format!("{}", id);
        self.shared.lock().unwrap().permissions.insert(pid.clone(), (id, kind));
        let item = p["itemId"].as_str().map(|s| s.to_string());
        self.event(agent.clone(), item, EventKind::PermissionRequested { id: PermissionId(pid.clone()), tool: tool.clone(), input: input.clone() });
        self.send(AdapterOutput::Permission(PermissionRequest { id: PermissionId(pid), agent, tool, input }));
    }

    fn on_notification(&mut self, method: &str, p: &Value) {
        if self.ended {
            return;
        }
        let thread = p["threadId"].as_str().unwrap_or("").to_string();
        match method {
            "item/started" | "item/completed" => {
                let item = &p["item"];
                let agent = self.agent(&thread);
                let id = item["id"].as_str().map(|s| s.to_string());
                let ty = item["type"].as_str().unwrap_or("");
                let started = method == "item/started";
                match ty {
                    "userMessage" if started => {
                        let text: String = item["content"].as_array().into_iter().flatten().filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n");
                        if let Some(pos) = self.steers.iter().position(|s| text.contains(s.as_str())) {
                            self.steers.remove(pos);
                            self.event(agent, id, EventKind::SteerAccepted { text });
                        } else {
                            self.event(agent, id, EventKind::Input { source: if thread.is_empty() || self.agent(&thread).is_lead() { "trigger".into() } else { "subagent_task".into() }, text });
                        }
                    }
                    "agentMessage" if !started => {
                        self.event(agent, id, EventKind::Message { text: item["text"].as_str().unwrap_or("").into(), is_final: item["phase"] == "final_answer" });
                    }
                    "reasoning" if !started => {
                        let text: Vec<String> = item["summary"].as_array().into_iter().flatten().filter_map(|s| s.as_str().map(|x| x.to_string()).or(s["text"].as_str().map(|x| x.to_string()))).collect();
                        if !text.is_empty() {
                            self.event(agent, id, EventKind::Reasoning { text: text.join("\n") });
                        }
                    }
                    "subAgentActivity" if !started => {
                        let child = item["agentThreadId"].as_str().unwrap_or("").to_string();
                        let task_name = item["agentPath"].as_str().and_then(|p| p.rsplit('/').next()).map(|s| s.to_string());
                        match item["kind"].as_str() {
                            Some("started") => {
                                let handle = child_role(&self.home, &child).or(task_name);
                                self.children.insert(child.clone(), (handle.clone(), item["model"].as_str().map(|s| s.into())));
                                self.event(agent, id, EventKind::SubagentStarted { handle, native_ref: child, task: None });
                            }
                            Some("completed") | Some("failed") | Some("interrupted") => {
                                self.event(agent, id, EventKind::SubagentEnded { native_ref: child, result: None });
                            }
                            _ => {}
                        }
                    }
                    _ => {
                        if let Some((name, origin, input)) = item_tool(item) {
                            if started {
                                self.event(agent, id, EventKind::ToolCall { name, origin, input });
                            } else {
                                let status = item["status"].as_str().unwrap_or("completed").to_string();
                                self.event(agent, id, EventKind::ToolResult { status, output: item_output(item) });
                            }
                        } else if !started {
                            self.event(agent, id, EventKind::Raw { native_type: format!("item:{ty}"), native: item.clone() });
                        }
                    }
                }
            }
            "item/agentMessage/delta" => {
                let agent = self.agent(&thread);
                self.send(AdapterOutput::Delta(Delta { agent, item_id: p["itemId"].as_str().map(|s| s.into()), kind: DeltaKind::Text, text: p["delta"].as_str().unwrap_or("").into() }));
            }
            "item/reasoning/summaryTextDelta" | "item/reasoning/textDelta" => {
                let agent = self.agent(&thread);
                self.send(AdapterOutput::Delta(Delta { agent, item_id: p["itemId"].as_str().map(|s| s.into()), kind: DeltaKind::Reasoning, text: p["delta"].as_str().unwrap_or("").into() }));
            }
            "thread/tokenUsage/updated" => {
                let agent = self.agent(&thread);
                let last = &p["tokenUsage"]["last"];
                let cached = last["cachedInputTokens"].as_u64().unwrap_or(0);
                let model = if agent.is_lead() { self.lead_model.clone() } else { self.children.get(&thread).and_then(|c| c.1.clone()) };
                let u = Usage {
                    model,
                    input_tokens: last["inputTokens"].as_u64().unwrap_or(0).saturating_sub(cached),
                    output_tokens: last["outputTokens"].as_u64().unwrap_or(0),
                    cached_input_tokens: cached,
                    cost_usd: None,
                };
                self.totals.add(&u);
                self.event(agent, None, EventKind::Usage(u));
            }
            "account/rateLimits/updated" => {
                let rl = &p["rateLimits"];
                for w in ["primary", "secondary"] {
                    if rl[w].is_object() {
                        self.event(
                            AgentRef::Lead,
                            None,
                            EventKind::Limit(LimitWindow {
                                name: format!("{}:{w}:{}min", rl["limitId"].as_str().unwrap_or(""), rl[w]["windowDurationMins"]),
                                used_fraction: rl[w]["usedPercent"].as_f64().map(|x| x / 100.0),
                                resets_at: rl[w]["resetsAt"].as_i64().map(|t| t.to_string()),
                                status: rl["rateLimitReachedType"].as_str().map(|s| s.into()),
                            }),
                        );
                    }
                }
            }
            "thread/status/changed" => {
                let active = p["status"]["type"] == "active";
                if !thread.is_empty() && !self.agent(&thread).is_lead() {
                    if active {
                        self.active_children.insert(thread.clone());
                    } else {
                        self.active_children.remove(&thread);
                        self.maybe_end();
                    }
                }
            }
            "turn/started" => {
                if self.agent(&thread).is_lead() {
                    self.shared.lock().unwrap().active_turn = p["turn"]["id"].as_str().map(|s| s.into());
                }
            }
            "turn/completed" => {
                if !self.agent(&thread).is_lead() {
                    return;
                }
                let turn = &p["turn"];
                let reason = match turn["status"].as_str() {
                    Some("completed") => EndReason::Completed,
                    Some("interrupted") => EndReason::Interrupted,
                    _ => {
                        let info = &turn["error"]["codexErrorInfo"];
                        let code = if info.is_string() { info.as_str().unwrap_or("").to_string() } else { info.as_object().and_then(|o| o.keys().next().cloned()).unwrap_or_default() };
                        match code.as_str() {
                            "usageLimitExceeded" => EndReason::Limit { resets_at: None },
                            "unauthorized" => EndReason::AuthRequired,
                            "contextWindowExceeded" => EndReason::ContextOverflow,
                            _ => EndReason::HarnessError { code, message: turn["error"]["message"].as_str().unwrap_or("").into(), retryable: false },
                        }
                    }
                };
                self.shared.lock().unwrap().active_turn = None;
                self.lead_done = Some(reason);
                self.maybe_end();
            }
            "error" => {
                self.event(AgentRef::Lead, None, EventKind::Notice { level: "error".into(), code: "error".into(), text: p.to_string() });
            }
            "thread/started" | "turn/moderationMetadata" | "mcpServer/startupStatus/updated" | "remoteControl/status/changed" | "thread/readState/changed" | "thread/settings/updated" | "account/updated" | "item/commandExecution/outputDelta" | "turn/diff/updated" | "turn/plan/updated" => {}
            _ => {
                self.event(AgentRef::Lead, None, EventKind::Raw { native_type: method.into(), native: p.clone() });
            }
        }
    }
}

struct CodexSession {
    child: JsonlChild,
    rpc: Rpc,
    shared: Arc<Mutex<Shared>>,
    rx: Option<mpsc::UnboundedReceiver<AdapterOutput>>,
    steer_tx: mpsc::UnboundedSender<String>,
}

#[async_trait]
impl HarnessSession for CodexSession {
    fn events(&mut self) -> BoxStream<'static, AdapterOutput> {
        Box::pin(tokio_stream::wrappers::UnboundedReceiverStream::new(self.rx.take().expect("events() is taken once")))
    }
    async fn deliver(&mut self, message: Message, mode: DeliverMode) -> Result<Delivery> {
        let (lead, turn) = {
            let s = self.shared.lock().unwrap();
            (s.lead.clone(), s.active_turn.clone())
        };
        let Some(turn) = turn else { return Ok(Delivery::NotRunning) };
        if mode == DeliverMode::Interrupt {
            self.rpc.call("turn/interrupt", json!({"threadId": lead, "turnId": turn}), Duration::from_secs(10)).await?;
            return Ok(Delivery::NotRunning);
        }
        let _ = self.steer_tx.send(message.text.clone());
        match self.rpc.call("turn/steer", json!({"threadId": lead, "expectedTurnId": turn, "input": [{"type": "text", "text": message.text}]}), Duration::from_secs(10)).await {
            Ok(_) => Ok(Delivery::Accepted),
            Err(e) if format!("{e:#}").contains("no active turn") => Ok(Delivery::NotRunning),
            Err(e) => Err(e),
        }
    }
    async fn interrupt(&mut self) -> Result<()> {
        let (lead, turn) = {
            let s = self.shared.lock().unwrap();
            (s.lead.clone(), s.active_turn.clone())
        };
        let Some(turn) = turn else { return Ok(()) };
        self.rpc.call("turn/interrupt", json!({"threadId": lead, "turnId": turn}), Duration::from_secs(10)).await?;
        Ok(())
    }
    async fn answer_permission(&mut self, request: PermissionId, decision: PermissionDecision) -> Result<()> {
        let (id, kind) = self.shared.lock().unwrap().permissions.remove(&request.0).context("unknown permission request")?;
        let allow = matches!(decision, PermissionDecision::Allow);
        let result = match kind {
            "decision" => json!({"decision": if allow { "accept" } else { "decline" }}),
            "elicitation" => json!({"action": if allow { "accept" } else { "decline" }, "content": {}}),
            "legacy" => json!({"decision": if allow { "approved" } else { "denied" }}),
            _ => json!({"permissions": if allow { json!({}) } else { json!(null) }}),
        };
        self.rpc.respond(id, result).await
    }
    async fn shutdown(&mut self, grace: Duration) -> Result<()> {
        self.child.shutdown(grace).await?;
        Ok(())
    }
    fn pid(&self) -> Option<u32> {
        Some(self.child.pid)
    }
}

/// Spawn the app-server, initialize it, and sign it in with an API key when the account is one.
async fn connect(host: &Host, account: &Account, cwd: &Path, run_dir: &Path) -> Result<(JsonlChild, Rpc, mpsc::UnboundedReceiver<(Option<Value>, String, Value)>)> {
    write_managed_config(account)?;
    let mut env = BTreeMap::new();
    env.insert("CODEX_HOME".into(), account.home.to_string_lossy().into_owned());
    let spec = ProcessSpec { program: program(host), args: vec!["app-server".into()], env, cwd: Some(cwd.to_path_buf()) };
    let (child, mut native) = JsonlChild::spawn(host, &spec, run_dir).await?;
    let pending: Pending = Arc::new(Mutex::new(HashMap::new()));
    let rpc = Rpc { writer: child.writer.clone(), pending: pending.clone(), next: Arc::new(AtomicU64::new(1)) };
    let (tx, rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Some(line) = native.recv().await {
            match line {
                NativeLine::Json(v) => {
                    let method = v["method"].as_str().map(|s| s.to_string());
                    match (method, v.get("id").cloned()) {
                        (None, Some(id)) => {
                            let Some(n) = id.as_u64() else { continue };
                            if let Some(tx) = pending.lock().unwrap().remove(&n) {
                                let r = if let Some(err) = v.get("error") { Err(anyhow!("{}", err["message"].as_str().unwrap_or(&err.to_string()).to_string())) } else { Ok(v["result"].clone()) };
                                let _ = tx.send(r);
                            }
                        }
                        (Some(m), id) => {
                            let _ = tx.send((id, m, v["params"].clone()));
                        }
                        _ => {}
                    }
                }
                NativeLine::Text(_) => {}
                NativeLine::Eof => break,
            }
        }
        fail_pending(&pending);
    });
    rpc.call("initialize", json!({"clientInfo": {"name": "gremlet_spike", "title": "Gremlet harness spike", "version": "0.0.0"}, "capabilities": {"experimentalApi": true}}), Duration::from_secs(30)).await?;
    rpc.notify("initialized", None).await?;
    if let Credential::ApiKey { key, .. } = &account.credential {
        rpc.call("account/login/start", json!({"type": "apiKey", "apiKey": key.0}), Duration::from_secs(30)).await.context("account/login/start apiKey")?;
    }
    Ok((child, rpc, rx))
}

fn rollouts(home: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![home.join("sessions")];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.file_name().map(|n| n.to_string_lossy().starts_with("rollout-")).unwrap_or(false) {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// SPIKE: the app-server stream names a child only by the task name the lead chose
/// (`agentPath`); the role it was spawned as lives in the child rollout's session_meta.
fn child_role(home: &Path, thread: &str) -> Option<String> {
    for _ in 0..20 {
        if let Some(p) = rollouts(home).into_iter().find(|p| p.to_string_lossy().contains(thread)) {
            if let Some(role) = first_line(&p)["payload"]["agent_role"].as_str() {
                return Some(role.to_string());
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    None
}

fn first_line(p: &Path) -> Value {
    use std::io::BufRead;
    let Ok(f) = std::fs::File::open(p) else { return Value::Null };
    let mut line = String::new();
    let _ = std::io::BufReader::new(f).read_line(&mut line);
    serde_json::from_str(&line).unwrap_or(Value::Null)
}

/// The lead's rollout and every rollout whose session metadata names the lead as its parent.
fn session_rollouts(home: &Path, lead: &str) -> Vec<(PathBuf, Value)> {
    rollouts(home)
        .into_iter()
        .filter_map(|p| {
            let meta = first_line(&p);
            let id = meta["payload"]["id"].as_str().unwrap_or("");
            let is_lead = id == lead;
            let is_child = !is_lead && meta["payload"]["source"].to_string().contains(lead);
            (is_lead || is_child).then_some((p, meta))
        })
        .collect()
}

fn map_rollout_line(line: &Value, agent: &AgentRef, out: &mut Vec<Event>) {
    if line["type"] != "response_item" {
        return;
    }
    let p = &line["payload"];
    let ev = |item: Option<String>, kind: EventKind| Event { agent: agent.clone(), item_id: item, backfilled: true, kind };
    match p["type"].as_str().unwrap_or("") {
        "message" => {
            let text: String = p["content"].as_array().into_iter().flatten().filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n");
            let id = p["id"].as_str().map(|s| s.to_string());
            match p["role"].as_str() {
                Some("assistant") => out.push(ev(id, EventKind::Message { text, is_final: p["phase"] == "final_answer" })),
                Some("user") => out.push(ev(id, EventKind::Input { source: "trigger".into(), text })),
                _ => {}
            }
        }
        "function_call" | "custom_tool_call" | "local_shell_call" => {
            let input = p.get("arguments").or(p.get("input")).or(p.get("action")).cloned().unwrap_or(Value::Null);
            out.push(ev(p["call_id"].as_str().map(|s| s.into()), EventKind::ToolCall { name: p["name"].as_str().unwrap_or("shell").into(), origin: "builtin".into(), input }));
        }
        "function_call_output" | "custom_tool_call_output" => {
            let output = p["output"].as_str().map(|s| s.to_string()).unwrap_or_else(|| p["output"].to_string());
            out.push(ev(p["call_id"].as_str().map(|s| s.into()), EventKind::ToolResult { status: "completed".into(), output }));
        }
        "reasoning" => {
            let text: Vec<&str> = p["summary"].as_array().into_iter().flatten().filter_map(|s| s["text"].as_str()).collect();
            if !text.is_empty() {
                out.push(ev(None, EventKind::Reasoning { text: text.join("\n") }));
            }
        }
        _ => {}
    }
}

#[async_trait]
impl HarnessAdapter for Codex {
    fn descriptor(&self) -> HarnessDescriptor {
        HarnessDescriptor {
            name: "codex".into(),
            tested_version: VERSION.into(),
            official_client_of: vec!["openai".into()],
            capabilities: Capabilities {
                text_deltas: true,
                reasoning: "summaries only, when enabled".into(),
                steer: "yes".into(),
                interrupt: true,
                subagent_events: "live, attributed".into(),
                subagent_model: true,
                subagent_tools: "feature groups only".into(),
                permission_prompts: "yes".into(),
                sandbox: "read-only, workspace-write, full access".into(),
                cost_reported: false,
                limit_report: "on demand, without a turn".into(),
                relocation: "native".into(),
            },
        }
    }

    async fn probe(&self, host: &Host) -> Result<Installation> {
        let prog = program(host);
        let (code, out, err) = run_capture(host, &ProcessSpec { program: prog.clone(), args: vec!["--version".into()], ..Default::default() }, Duration::from_secs(30)).await?;
        if code != 0 {
            bail!("codex --version failed: {err}");
        }
        Ok(Installation { program: prog, version: out.split_whitespace().last().unwrap_or("").to_string() })
    }

    async fn account_status(&self, host: &Host, account: &Account) -> Result<AccountStatus> {
        let run_dir = std::env::temp_dir().join(format!("gremlet-codex-status-{}", std::process::id()));
        std::fs::create_dir_all(&run_dir)?;
        let (mut child, rpc, _rx) = connect(host, account, &run_dir, &run_dir).await?;
        let mut status = AccountStatus::default();
        let acc = rpc.call("account/read", json!({"refreshToken": false}), Duration::from_secs(30)).await?;
        let a = &acc["account"];
        status.signed_in = a.is_object();
        status.identity_hint = a["email"].as_str().map(|s| s.to_string()).or_else(|| a["type"].as_str().map(|t| format!("({t})")));
        status.plan = a["planType"].as_str().map(|s| s.to_string()).or(a["type"].as_str().map(|s| s.to_string()));
        if status.signed_in {
            match rpc.call("account/rateLimits/read", json!(null), Duration::from_secs(30)).await {
                Ok(r) => {
                    let rl = &r["rateLimits"];
                    for w in ["primary", "secondary"] {
                        if rl[w].is_object() {
                            status.limits.push(LimitWindow {
                                name: format!("{}:{w}:{}min", rl["limitId"].as_str().unwrap_or(""), rl[w]["windowDurationMins"]),
                                used_fraction: rl[w]["usedPercent"].as_f64().map(|x| x / 100.0),
                                resets_at: rl[w]["resetsAt"].as_i64().map(|t| t.to_string()),
                                status: Some(if r["ordinaryUsageAllowed"].as_bool().unwrap_or(true) { "allowed".into() } else { "limited".into() }),
                            });
                        }
                    }
                    if status.limits.is_empty() {
                        status.notes.push(format!("rateLimits had no windows: {}", r.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>().join(",")).unwrap_or_default()));
                    }
                }
                Err(e) => status.notes.push(format!("account/rateLimits/read: {e:#}")),
            }
        }
        let _ = child.shutdown(Duration::from_secs(2)).await;
        let _ = std::fs::remove_dir_all(&run_dir);
        Ok(status)
    }

    fn login_command(&self, host: &Host, account: &Account) -> Result<ProcessSpec> {
        write_managed_config(account)?;
        let mut env = BTreeMap::new();
        env.insert("CODEX_HOME".into(), account.home.to_string_lossy().into_owned());
        Ok(ProcessSpec { program: program(host), args: vec!["login".into(), "--device-auth".into()], env, cwd: Some(account.home.clone()) })
    }

    fn session_layout(&self, cx: &SessionCx) -> Result<SessionLayout> {
        let lead = cx.harness_session_id.as_deref().context("no session id")?;
        let files = session_rollouts(&cx.account.home, lead)
            .into_iter()
            .map(|(p, _)| BundleFile { root: BundleRoot::AccountHome, rel: p.strip_prefix(&cx.account.home).unwrap().to_path_buf(), line_delimited: true, append_only: true })
            .collect::<Vec<_>>();
        anyhow::ensure!(!files.is_empty(), "no rollout file for thread {lead}");
        Ok(SessionLayout {
            files,
            left_out: vec!["state_5.sqlite and the other SQLite databases (rebuilt from rollouts)".into(), "the queue, memory, and goals databases".into(), "logs_2.sqlite".into()],
        })
    }

    async fn import_session(&self, cx: &SessionCx, bundle: &Bundle) -> Result<ImportReport> {
        write_managed_config(&cx.account)?;
        spike_core::bundle::place_verbatim(bundle, cx)?;
        Ok(ImportReport {
            harness_session_id: bundle.origin.harness_session_id.clone(),
            rewritten: vec!["nothing inside the rollout files; thread/resume is given the new cwd and records it".into()],
            not_carried: vec!["SQLite state (rebuilt on resume), queued messages, memories".into()],
            notes: vec![],
        })
    }

    async fn start(&self, cx: &RunCx, input: Input) -> Result<Box<dyn HarnessSession>> {
        let sc = &cx.session;
        std::fs::create_dir_all(cx.run_dir.join("agents"))?;
        let (child, rpc, mut native) = connect(&sc.host, &sc.account, &sc.workspace_root, &cx.run_dir).await?;
        let mut agents = serde_json::Map::new();
        for a in &cx.team.roster {
            let mut toml = format!("name = {:?}\ndescription = {:?}\n", a.handle, a.description);
            if let Some(m) = &a.model {
                toml.push_str(&format!("model = {m:?}\n"));
            }
            if let Some(e) = &a.effort {
                toml.push_str(&format!("model_reasoning_effort = {e:?}\n"));
            }
            toml.push_str(&format!("developer_instructions = {:?}\n", a.instructions));
            if cx.context.hide_native_for.contains(&a.handle) {
                toml.push_str("project_doc_max_bytes = 0\n");
            }
            let path = cx.run_dir.join("agents").join(format!("{}.toml", a.handle));
            std::fs::write(&path, toml)?;
            agents.insert(a.handle.clone(), json!({"description": a.description, "config_file": path}));
        }
        let mut config = json!({"agents": Value::Object(agents)});
        if let Some(shim) = &cx.shim {
            config["mcp_servers"] = json!({"gremlet": {"command": shim.command, "args": shim.args, "required": true}});
        }
        // Section 20 (S10, S11): project instruction files off for the session, and the
        // path-trigger hook as a session-layer hook (trusted for this thread only).
        if cx.context.native_files == NativeFiles::Hide {
            config["project_doc_max_bytes"] = json!(0);
        }
        if let Some(cmd) = spike_core::context::hook_command(cx)? {
            config["hooks"] = json!({"PreToolUse": [{"matcher": "^(Bash|apply_patch)$", "hooks": [{"type": "command", "command": cmd, "timeout": 30}]}]});
            config["bypass_hook_trust"] = json!(true);
        }
        let (mut approval, mut sandbox) = match cx.permission {
            PermissionMode::Ask => ("untrusted", json!(std::env::var("GREMLET_SPIKE_CODEX_SANDBOX").unwrap_or_else(|_| "workspace-write".into()))),
            PermissionMode::Bypass => ("never", json!("danger-full-access")),
        };
        // S13: a permission profile that reads everything and writes only the scratch path.
        if std::env::var("GREMLET_SPIKE_CONFINE").as_deref() == Ok("harness") {
            let scratch = sc.workspace_root.parent().context("workspace has no parent")?.join("scratch").to_string_lossy().into_owned();
            approval = "never";
            sandbox = Value::Null;
            config["default_permissions"] = json!("gremlet");
            config["permissions"] = json!({"gremlet": {"filesystem": {":root": "read", scratch: "write"}}});
        }
        let mut params = json!({
            "cwd": sc.workspace_root,
            "model": cx.model,
            "approvalPolicy": approval,
            "sandbox": sandbox,
            "developerInstructions": cx.team.lead_instructions,
            "config": config,
        });
        let result = match &sc.harness_session_id {
            None => {
                params["serviceName"] = json!("gremlet");
                rpc.call("thread/start", params, Duration::from_secs(120)).await?
            }
            Some(id) => {
                params["threadId"] = json!(id);
                params["excludeTurns"] = json!(true);
                rpc.call("thread/resume", params, Duration::from_secs(120)).await?
            }
        };
        let lead = result["thread"]["id"].as_str().context("no thread id")?.to_string();
        let shared = Arc::new(Mutex::new(Shared { lead: lead.clone(), ..Default::default() }));
        let (tx, rx) = mpsc::unbounded_channel();
        let (steer_tx, mut steer_rx) = mpsc::unbounded_channel::<String>();
        let mut mapper = Mapper {
            shared: shared.clone(),
            tx,
            children: HashMap::new(),
            active_children: HashSet::new(),
            lead_model: result["thread"]["model"].as_str().or(result["model"].as_str()).map(|s| s.into()).or(Some(cx.model.clone())),
            lead_done: None,
            totals: UsageTotals::default(),
            steers: Vec::new(),
            ended: false,
            home: sc.account.home.clone(),
        };
        let responder = rpc.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    Some(text) = steer_rx.recv() => mapper.steers.push(text),
                    msg = native.recv() => match msg {
                        Some((Some(id), method, params)) => {
                            mapper.on_request(id.clone(), &method, &params);
                            if !mapper.shared.lock().unwrap().permissions.contains_key(&id.to_string()) {
                                let _ = responder.writer.send(&json!({"id": id, "error": {"code": -32601, "message": "not supported by the spike"}})).await;
                            }
                        }
                        Some((None, method, params)) => mapper.on_notification(&method, &params),
                        None => {
                            mapper.end_now(EndReason::HarnessError { code: "process_exited".into(), message: "the app-server exited before the run ended".into(), retryable: true });
                            break;
                        }
                    }
                }
            }
        });
        let Input::Prompt(text) = input;
        let mut turn = json!({"threadId": lead, "input": [{"type": "text", "text": text}]});
        if let Some(e) = &cx.effort {
            turn["effort"] = json!(e);
        }
        let r = rpc.call("turn/start", turn, Duration::from_secs(60)).await?;
        if let Some(t) = r["turn"]["id"].as_str() {
            let mut s = shared.lock().unwrap();
            if s.active_turn.is_none() {
                s.active_turn = Some(t.to_string());
            }
        }
        Ok(Box::new(CodexSession { child, rpc, shared, rx: Some(rx), steer_tx }))
    }

    async fn backfill(&self, cx: &SessionCx, emitted: &EmittedIndex) -> Result<Vec<Event>> {
        let lead = cx.harness_session_id.as_deref().context("no session id")?;
        let mut out = Vec::new();
        for (path, meta) in session_rollouts(&cx.account.home, lead) {
            let p = &meta["payload"];
            let id = p["id"].as_str().unwrap_or("").to_string();
            let agent = if id == lead {
                AgentRef::Lead
            } else {
                let handle = p["agent_role"].as_str().or(p["agent_path"].as_str().and_then(|s| s.rsplit('/').next())).map(|s| s.to_string()).or_else(|| {
                    let src = p["source"].to_string();
                    src.split("agent_role\":\"").nth(1).and_then(|r| r.split('"').next()).map(|s| s.to_string())
                });
                AgentRef::Subagent { native_ref: id, handle }
            };
            for line in std::fs::read_to_string(&path).unwrap_or_default().lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
                map_rollout_line(&line, &agent, &mut out);
            }
        }
        out.retain(|e| e.item_id.as_ref().map(|id| !emitted.contains(&e.agent, id)).unwrap_or(true));
        Ok(out)
    }
}

impl SpikeProfile for Codex {
    fn accounts(&self) -> Vec<AccountSpec> {
        vec![AccountSpec { label: "sub", provider: "openai", key_env: None }, AccountSpec { label: "key", provider: "openai", key_env: Some("OPENAI_API_KEY") }]
    }
    fn models(&self, credential: &Credential) -> Models {
        if credential.is_api_key() {
            Models { smallest: std::env::var("GREMLET_SPIKE_CODEX_KEY_MODEL").unwrap_or_else(|_| "gpt-5.4-mini".into()), alternate: "gpt-5.4".into(), effort: Some("low".into()) }
        } else {
            Models { smallest: std::env::var("GREMLET_SPIKE_CODEX_MODEL").unwrap_or_else(|_| "gpt-6-luna".into()), alternate: "gpt-6.1-terra".into(), effort: Some("low".into()) }
        }
    }
    fn workarounds(&self) -> Vec<Workaround> {
        vec![]
    }
    fn shell_tool_names(&self) -> Vec<&'static str> {
        vec!["shell"]
    }
    fn owner_paths(&self, host: &Host) -> Vec<OwnerPath> {
        let c = host.home.join(".codex");
        let mut v = vec![OwnerPath { path: c.clone(), kind: OwnerKind::Volatile }];
        for p in ["config.toml", "hooks.json", "AGENTS.md", "agents", "rules", "prompts", "skills"] {
            v.push(OwnerPath { path: c.join(p), kind: OwnerKind::Config });
        }
        v.push(OwnerPath { path: c.join("auth.json"), kind: OwnerKind::CredentialStore });
        v
    }
}

fn main() {
    spike_core::cli::main(Box::new(Codex))
}
