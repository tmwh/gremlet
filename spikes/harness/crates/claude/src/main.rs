//! Claude Code adapter for the spike: `claude -p` with stream-json input and output and the
//! control protocol (docs/research/harness-claude-code.md, section 4).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use async_trait::async_trait;
use futures::stream::BoxStream;
use serde_json::{json, Value};
use spike_core::owner::{OwnerKind, OwnerPath};
use spike_core::process::{run_capture, JsonlChild, JsonlWriter, NativeLine};
use spike_core::*;
use tokio::sync::mpsc;

const VERSION: &str = "2.1.286";

struct Claude;

fn program(host: &Host) -> PathBuf {
    if let Ok(p) = std::env::var("GREMLET_SPIKE_CLAUDE") {
        return PathBuf::from(p);
    }
    // The pinned version, not whatever ~/.local/bin/claude points at after an auto-update.
    let pinned = host.home.join(".local/share/claude/versions").join(VERSION);
    if pinned.exists() { pinned } else { PathBuf::from("claude") }
}

fn base_env(account: &Account, session_key: Option<&str>) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    env.insert("CLAUDE_CONFIG_DIR".into(), account.home.to_string_lossy().into_owned());
    env.insert("DISABLE_AUTOUPDATER".into(), "1".into());
    env.insert("CLAUDE_AGENT_SDK_DISABLE_BUILTIN_AGENTS".into(), "1".into());
    if let Some(k) = session_key {
        env.insert("CLAUDE_CODE_PROJECT_DIR_NAME".into(), k.into());
    }
    if let Credential::ApiKey { key, .. } = &account.credential {
        env.insert("ANTHROPIC_API_KEY".into(), key.0.clone());
    }
    if let Ok(url) = std::env::var("GREMLET_SPIKE_ANTHROPIC_BASE_URL") {
        env.insert("ANTHROPIC_BASE_URL".into(), url);
    }
    env
}

fn project_dir(cx: &SessionCx) -> PathBuf {
    cx.account.home.join("projects").join(&cx.session_key)
}

fn tool_origin(name: &str) -> String {
    if let Some(rest) = name.strip_prefix("mcp__") {
        let server = rest.split("__").next().unwrap_or("");
        if server == "gremlet" { "gremlet".into() } else { format!("mcp:{server}") }
    } else {
        "builtin".into()
    }
}

fn text_of_content(c: &Value) -> String {
    match c {
        Value::String(s) => s.clone(),
        Value::Array(items) => items.iter().filter_map(|b| b.get("text").and_then(|t| t.as_str())).collect::<Vec<_>>().join("\n"),
        other => other.to_string(),
    }
}

/// Map one transcript-shaped record (stream line or session-file line) to events.
fn map_message(line: &Value, agent: &AgentRef, backfilled: bool, out: &mut Vec<Event>) {
    let ty = line["type"].as_str().unwrap_or("");
    let content = &line["message"]["content"];
    let ev = |item: Option<String>, kind: EventKind| Event { agent: agent.clone(), item_id: item, backfilled, kind };
    match ty {
        "assistant" => {
            let mid = line["message"]["id"].as_str().map(|s| s.to_string());
            for (i, b) in content.as_array().into_iter().flatten().enumerate() {
                match b["type"].as_str().unwrap_or("") {
                    "text" => out.push(ev(mid.as_ref().map(|m| format!("{m}:{i}")), EventKind::Message { text: b["text"].as_str().unwrap_or("").into(), is_final: false })),
                    "thinking" => {
                        let t = b["thinking"].as_str().unwrap_or("");
                        if !t.is_empty() {
                            out.push(ev(mid.as_ref().map(|m| format!("{m}:{i}")), EventKind::Reasoning { text: t.into() }));
                        }
                    }
                    "tool_use" => {
                        let name = b["name"].as_str().unwrap_or("").to_string();
                        out.push(ev(b["id"].as_str().map(|s| s.into()), EventKind::ToolCall { origin: tool_origin(&name), name, input: b["input"].clone() }));
                    }
                    _ => {}
                }
            }
        }
        "user" => {
            if let Some(items) = content.as_array() {
                for b in items {
                    if b["type"] == "tool_result" {
                        let status = if b["is_error"].as_bool().unwrap_or(false) { "error" } else { "ok" };
                        out.push(ev(b["tool_use_id"].as_str().map(|s| s.into()), EventKind::ToolResult { status: status.into(), output: text_of_content(&b["content"]) }));
                    }
                }
            }
        }
        _ => {}
    }
}

#[derive(Default)]
struct Shared {
    /// tool_use id of an Agent call -> roster handle.
    handles: HashMap<String, String>,
    pending_inputs: HashMap<String, Value>,
    turn_active: bool,
}

struct Mapper {
    shared: Arc<Mutex<Shared>>,
    tx: mpsc::UnboundedSender<AdapterOutput>,
    session_id: String,
    background: HashSet<String>,
    waiting_background: bool,
    usage_by_msg: HashMap<(String, String), (AgentRef, Usage)>,
    emitted_usage: HashSet<(String, String)>,
    totals: UsageTotals,
    ended: bool,
    steer_texts: Vec<String>,
}

impl Mapper {
    fn agent(&self, line: &Value) -> AgentRef {
        match line["parent_tool_use_id"].as_str() {
            None => AgentRef::Lead,
            Some(id) => {
                let handle = line["subagent_type"].as_str().map(|s| s.to_string()).or_else(|| self.shared.lock().unwrap().handles.get(id).cloned());
                AgentRef::Subagent { native_ref: id.to_string(), handle }
            }
        }
    }
    fn send(&self, o: AdapterOutput) {
        let _ = self.tx.send(o);
    }
    fn event(&self, agent: AgentRef, item: Option<String>, kind: EventKind) {
        self.send(AdapterOutput::Event(Event { agent, item_id: item, backfilled: false, kind }));
    }
    fn flush_usage(&mut self, keep_open: Option<(String, String)>) {
        let keys: Vec<_> = self.usage_by_msg.keys().filter(|k| Some(*k) != keep_open.as_ref() && !self.emitted_usage.contains(*k)).cloned().collect();
        for k in keys {
            if let Some((agent, u)) = self.usage_by_msg.get(&k).cloned() {
                self.emitted_usage.insert(k);
                self.event(agent, None, EventKind::Usage(u));
            }
        }
    }
    fn end(&mut self, reason: EndReason) {
        if self.ended {
            return;
        }
        self.flush_usage(None);
        self.ended = true;
        self.shared.lock().unwrap().turn_active = false;
        self.send(AdapterOutput::Ended(EndReport { reason, harness_session_id: self.session_id.clone(), usage: self.totals.clone() }));
    }

    fn on_line(&mut self, line: Value) {
        if self.ended {
            return;
        }
        let ty = line["type"].as_str().unwrap_or("").to_string();
        let sub = line["subtype"].as_str().unwrap_or("").to_string();
        if let Some(sid) = line["session_id"].as_str() {
            self.session_id = sid.to_string();
        }
        match (ty.as_str(), sub.as_str()) {
            ("stream_event", _) => {
                let ev = &line["event"];
                if ev["type"] == "content_block_delta" {
                    let agent = self.agent(&line);
                    let (kind, text) = match ev["delta"]["type"].as_str() {
                        Some("text_delta") => (DeltaKind::Text, ev["delta"]["text"].as_str()),
                        Some("thinking_delta") => (DeltaKind::Reasoning, ev["delta"]["thinking"].as_str()),
                        _ => (DeltaKind::Text, None),
                    };
                    if let Some(t) = text {
                        self.send(AdapterOutput::Delta(Delta { agent, item_id: None, kind, text: t.into() }));
                    }
                }
            }
            ("assistant", _) => {
                let agent = self.agent(&line);
                let mid = line["message"]["id"].as_str().unwrap_or("").to_string();
                let key = (EmittedIndex::key(&agent), mid.clone());
                let u = &line["message"]["usage"];
                let usage = Usage {
                    model: line["message"]["model"].as_str().map(|s| s.into()),
                    input_tokens: u["input_tokens"].as_u64().unwrap_or(0) + u["cache_creation_input_tokens"].as_u64().unwrap_or(0),
                    output_tokens: u["output_tokens"].as_u64().unwrap_or(0),
                    cached_input_tokens: u["cache_read_input_tokens"].as_u64().unwrap_or(0),
                    cost_usd: None,
                };
                self.usage_by_msg.insert(key.clone(), (agent.clone(), usage));
                self.flush_usage(Some(key));
                let mut evs = Vec::new();
                map_message(&line, &agent, false, &mut evs);
                for e in evs {
                    self.send(AdapterOutput::Event(e));
                }
                if line["error"].is_string() {
                    self.event(agent, None, EventKind::Notice { level: "error".into(), code: line["error"].as_str().unwrap_or("").into(), text: text_of_content(&line["message"]["content"]) });
                }
            }
            ("user", _) => {
                let agent = self.agent(&line);
                let content = &line["message"]["content"];
                let is_tool_result = content.as_array().map(|a| a.iter().any(|b| b["type"] == "tool_result")).unwrap_or(false);
                if is_tool_result {
                    let mut evs = Vec::new();
                    map_message(&line, &agent, false, &mut evs);
                    for e in evs {
                        self.send(AdapterOutput::Event(e));
                    }
                } else if agent.is_lead() {
                    // A replayed user message: the harness took a message we sent.
                    let text = text_of_content(content);
                    if let Some(pos) = self.steer_texts.iter().position(|s| text.contains(s.as_str())) {
                        self.steer_texts.remove(pos);
                        self.event(AgentRef::Lead, line["uuid"].as_str().map(|s| s.into()), EventKind::SteerAccepted { text });
                    } else if text.contains("[Request interrupted") {
                        self.event(AgentRef::Lead, None, EventKind::Notice { level: "info".into(), code: "interrupted".into(), text });
                    } else {
                        self.event(AgentRef::Lead, line["uuid"].as_str().map(|s| s.into()), EventKind::Input { source: "trigger".into(), text });
                    }
                }
            }
            ("system", "task_started") => {
                let tool_use = line["tool_use_id"].as_str().unwrap_or("").to_string();
                let handle = line["subagent_type"].as_str().map(|s| s.to_string());
                if let Some(h) = &handle {
                    self.shared.lock().unwrap().handles.insert(tool_use.clone(), h.clone());
                }
                if let Some(t) = line["task_id"].as_str() {
                    self.background.insert(t.into());
                }
                self.event(AgentRef::Lead, Some(tool_use.clone()), EventKind::SubagentStarted { handle, native_ref: tool_use, task: line["prompt"].as_str().map(|s| s.into()) });
            }
            ("system", "task_notification") => {
                let tool_use = line["tool_use_id"].as_str().unwrap_or("").to_string();
                self.event(AgentRef::Lead, Some(tool_use.clone()), EventKind::SubagentEnded { native_ref: tool_use, result: line["summary"].as_str().map(|s| s.into()) });
                // A foreground subagent (is_backgrounded:false) gets no background_tasks_changed, so
                // its notification is what takes it out of the set (S10.5: the run never ended).
                // The run still ends only at a result: a background subagent's notification starts
                // a later turn of the lead, which reports what the subagent said.
                if let Some(t) = line["task_id"].as_str() {
                    self.background.remove(t);
                }
            }
            ("system", "background_tasks_changed") => {
                self.background = line["tasks"].as_array().into_iter().flatten().filter_map(|t| t["task_id"].as_str().map(|s| s.to_string())).collect();
            }
            ("system", "init") | ("system", "status") | ("system", "thinking_tokens") | ("system", "task_progress") | ("system", "task_updated") => {}
            ("system", "api_retry") => {
                self.event(AgentRef::Lead, None, EventKind::Notice { level: "warn".into(), code: "api_retry".into(), text: line.to_string() });
            }
            ("rate_limit_event", _) => {
                let info = &line["rate_limit_info"];
                self.event(
                    AgentRef::Lead,
                    None,
                    EventKind::Limit(LimitWindow {
                        name: info["rateLimitType"].as_str().unwrap_or("unknown").into(),
                        used_fraction: info["utilization"].as_f64(),
                        resets_at: info["resetsAt"].as_i64().map(|t| t.to_string()),
                        status: info["status"].as_str().map(|s| s.into()),
                    }),
                );
            }
            ("result", _) => {
                for (_model, mu) in line["modelUsage"].as_object().into_iter().flatten() {
                    let _ = mu;
                }
                let mut totals = UsageTotals { model_requests: self.usage_by_msg.len() as u64, ..Default::default() };
                for (_model, mu) in line["modelUsage"].as_object().into_iter().flatten() {
                    totals.input_tokens += mu["inputTokens"].as_u64().unwrap_or(0) + mu["cacheCreationInputTokens"].as_u64().unwrap_or(0);
                    totals.output_tokens += mu["outputTokens"].as_u64().unwrap_or(0);
                    totals.cached_input_tokens += mu["cacheReadInputTokens"].as_u64().unwrap_or(0);
                }
                totals.cost_usd = line["total_cost_usd"].as_f64();
                self.totals = totals;
                let terminal = line["terminal_reason"].as_str().unwrap_or("");
                let is_error = line["is_error"].as_bool().unwrap_or(false) || line["subtype"] != "success";
                if let Some(text) = line["result"].as_str() {
                    if !is_error && !text.is_empty() {
                        self.event(AgentRef::Lead, line["uuid"].as_str().map(|s| s.into()), EventKind::Notice { level: "info".into(), code: "turn_result".into(), text: text.into() });
                    }
                }
                if terminal.starts_with("aborted") {
                    self.end(EndReason::Interrupted);
                    return;
                }
                if is_error {
                    let status = line["api_error_status"].as_i64();
                    let reason = match status {
                        Some(429) => EndReason::Limit { resets_at: None },
                        Some(401) | Some(403) => EndReason::AuthRequired,
                        _ => {
                            let msg = line["result"].as_str().unwrap_or("").to_string();
                            if msg.contains("prompt is too long") || msg.contains("context") && msg.contains("limit") {
                                EndReason::ContextOverflow
                            } else {
                                EndReason::HarnessError { code: format!("{}:{terminal}", line["subtype"].as_str().unwrap_or("")), message: msg, retryable: status.map(|s| s >= 500).unwrap_or(false) }
                            }
                        }
                    };
                    self.end(reason);
                    return;
                }
                // Quiescence (section 3.5): background subagents report in a later turn of the
                // same process, so the run ends at a result with no background task left.
                if self.background.is_empty() {
                    self.end(EndReason::Completed);
                } else {
                    self.waiting_background = true;
                }
            }
            ("control_request", _) => {
                let req = &line["request"];
                if req["subtype"] == "can_use_tool" {
                    let id = line["request_id"].as_str().unwrap_or("").to_string();
                    let tool = req["tool_name"].as_str().unwrap_or("").to_string();
                    self.shared.lock().unwrap().pending_inputs.insert(id.clone(), req["input"].clone());
                    let agent = match req["agent_id"].as_str() {
                        Some(a) => AgentRef::Subagent { native_ref: a.into(), handle: None },
                        None => AgentRef::Lead,
                    };
                    self.event(agent.clone(), req["tool_use_id"].as_str().map(|s| s.into()), EventKind::PermissionRequested { id: PermissionId(id.clone()), tool: tool.clone(), input: req["input"].clone() });
                    self.send(AdapterOutput::Permission(PermissionRequest { id: PermissionId(id), agent, tool, input: req["input"].clone() }));
                } else {
                    self.event(AgentRef::Lead, None, EventKind::Raw { native_type: format!("control_request:{}", req["subtype"].as_str().unwrap_or("")), native: line.clone() });
                }
            }
            ("control_response", _) => {}
            _ => {
                self.event(AgentRef::Lead, None, EventKind::Raw { native_type: format!("{ty}:{sub}"), native: line.clone() });
            }
        }
    }
}

struct ClaudeSession {
    child: JsonlChild,
    writer: JsonlWriter,
    shared: Arc<Mutex<Shared>>,
    rx: Option<mpsc::UnboundedReceiver<AdapterOutput>>,
    steer_tx: mpsc::UnboundedSender<String>,
    counter: u64,
}

impl ClaudeSession {
    async fn control(&mut self, request: Value) -> Result<()> {
        self.counter += 1;
        self.writer.send(&json!({"type": "control_request", "request_id": format!("gremlet-{}", self.counter), "request": request})).await
    }
    async fn user(&self, text: &str, priority: Option<&str>) -> Result<()> {
        let mut msg = json!({"type": "user", "message": {"role": "user", "content": text}, "parent_tool_use_id": null});
        if let Some(p) = priority {
            msg["priority"] = json!(p);
        }
        self.writer.send(&msg).await
    }
}

#[async_trait]
impl HarnessSession for ClaudeSession {
    fn events(&mut self) -> BoxStream<'static, AdapterOutput> {
        let rx = self.rx.take().expect("events() is taken once");
        Box::pin(tokio_stream::wrappers::UnboundedReceiverStream::new(rx))
    }
    async fn deliver(&mut self, message: Message, mode: DeliverMode) -> Result<Delivery> {
        if !self.shared.lock().unwrap().turn_active {
            return Ok(Delivery::NotRunning);
        }
        if mode == DeliverMode::Interrupt {
            self.control(json!({"subtype": "interrupt"})).await?;
        }
        let _ = self.steer_tx.send(message.text.clone());
        // "next": read in the same turn once the running tool calls finish. "now" with a human
        // origin aborts the running tool instead (observed with a real model; S3).
        self.user(&message.text, Some("next")).await?;
        Ok(Delivery::Accepted)
    }
    async fn interrupt(&mut self) -> Result<()> {
        self.control(json!({"subtype": "interrupt"})).await
    }
    async fn answer_permission(&mut self, request: PermissionId, decision: PermissionDecision) -> Result<()> {
        let input = self.shared.lock().unwrap().pending_inputs.remove(&request.0).unwrap_or(json!({}));
        let response = match &decision {
            PermissionDecision::Allow => json!({"behavior": "allow", "updatedInput": input}),
            PermissionDecision::Deny { message } => json!({"behavior": "deny", "message": message, "interrupt": false}),
        };
        self.writer.send(&json!({"type": "control_response", "response": {"subtype": "success", "request_id": request.0, "response": response}})).await?;
        Ok(())
    }
    async fn shutdown(&mut self, grace: Duration) -> Result<()> {
        self.child.shutdown(grace).await?;
        Ok(())
    }
    fn pid(&self) -> Option<u32> {
        Some(self.child.pid)
    }
}

fn session_files(cx: &SessionCx) -> Result<Vec<BundleFile>> {
    let sid = cx.harness_session_id.as_deref().context("no session id")?;
    let proj = project_dir(cx);
    let rel = |p: &Path| p.strip_prefix(&cx.account.home).unwrap().to_path_buf();
    let mut files = vec![BundleFile { root: BundleRoot::AccountHome, rel: rel(&proj.join(format!("{sid}.jsonl"))), line_delimited: true, append_only: true }];
    for dir in [proj.join(sid).join("subagents"), proj.join("memory")] {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        let mut names: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
        names.sort();
        for p in names {
            let jsonl = p.extension().map(|e| e == "jsonl").unwrap_or(false);
            files.push(BundleFile { root: BundleRoot::AccountHome, rel: rel(&p), line_delimited: jsonl, append_only: jsonl });
        }
    }
    Ok(files)
}

#[async_trait]
impl HarnessAdapter for Claude {
    fn descriptor(&self) -> HarnessDescriptor {
        HarnessDescriptor {
            name: "claude".into(),
            tested_version: VERSION.into(),
            official_client_of: vec!["anthropic".into()],
            capabilities: Capabilities {
                text_deltas: true,
                reasoning: "thinking blocks, may be summarized by the provider".into(),
                steer: "at tool boundary".into(),
                interrupt: true,
                subagent_events: "live, attributed".into(),
                subagent_model: true,
                subagent_tools: "allow and deny lists, per-subagent MCP".into(),
                permission_prompts: "yes".into(),
                sandbox: "not examined".into(),
                cost_reported: true,
                limit_report: "events on subscription".into(),
                relocation: "native".into(),
            },
        }
    }

    async fn probe(&self, host: &Host) -> Result<Installation> {
        let prog = program(host);
        let (code, out, err) = run_capture(host, &ProcessSpec { program: prog.clone(), args: vec!["--version".into()], ..Default::default() }, Duration::from_secs(30)).await?;
        if code != 0 {
            bail!("claude --version failed: {err}");
        }
        Ok(Installation { program: prog, version: out.split_whitespace().next().unwrap_or("").to_string() })
    }

    async fn account_status(&self, host: &Host, account: &Account) -> Result<AccountStatus> {
        let prog = program(host);
        let env = base_env(account, None);
        let (_code, out, err) = run_capture(host, &ProcessSpec { program: prog.clone(), args: vec!["auth".into(), "status".into(), "--json".into()], env: env.clone(), cwd: Some(account.home.clone()) }, Duration::from_secs(30)).await?;
        let mut status = AccountStatus::default();
        let v: Value = serde_json::from_str(out.trim()).unwrap_or(Value::Null);
        status.signed_in = v["loggedIn"].as_bool().unwrap_or(false);
        status.identity_hint = v["email"].as_str().or(v["orgName"].as_str()).or(v["apiKeySource"].as_str()).map(|s| s.to_string());
        status.plan = v["subscriptionType"].as_str().map(|s| s.to_string()).or(v["authMethod"].as_str().map(|s| s.to_string()));
        let keys: Vec<&String> = v.as_object().map(|o| o.keys().collect()).unwrap_or_default();
        status.notes.push(format!("auth status fields: {keys:?}"));
        if v.is_null() {
            status.notes.push(format!("auth status was not JSON: {}", err.trim()));
        }
        if !status.signed_in {
            return Ok(status);
        }
        // Limits without a turn: start the stream-json process, ask get_usage, and leave.
        let dir = std::env::temp_dir().join(format!("gremlet-claude-status-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let spec = ProcessSpec {
            program: prog,
            args: ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--strict-mcp-config", "--setting-sources", "user"].iter().map(|s| s.to_string()).collect(),
            env,
            cwd: Some(dir.clone()),
        };
        let (mut child, mut rx) = JsonlChild::spawn(host, &spec, &dir.join("run")).await?;
        child.writer.send(&json!({"type": "control_request", "request_id": "init", "request": {"subtype": "initialize"}})).await?;
        child.writer.send(&json!({"type": "control_request", "request_id": "usage", "request": {"subtype": "get_usage"}})).await?;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        while let Ok(Some(line)) = tokio::time::timeout_at(deadline, rx.recv()).await {
            let NativeLine::Json(v) = line else { break };
            if v["type"] == "control_response" && v["response"]["request_id"] == "init" {
                if let Some(acc) = v["response"]["response"]["account"].as_object() {
                    status.notes.push(format!("initialize.account fields: {:?}", acc.keys().collect::<Vec<_>>()));
                    if status.plan.is_none() {
                        status.plan = acc.get("subscriptionType").and_then(|s| s.as_str()).map(|s| s.into());
                    }
                }
            }
            if v["type"] == "control_response" && v["response"]["request_id"] == "usage" {
                let r = &v["response"]["response"];
                status.notes.push(format!("get_usage fields: {:?}", r.as_object().map(|o| o.keys().collect::<Vec<_>>())));
                for (name, w) in r["rate_limits"].as_object().into_iter().flatten() {
                    status.limits.push(LimitWindow {
                        name: name.clone(),
                        used_fraction: w["utilization"].as_f64().or(w["used_percent"].as_f64().map(|p| p / 100.0)),
                        resets_at: w["resets_at"].as_str().map(|s| s.into()).or(w["resetsAt"].as_i64().map(|t| t.to_string())),
                        status: w["status"].as_str().map(|s| s.into()),
                    });
                }
                if let Some(arr) = r["rate_limits"].as_array() {
                    for w in arr {
                        status.limits.push(LimitWindow {
                            name: w["rateLimitType"].as_str().or(w["type"].as_str()).unwrap_or("window").into(),
                            used_fraction: w["utilization"].as_f64(),
                            resets_at: w["resetsAt"].as_i64().map(|t| t.to_string()).or(w["resets_at"].as_str().map(|s| s.into())),
                            status: w["status"].as_str().map(|s| s.into()),
                        });
                    }
                }
                if status.limits.is_empty() {
                    status.notes.push(format!("get_usage.rate_limits: {}", r["rate_limits"]));
                }
                break;
            }
        }
        let _ = child.shutdown(Duration::from_secs(2)).await;
        let _ = std::fs::remove_dir_all(&dir);
        Ok(status)
    }

    fn login_command(&self, host: &Host, account: &Account) -> Result<ProcessSpec> {
        let mut env = BTreeMap::new();
        env.insert("CLAUDE_CONFIG_DIR".into(), account.home.to_string_lossy().into_owned());
        Ok(ProcessSpec { program: program(host), args: vec!["auth".into(), "login".into()], env, cwd: Some(account.home.clone()) })
    }

    fn session_layout(&self, cx: &SessionCx) -> Result<SessionLayout> {
        Ok(SessionLayout {
            files: session_files(cx)?,
            left_out: vec![
                "file-history/ (file-edit checkpoints; Gremlet checkpoints the workspace)".into(),
                "background-task output under the system temp directory".into(),
                "MCP logs under the user cache directory".into(),
                ".claude.json and backups/ in the account home (per-home state, not per-session)".into(),
            ],
        })
    }

    async fn import_session(&self, cx: &SessionCx, bundle: &Bundle) -> Result<ImportReport> {
        let mut report = ImportReport { harness_session_id: bundle.origin.harness_session_id.clone(), ..Default::default() };
        let old_prefix = Path::new("projects").join(&bundle.origin.session_key);
        let new_prefix = Path::new("projects").join(&cx.session_key);
        for f in &bundle.files {
            let rel = match f.rel.strip_prefix(&old_prefix) {
                Ok(rest) => new_prefix.join(rest),
                Err(_) => f.rel.clone(),
            };
            let target = cx.account.home.join(&rel);
            std::fs::create_dir_all(target.parent().unwrap())?;
            std::fs::copy(bundle.path_of(f), &target)?;
        }
        if old_prefix != new_prefix {
            report.rewritten.push(format!("adapter: project directory name {} -> {} (a file location, not file content)", bundle.origin.session_key, cx.session_key));
        }
        report.rewritten.push("nothing inside the session files; resume runs with --system-prompt-snapshot off so the system prompt is rebuilt for the new directory".into());
        report.not_carried.push("file-history, background-task output, MCP logs (left out by design)".into());
        Ok(report)
    }

    async fn start(&self, cx: &RunCx, input: Input) -> Result<Box<dyn HarnessSession>> {
        let sc = &cx.session;
        std::fs::create_dir_all(&cx.run_dir)?;
        let mut agents = serde_json::Map::new();
        for a in &cx.team.roster {
            // SPIKE: background is forced. When the lead runs a subagent in the foreground
            // (run_in_background:false), the stream carries only task_started and task_notification,
            // none of the subagent's messages or usage, and its transcript file can lag behind.
            let mut def = json!({"description": a.description, "prompt": a.instructions, "background": true});
            if let Some(m) = &a.model {
                def["model"] = json!(m);
            }
            if let Some(e) = &a.effort {
                def["effort"] = json!(e);
            }
            if let Some(t) = &a.tools {
                def["tools"] = json!(t);
            }
            if cx.context.hide_native_for.contains(&a.handle) {
                def["omitClaudeMd"] = json!(true);
            }
            agents.insert(a.handle.clone(), def);
        }
        let append = cx.run_dir.join("append-system-prompt.md");
        std::fs::write(&append, &cx.team.lead_instructions)?;
        // Section 20 (S10, S11): a per-run settings file with the path-trigger hook and the
        // exclusion of native instruction files. Project and local settings sources stay off unless
        // native files are admitted for the lead.
        let sources = match cx.context.native_files {
            NativeFiles::Admit => "user,project,local".to_string(),
            _ => std::env::var("GREMLET_SPIKE_CLAUDE_SOURCES").unwrap_or_else(|_| "user".into()),
        };
        let mut settings = serde_json::Map::new();
        if cx.context.native_files == NativeFiles::Hide && std::env::var("GREMLET_SPIKE_CLAUDE_EXCLUDES").as_deref() != Ok("0") {
            settings.insert("claudeMdExcludes".into(), json!(["**"]));
        }
        if let Some(cmd) = spike_core::context::hook_command(cx)? {
            settings.insert("hooks".into(), json!({"PreToolUse": [{"matcher": "Read|Write|Edit|MultiEdit|NotebookEdit|Glob|Grep|Bash", "hooks": [{"type": "command", "command": cmd, "timeout": 30}]}]}));
        }
        // S13: Claude Code's own sandbox for the shell, and deny rules for the edit tools.
        if std::env::var("GREMLET_SPIKE_CONFINE").as_deref() == Ok("harness") {
            let tree = sc.workspace_root.to_string_lossy().into_owned();
            let scratch = sc.workspace_root.parent().context("workspace has no parent")?.join("scratch").to_string_lossy().into_owned();
            settings.insert("sandbox".into(), json!({"enabled": true, "autoAllowBashIfSandboxed": true, "allowUnsandboxedCommands": false, "filesystem": {"denyWrite": [tree], "allowWrite": [scratch]}}));
            settings.insert("permissions".into(), json!({"deny": [format!("Edit(/{tree}/**)"), format!("Write(/{tree}/**)")], "additionalDirectories": [scratch]}));
        }
        let mut args: Vec<String> = [
            "-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--replay-user-messages",
            "--setting-sources", &sources, "--strict-mcp-config", "--system-prompt-snapshot", "off",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        if !settings.is_empty() {
            let file = cx.run_dir.join("settings.json");
            std::fs::write(&file, serde_json::to_vec_pretty(&Value::Object(settings))?)?;
            args.extend(["--settings".into(), file.to_string_lossy().into_owned()]);
        }
        args.extend(["--model".into(), cx.model.clone()]);
        if let Some(e) = &cx.effort {
            args.extend(["--effort".into(), e.clone()]);
        }
        args.extend(["--append-system-prompt-file".into(), append.to_string_lossy().into_owned()]);
        args.extend(["--agents".into(), Value::Object(agents).to_string()]);
        match cx.permission {
            PermissionMode::Ask => args.extend(["--permission-mode".into(), "default".into(), "--permission-prompt-tool".into(), "stdio".into()]),
            PermissionMode::Bypass => args.extend(["--permission-mode".into(), "bypassPermissions".into()]),
        }
        if let Some(shim) = &cx.shim {
            let mcp = cx.run_dir.join("mcp.json");
            std::fs::write(&mcp, serde_json::to_vec_pretty(&json!({"mcpServers": {"gremlet": {"type": "stdio", "command": shim.command, "args": shim.args}}}))?)?;
            args.extend(["--mcp-config".into(), mcp.to_string_lossy().into_owned(), "--allowedTools".into(), "mcp__gremlet".into()]);
        }
        let session_id = match &sc.harness_session_id {
            Some(id) => {
                args.extend(["--resume".into(), id.clone()]);
                id.clone()
            }
            None => {
                let id = uuid::Uuid::new_v4().to_string();
                args.extend(["--session-id".into(), id.clone()]);
                id
            }
        };
        let spec = ProcessSpec { program: program(&sc.host), args, env: base_env(&sc.account, Some(&sc.session_key)), cwd: Some(sc.workspace_root.clone()) };
        let (child, mut native) = JsonlChild::spawn(&sc.host, &spec, &cx.run_dir).await?;
        let writer = child.writer.clone();
        let shared = Arc::new(Mutex::new(Shared { turn_active: true, ..Default::default() }));
        let (tx, rx) = mpsc::unbounded_channel();
        let (steer_tx, mut steer_rx) = mpsc::unbounded_channel::<String>();
        let mut mapper = Mapper {
            shared: shared.clone(),
            tx,
            session_id,
            background: HashSet::new(),
            waiting_background: false,
            usage_by_msg: HashMap::new(),
            emitted_usage: HashSet::new(),
            totals: UsageTotals::default(),
            ended: false,
            steer_texts: Vec::new(),
        };
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    Some(text) = steer_rx.recv() => mapper.steer_texts.push(text),
                    line = native.recv() => match line {
                        Some(NativeLine::Json(v)) => mapper.on_line(v),
                        Some(NativeLine::Text(t)) => mapper.event(AgentRef::Lead, None, EventKind::Raw { native_type: "stdout_text".into(), native: json!(t) }),
                        Some(NativeLine::Eof) | None => {
                            mapper.end(EndReason::HarnessError { code: "process_exited".into(), message: "the harness process exited before the run ended".into(), retryable: true });
                            break;
                        }
                    }
                }
            }
        });
        let mut session = ClaudeSession { child, writer, shared, rx: Some(rx), steer_tx, counter: 0 };
        session.control(json!({"subtype": "initialize"})).await?;
        let Input::Prompt(text) = input;
        session.user(&text, None).await?;
        Ok(Box::new(session))
    }

    async fn backfill(&self, cx: &SessionCx, emitted: &EmittedIndex) -> Result<Vec<Event>> {
        let sid = cx.harness_session_id.as_deref().context("no session id")?;
        let proj = project_dir(cx);
        let mut out = Vec::new();
        let lead = std::fs::read_to_string(proj.join(format!("{sid}.jsonl"))).unwrap_or_default();
        for line in lead.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
            map_message(&line, &AgentRef::Lead, true, &mut out);
        }
        let subdir = proj.join(sid).join("subagents");
        if let Ok(rd) = std::fs::read_dir(&subdir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().map(|x| x != "jsonl").unwrap_or(true) {
                    continue;
                }
                let meta: Value = std::fs::read(p.with_extension("meta.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
                let agent = AgentRef::Subagent {
                    native_ref: meta["toolUseId"].as_str().map(|s| s.to_string()).unwrap_or_else(|| p.file_stem().unwrap().to_string_lossy().into_owned()),
                    handle: meta["agentType"].as_str().map(|s| s.to_string()),
                };
                for line in std::fs::read_to_string(&p).unwrap_or_default().lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
                    map_message(&line, &agent, true, &mut out);
                }
            }
        }
        out.retain(|e| e.item_id.as_ref().map(|id| !emitted.contains(&e.agent, id)).unwrap_or(true));
        Ok(out)
    }
}

impl SpikeProfile for Claude {
    fn accounts(&self) -> Vec<AccountSpec> {
        vec![
            AccountSpec { label: "sub", provider: "anthropic", key_env: None },
            AccountSpec { label: "key", provider: "anthropic", key_env: Some("ANTHROPIC_API_KEY") },
        ]
    }
    fn models(&self, _credential: &Credential) -> Models {
        Models { smallest: "haiku".into(), alternate: "sonnet".into(), effort: None }
    }
    fn workarounds(&self) -> Vec<Workaround> {
        vec![Workaround {
            tests: &["S3"],
            text: "A steer is sent with priority \"next\". The documented and researched \"now\" with a human origin aborted the running tool and ended the turn as aborted_tools with a real model.",
        }, Workaround {
            tests: &["S4", "S5", "S6"],
            text: "Every roster agent is defined with background: true. A subagent the lead runs in the foreground streams none of its messages or usage, only task_started and task_notification.",
        }]
    }
    fn shell_tool_names(&self) -> Vec<&'static str> {
        vec!["bash"]
    }
    fn owner_paths(&self, host: &Host) -> Vec<OwnerPath> {
        let h = &host.home;
        let mut v = vec![OwnerPath { path: h.join(".claude"), kind: OwnerKind::Volatile }];
        for p in ["settings.json", "settings.local.json", "CLAUDE.md", "agents", "commands", "skills", "plugins/installed_plugins.json", "plugins/known_marketplaces.json", "hooks", "keybindings.json"] {
            v.push(OwnerPath { path: h.join(".claude").join(p), kind: OwnerKind::Config });
        }
        v.push(OwnerPath { path: h.join(".claude/.credentials.json"), kind: OwnerKind::CredentialStore });
        v.push(OwnerPath { path: h.join(".claude.json"), kind: OwnerKind::Config });
        v
    }
}

fn main() {
    spike_core::cli::main(Box::new(Claude))
}
