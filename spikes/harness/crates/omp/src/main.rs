//! oh-my-pi adapter for the spike: `omp --mode rpc`, JSONL commands and frames
//! (docs/research/harness-oh-my-pi.md, section 4).

use std::collections::{BTreeMap, HashMap};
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

const VERSION: &str = "19.2.1";

struct Omp;

fn program(host: &Host) -> PathBuf {
    if let Ok(p) = std::env::var("GREMLET_SPIKE_OMP") {
        return PathBuf::from(p);
    }
    // A pinned copy (scripts/pin-harnesses.sh): ~/.bun/bin/omp updates itself.
    let pinned = host.home.join(".gremlet-spike/bin").join(format!("omp-{VERSION}"));
    if pinned.exists() { pinned } else { PathBuf::from("omp") }
}

fn key_var(provider: &str) -> &'static str {
    match provider {
        "anthropic" => "ANTHROPIC_API_KEY",
        "google" => "GEMINI_API_KEY",
        _ => "OPENAI_API_KEY",
    }
}

fn base_env(account: &Account) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    env.insert("PI_CODING_AGENT_DIR".into(), account.home.to_string_lossy().into_owned());
    env.insert("PI_SKIP_VERSION_CHECK".into(), "1".into());
    if let Credential::ApiKey { key, provider } = &account.credential {
        env.insert(key_var(provider).into(), key.0.clone());
    }
    env
}

fn sessions_dir(cx: &SessionCx) -> PathBuf {
    cx.meta_dir.join("omp-sessions")
}

/// The journal of a session in the session directory: `<ts>_<id>.jsonl`.
fn journal(cx: &SessionCx, id: &str) -> Option<PathBuf> {
    let rd = std::fs::read_dir(sessions_dir(cx)).ok()?;
    rd.flatten().map(|e| e.path()).find(|p| {
        let n = p.file_name().unwrap().to_string_lossy().to_string();
        !n.starts_with('.') && n.ends_with(&format!("_{id}.jsonl"))
    })
}

fn tool_origin(name: &str) -> String {
    if name.starts_with("mcp__gremlet") {
        "gremlet".into()
    } else if let Some(rest) = name.strip_prefix("mcp__") {
        format!("mcp:{}", rest.split('_').next().unwrap_or(""))
    } else {
        "builtin".into()
    }
}

fn content_text(c: &Value) -> String {
    match c {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

fn usage_of(m: &Value) -> Option<Usage> {
    let u = m.get("usage")?;
    Some(Usage {
        model: m["model"].as_str().map(|s| format!("{}/{}", m["provider"].as_str().unwrap_or(""), s)),
        input_tokens: u["input"].as_u64().unwrap_or(0) + u["cacheWrite"].as_u64().unwrap_or(0),
        output_tokens: u["output"].as_u64().unwrap_or(0),
        cached_input_tokens: u["cacheRead"].as_u64().unwrap_or(0),
        cost_usd: u["cost"]["total"].as_f64(),
    })
}

/// A finished message, from a frame or from a session file, as events.
fn map_message(m: &Value, agent: &AgentRef, item: Option<String>, backfilled: bool, steers: &mut Vec<String>, out: &mut Vec<Event>) {
    let ev = |item: Option<String>, kind: EventKind| Event { agent: agent.clone(), item_id: item, backfilled, kind };
    match m["role"].as_str().unwrap_or("") {
        "assistant" => {
            for (i, b) in m["content"].as_array().into_iter().flatten().enumerate() {
                let id = item.as_ref().map(|x| format!("{x}:{i}"));
                match b["type"].as_str().unwrap_or("") {
                    "text" => out.push(ev(id, EventKind::Message { text: b["text"].as_str().unwrap_or("").into(), is_final: m["stopReason"] == "stop" })),
                    "thinking" => {
                        if let Some(t) = b["thinking"].as_str().filter(|t| !t.is_empty()) {
                            out.push(ev(id, EventKind::Reasoning { text: t.into() }));
                        }
                    }
                    "toolCall" if backfilled => {
                        let name = b["name"].as_str().unwrap_or("").to_string();
                        out.push(ev(b["id"].as_str().map(|s| s.into()), EventKind::ToolCall { origin: tool_origin(&name), name, input: b["arguments"].clone() }));
                    }
                    _ => {}
                }
            }
            if let Some(u) = usage_of(m) {
                out.push(ev(None, EventKind::Usage(u)));
            }
        }
        "user" => {
            let text = content_text(&m["content"]);
            if let Some(pos) = steers.iter().position(|s| text.contains(s.as_str())) {
                steers.remove(pos);
                out.push(ev(item, EventKind::SteerAccepted { text }));
            } else {
                out.push(ev(item, EventKind::Input { source: "trigger".into(), text }));
            }
        }
        "toolResult" if backfilled => {
            out.push(ev(m["toolCallId"].as_str().map(|s| s.into()), EventKind::ToolResult { status: if m["isError"].as_bool().unwrap_or(false) { "error".into() } else { "ok".into() }, output: content_text(&m["content"]) }));
        }
        _ => {}
    }
}

#[derive(Default)]
struct Shared {
    running: bool,
    /// permission id -> (ui request id, approve option, deny option)
    permissions: HashMap<String, (String, String, String)>,
}

struct Mapper {
    shared: Arc<Mutex<Shared>>,
    writer: JsonlWriter,
    tx: mpsc::UnboundedSender<AdapterOutput>,
    handles: HashMap<String, String>,
    steers: Vec<String>,
    totals: UsageTotals,
    pending_end: Option<EndReason>,
    settled: bool,
    session_id: String,
    ended: bool,
}

impl Mapper {
    fn send(&self, o: AdapterOutput) {
        let _ = self.tx.send(o);
    }
    fn event(&self, agent: AgentRef, item: Option<String>, kind: EventKind) {
        self.send(AdapterOutput::Event(Event { agent, item_id: item, backfilled: false, kind }));
    }
    async fn finish(&mut self, reason: EndReason) {
        if self.ended {
            return;
        }
        self.pending_end = Some(reason);
        let _ = self.writer.send(&json!({"id": "gremlet-final-state", "type": "get_state"})).await;
    }
    fn end(&mut self) {
        if self.ended {
            return;
        }
        self.ended = true;
        self.shared.lock().unwrap().running = false;
        let reason = self.pending_end.clone().unwrap_or(EndReason::Completed);
        self.send(AdapterOutput::Ended(EndReport { reason, harness_session_id: self.session_id.clone(), usage: self.totals.clone() }));
    }

    fn map_frame(&mut self, f: &Value, agent: &AgentRef) {
        match f["type"].as_str().unwrap_or("") {
            "message_update" => {
                let e = &f["assistantMessageEvent"];
                let kind = match e["type"].as_str() {
                    Some("text_delta") => DeltaKind::Text,
                    Some("thinking_delta") => DeltaKind::Reasoning,
                    _ => return,
                };
                self.send(AdapterOutput::Delta(Delta { agent: agent.clone(), item_id: f["messageId"].as_str().map(|s| s.into()), kind, text: e["delta"].as_str().unwrap_or("").into() }));
            }
            "message_end" => {
                let mut out = Vec::new();
                map_message(&f["message"], agent, f["messageId"].as_str().map(|s| s.into()).or(f["message"]["responseId"].as_str().map(|s| s.into())), false, &mut self.steers, &mut out);
                for e in out {
                    if let EventKind::Usage(u) = &e.kind {
                        self.totals.add(u);
                    }
                    self.send(AdapterOutput::Event(e));
                }
            }
            "tool_execution_start" => {
                let name = f["toolName"].as_str().unwrap_or("").to_string();
                self.event(agent.clone(), f["toolCallId"].as_str().map(|s| s.into()), EventKind::ToolCall { origin: tool_origin(&name), name, input: f["args"].clone() });
            }
            "tool_execution_end" => {
                let status = if f["isError"].as_bool().unwrap_or(false) { "error" } else { "ok" };
                self.event(agent.clone(), f["toolCallId"].as_str().map(|s| s.into()), EventKind::ToolResult { status: status.into(), output: content_text(&f["result"]["content"]) });
            }
            "auto_retry_start" | "auto_compaction_start" => {
                self.event(agent.clone(), None, EventKind::Notice { level: "warn".into(), code: f["type"].as_str().unwrap_or("").into(), text: f.to_string() });
            }
            "message_start" | "tool_execution_update" | "turn_start" | "turn_end" | "agent_start" | "agent_end" | "advisor_cost_changed" | "available_commands_update" | "auto_retry_end" | "auto_compaction_end" => {}
            other => {
                self.event(agent.clone(), None, EventKind::Raw { native_type: other.into(), native: f.clone() });
            }
        }
    }

    async fn on_frame(&mut self, f: Value) {
        if self.ended {
            return;
        }
        match f["type"].as_str().unwrap_or("") {
            "response" => {
                if f["id"] == "gremlet-final-state" {
                    if let Some(id) = f["data"]["sessionId"].as_str() {
                        self.session_id = id.to_string();
                    }
                    self.end();
                } else if f["success"] == false {
                    self.event(AgentRef::Lead, None, EventKind::Notice { level: "error".into(), code: format!("command_failed:{}", f["command"].as_str().unwrap_or("")), text: f["error"].to_string() });
                }
            }
            "prompt_result" => {
                let reason = match f["status"].as_str() {
                    Some("completed") => EndReason::Completed,
                    Some("aborted") => EndReason::Interrupted,
                    _ => {
                        let err = &f["error"];
                        match err["httpStatus"].as_i64() {
                            Some(429) => EndReason::Limit { resets_at: None },
                            Some(401) | Some(403) => EndReason::AuthRequired,
                            _ => EndReason::HarnessError { code: err["code"].as_str().unwrap_or("error").into(), message: err["message"].as_str().unwrap_or(&err.to_string()).into(), retryable: err["retryable"].as_bool().unwrap_or(false) },
                        }
                    }
                };
                // Quiescence (section 3.5): detached subagents may still run after the prompt.
                if f["sessionSettled"].as_bool().unwrap_or(false) || self.settled || reason != EndReason::Completed {
                    self.finish(reason).await;
                } else {
                    self.pending_end = Some(reason);
                }
            }
            "session_settled" => {
                self.settled = true;
                if let Some(r) = self.pending_end.clone() {
                    self.finish(r).await;
                }
            }
            "subagent_lifecycle" => {
                let p = &f["payload"];
                let id = p["id"].as_str().unwrap_or("").to_string();
                let handle = p["agent"].as_str().map(|s| s.to_string());
                if let Some(h) = &handle {
                    self.handles.insert(id.clone(), h.clone());
                }
                match p["status"].as_str() {
                    Some("started") => self.event(AgentRef::Lead, p["parentToolCallId"].as_str().map(|s| s.into()), EventKind::SubagentStarted { handle, native_ref: id, task: None }),
                    Some(_) => self.event(AgentRef::Lead, p["parentToolCallId"].as_str().map(|s| s.into()), EventKind::SubagentEnded { native_ref: id, result: p["status"].as_str().map(|s| s.into()) }),
                    None => {}
                }
            }
            "subagent_event" => {
                let p = &f["payload"];
                let id = p["id"].as_str().unwrap_or("").to_string();
                let agent = AgentRef::Subagent { handle: self.handles.get(&id).cloned(), native_ref: id };
                let inner = p["event"].clone();
                self.map_frame(&inner, &agent);
            }
            "subagent_progress" | "queue_update" | "ready" => {}
            "extension_ui_request" => {
                let id = f["id"].as_str().unwrap_or("").to_string();
                let method = f["method"].as_str().unwrap_or("");
                let title = f["title"].as_str().unwrap_or("");
                if method == "select" && title.starts_with("Allow tool:") {
                    let tool = title.trim_start_matches("Allow tool:").trim().to_string();
                    let opts: Vec<String> = f["options"].as_array().into_iter().flatten().filter_map(|o| o.as_str().map(|s| s.to_string())).collect();
                    let approve = opts.iter().find(|o| o.as_str() == "Approve").or(opts.first()).cloned().unwrap_or_default();
                    let deny = opts.iter().find(|o| o.as_str() == "Deny").or(opts.last()).cloned().unwrap_or_default();
                    self.shared.lock().unwrap().permissions.insert(id.clone(), (id.clone(), approve, deny));
                    self.event(AgentRef::Lead, None, EventKind::PermissionRequested { id: PermissionId(id.clone()), tool: tool.clone(), input: f.clone() });
                    self.send(AdapterOutput::Permission(PermissionRequest { id: PermissionId(id), agent: AgentRef::Lead, tool, input: json!({"title": title}) }));
                } else if matches!(method, "select" | "confirm" | "input" | "editor") {
                    let _ = self.writer.send(&json!({"type": "extension_ui_response", "id": id, "cancelled": true})).await;
                    self.event(AgentRef::Lead, None, EventKind::Raw { native_type: format!("extension_ui_request:{method}"), native: f.clone() });
                }
            }
            _ => self.map_frame(&f, &AgentRef::Lead),
        }
    }
}

struct OmpSession {
    child: JsonlChild,
    writer: JsonlWriter,
    shared: Arc<Mutex<Shared>>,
    rx: Option<mpsc::UnboundedReceiver<AdapterOutput>>,
    steer_tx: mpsc::UnboundedSender<String>,
    counter: u64,
}

impl OmpSession {
    async fn command(&mut self, mut cmd: Value) -> Result<()> {
        self.counter += 1;
        cmd["id"] = json!(format!("gremlet-{}", self.counter));
        self.writer.send(&cmd).await
    }
}

#[async_trait]
impl HarnessSession for OmpSession {
    fn events(&mut self) -> BoxStream<'static, AdapterOutput> {
        Box::pin(tokio_stream::wrappers::UnboundedReceiverStream::new(self.rx.take().expect("events() is taken once")))
    }
    async fn deliver(&mut self, message: Message, mode: DeliverMode) -> Result<Delivery> {
        if !self.shared.lock().unwrap().running {
            return Ok(Delivery::NotRunning);
        }
        if mode == DeliverMode::Interrupt {
            self.command(json!({"type": "abort"})).await?;
            return Ok(Delivery::NotRunning);
        }
        let _ = self.steer_tx.send(message.text.clone());
        self.command(json!({"type": "steer", "message": message.text})).await?;
        Ok(Delivery::Accepted)
    }
    async fn interrupt(&mut self) -> Result<()> {
        self.command(json!({"type": "abort"})).await
    }
    async fn answer_permission(&mut self, request: PermissionId, decision: PermissionDecision) -> Result<()> {
        let (id, approve, deny) = self.shared.lock().unwrap().permissions.remove(&request.0).context("unknown permission request")?;
        let value = if matches!(decision, PermissionDecision::Allow) { approve } else { deny };
        self.writer.send(&json!({"type": "extension_ui_response", "id": id, "value": value})).await
    }
    async fn shutdown(&mut self, grace: Duration) -> Result<()> {
        self.child.shutdown(grace).await?;
        Ok(())
    }
    fn pid(&self) -> Option<u32> {
        Some(self.child.pid)
    }
}

/// TTSR rules for one path trigger. The file tools are matched by path scope with a catch-all
/// condition (edit and write match the condition against the new content, not the path); the
/// shell is matched by a second rule whose condition is the glob's literal prefix.
fn ttsr_rules(t: &PathTrigger) -> Vec<(String, String)> {
    let description = format!("Rule {} for {}", t.key, t.globs.join(", "));
    let mut scope = Vec::new();
    for tool in ["read", "write", "edit"] {
        for g in &t.globs {
            scope.push(format!("tool:{tool}({g})"));
            scope.push(format!("tool:{tool}(**/{g})"));
        }
    }
    let files = format!("---\ndescription: {description}\ncondition: \".\"\nscope: {:?}\n---\n{}\n", scope.join(", "), t.text);
    let prefixes: Vec<String> = t.globs.iter().map(|g| g.split(['*', '?', '[', '{']).next().unwrap_or("").to_string()).filter(|p| !p.is_empty()).collect();
    let condition = prefixes.iter().map(|p| p.chars().map(|c| if c.is_ascii_alphanumeric() || c == '/' || c == '_' || c == '-' { c.to_string() } else { format!("\\{c}") }).collect::<String>()).collect::<Vec<_>>().join("|");
    let shell = format!("---\ndescription: {description} (shell)\ncondition: {condition:?}\nscope: \"tool:bash\"\n---\n{}\n", t.text);
    vec![(t.key.clone(), files), (format!("{}-shell", t.key), shell)]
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

fn blob_refs(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in text.split("blob:sha256:").skip(1) {
        let h: String = part.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
        if h.len() == 64 && !out.contains(&h) {
            out.push(h);
        }
    }
    out
}

#[async_trait]
impl HarnessAdapter for Omp {
    fn descriptor(&self) -> HarnessDescriptor {
        HarnessDescriptor {
            name: "omp".into(),
            tested_version: VERSION.into(),
            official_client_of: vec![],
            capabilities: Capabilities {
                text_deltas: true,
                reasoning: "thinking blocks when the provider returns them".into(),
                steer: "yes, backgrounds a long tool".into(),
                interrupt: true,
                subagent_events: "live after subscribing, attributed".into(),
                subagent_model: true,
                subagent_tools: "built-in tools only; MCP tools always available".into(),
                permission_prompts: "yes; none for subagents".into(),
                sandbox: "none".into(),
                cost_reported: true,
                limit_report: "on demand through a CLI command".into(),
                relocation: "native".into(),
            },
        }
    }

    async fn probe(&self, host: &Host) -> Result<Installation> {
        let prog = program(host);
        let tmp = std::env::temp_dir().join("gremlet-omp-probe");
        std::fs::create_dir_all(&tmp)?;
        let mut env = BTreeMap::new();
        env.insert("PI_CODING_AGENT_DIR".into(), tmp.to_string_lossy().into_owned());
        let (code, out, err) = run_capture(host, &ProcessSpec { program: prog.clone(), args: vec!["--version".into()], env, cwd: None }, Duration::from_secs(30)).await?;
        if code != 0 {
            bail!("omp --version failed: {err}");
        }
        Ok(Installation { program: prog, version: out.trim().trim_start_matches("omp/").to_string() })
    }

    async fn account_status(&self, host: &Host, account: &Account) -> Result<AccountStatus> {
        let prog = program(host);
        let env = base_env(account);
        let mut status = AccountStatus::default();
        let (_c, out, err) = run_capture(host, &ProcessSpec { program: prog.clone(), args: vec!["usage".into(), "--json".into()], env: env.clone(), cwd: Some(account.home.clone()) }, Duration::from_secs(60)).await?;
        let v: Value = serde_json::from_str(out.trim()).unwrap_or(Value::Null);
        if v.is_null() {
            status.notes.push(format!("usage --json was not JSON: {}", err.lines().last().unwrap_or("").trim()));
        }
        for r in v["reports"].as_array().into_iter().flatten() {
            let md = &r["metadata"];
            if status.identity_hint.is_none() {
                status.identity_hint = md["email"].as_str().map(|s| s.to_string()).or(md["orgName"].as_str().map(|s| s.to_string()));
                status.plan = md["planType"].as_str().map(|s| format!("{} {}", r["provider"].as_str().unwrap_or(""), s));
            }
            status.signed_in = true;
            for l in r["limits"].as_array().into_iter().flatten() {
                status.limits.push(LimitWindow {
                    name: format!("{}:{}", r["provider"].as_str().unwrap_or(""), l["window"]["id"].as_str().or(l["id"].as_str()).unwrap_or("window")),
                    used_fraction: l["amount"]["usedFraction"].as_f64(),
                    resets_at: l["window"]["resetsAt"].as_str().map(|s| s.to_string()).or(l["window"]["resetsAt"].as_i64().map(|t| t.to_string())),
                    status: l["status"].as_str().map(|s| s.to_string()),
                });
            }
        }
        if !status.signed_in {
            let (_c, out, _e) = run_capture(host, &ProcessSpec { program: prog, args: vec!["usage".into(), "accounts".into()], env, cwd: Some(account.home.clone()) }, Duration::from_secs(60)).await?;
            let lines: Vec<&str> = out.lines().filter(|l| !l.trim().is_empty()).collect();
            status.notes.push(format!("usage accounts printed {} lines", lines.len()));
            if lines.iter().any(|l| l.contains("email:") || l.contains("org:")) {
                status.signed_in = true;
                status.identity_hint = lines.iter().find_map(|l| l.split("email:").nth(1).map(|r| r.split(['|', ' ']).next().unwrap_or("").to_string()));
            }
        }
        if account.credential.is_api_key() {
            status.signed_in = true;
            status.identity_hint.get_or_insert_with(|| format!("api key ({})", key_var(account.credential.provider())));
        }
        Ok(status)
    }

    fn login_command(&self, host: &Host, account: &Account) -> Result<ProcessSpec> {
        std::fs::create_dir_all(&account.home)?;
        let provider = match account.credential.provider() {
            "openai" => "openai-codex".to_string(),
            "google" => std::env::var("GREMLET_SPIKE_OMP_GOOGLE_PROVIDER").unwrap_or_else(|_| "antigravity-cli".into()),
            p => p.to_string(),
        };
        let mut env = BTreeMap::new();
        env.insert("PI_CODING_AGENT_DIR".into(), account.home.to_string_lossy().into_owned());
        Ok(ProcessSpec { program: program(host), args: vec!["login".into(), provider], env, cwd: Some(account.home.clone()) })
    }

    fn session_layout(&self, cx: &SessionCx) -> Result<SessionLayout> {
        let id = cx.harness_session_id.as_deref().context("no session id")?;
        let j = journal(cx, id).with_context(|| format!("no journal for session {id} in {}", sessions_dir(cx).display()))?;
        let rel = |p: &Path| p.strip_prefix(&cx.meta_dir).unwrap().to_path_buf();
        let mut files = vec![BundleFile { root: BundleRoot::Meta, rel: rel(&j), line_delimited: true, append_only: false }];
        let mut text = std::fs::read_to_string(&j).unwrap_or_default();
        let artifacts = j.with_extension("");
        if let Ok(rd) = std::fs::read_dir(&artifacts) {
            let mut names: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_file() && !p.file_name().unwrap().to_string_lossy().starts_with('.')).collect();
            names.sort();
            for p in names {
                let jsonl = p.extension().map(|e| e == "jsonl").unwrap_or(false);
                if jsonl {
                    text.push_str(&std::fs::read_to_string(&p).unwrap_or_default());
                }
                files.push(BundleFile { root: BundleRoot::Meta, rel: rel(&p), line_delimited: jsonl, append_only: false });
            }
        }
        for h in blob_refs(&text) {
            let b = cx.account.home.join("blobs").join(&h);
            if b.exists() {
                files.push(BundleFile { root: BundleRoot::AccountHome, rel: PathBuf::from("blobs").join(h), line_delimited: false, append_only: false });
            }
        }
        Ok(SessionLayout {
            files,
            left_out: vec!["agent.db (login, usage caches)".into(), "history and title databases".into(), "the daemon's cache and ~/.omp/run leases".into(), "lock files".into()],
        })
    }

    async fn import_session(&self, cx: &SessionCx, bundle: &Bundle) -> Result<ImportReport> {
        // Use oh-my-pi's own transfer: put the files where pack expects them, pack, then unpack
        // with the new working directory, which rewrites the header and tells the model.
        let staging = cx.meta_dir.join("import-staging");
        let _ = std::fs::remove_dir_all(&staging);
        let staged = SessionCx { meta_dir: staging.clone(), ..cx.clone() };
        spike_core::bundle::place_verbatim(bundle, &staged)?;
        let journal_file = bundle.files.iter().find(|f| f.root == BundleRoot::Meta && f.rel.extension().map(|e| e == "jsonl").unwrap_or(false) && f.rel.components().count() == 2).context("no journal in the bundle")?;
        let staged_journal = staging.join(&journal_file.rel);
        let tar = cx.meta_dir.join("import.tar");
        let host = &cx.host;
        let env = base_env(&cx.account);
        let (code, out, err) = run_capture(host, &ProcessSpec { program: program(host), args: vec!["session".into(), "pack".into(), staged_journal.to_string_lossy().into_owned(), tar.to_string_lossy().into_owned()], env: env.clone(), cwd: Some(cx.workspace_root.clone()) }, Duration::from_secs(60)).await?;
        if code != 0 {
            bail!("omp session pack failed: {} {}", out.trim(), err.trim());
        }
        let (code, out, err) = run_capture(host, &ProcessSpec { program: program(host), args: vec!["session".into(), "unpack".into(), tar.to_string_lossy().into_owned(), "--cwd".into(), cx.workspace_root.to_string_lossy().into_owned()], env, cwd: Some(cx.workspace_root.clone()) }, Duration::from_secs(60)).await?;
        if code != 0 {
            bail!("omp session unpack failed: {} {}", out.trim(), err.trim());
        }
        let printed = out.lines().map(|l| l.trim()).find(|l| l.ends_with(".jsonl")).map(PathBuf::from).context(format!("unpack printed no session path: {out}"))?;
        let target_dir = sessions_dir(cx);
        std::fs::create_dir_all(&target_dir)?;
        let name = printed.file_name().unwrap().to_owned();
        std::fs::rename(&printed, target_dir.join(&name))?;
        let art = printed.with_extension("");
        if art.exists() {
            std::fs::rename(&art, target_dir.join(art.file_name().unwrap()))?;
        }
        let _ = std::fs::remove_dir_all(&staging);
        let _ = std::fs::remove_file(&tar);
        Ok(ImportReport {
            harness_session_id: bundle.origin.harness_session_id.clone(),
            rewritten: vec![
                "omp session unpack: the journal header's cwd rewritten to the new workspace root, and a session-transfer 'arrived' entry appended (model-visible)".into(),
                format!("adapter: the unpacked journal moved from the account home's per-directory bucket to the session directory {}", target_dir.display()),
            ],
            not_carried: vec!["agent.db usage caches, history, leases (left out by design)".into()],
            notes: vec![format!("unpack wrote {}", printed.display())],
        })
    }

    async fn start(&self, cx: &RunCx, input: Input) -> Result<Box<dyn HarnessSession>> {
        let sc = &cx.session;
        let ext = cx.run_dir.join("ext");
        std::fs::create_dir_all(ext.join("agents"))?;
        for a in &cx.team.roster {
            std::fs::write(ext.join("agents").join(format!("{}.md", a.handle)), front_matter(a))?;
        }
        // Section 20 (S10): each path trigger as a time-travelling stream rule in the run's
        // extension directory, scoped to the file tools and the shell on the trigger's paths.
        if !cx.context.triggers.is_empty() {
            std::fs::create_dir_all(ext.join("rules"))?;
            for t in &cx.context.triggers {
                for (name, text) in ttsr_rules(t) {
                    std::fs::write(ext.join("rules").join(format!("{name}.md")), text)?;
                }
            }
        }
        let overlay = cx.run_dir.join("overlay.yml");
        std::fs::write(&overlay, "mcp:\n  shared: false\ntools:\n  commands: false\n")?;
        let append = cx.run_dir.join("append-system-prompt.md");
        std::fs::write(&append, &cx.team.lead_instructions)?;
        std::fs::create_dir_all(sessions_dir(sc))?;
        let mut args: Vec<String> = vec!["--mode".into(), "rpc".into(), "--cwd".into(), sc.workspace_root.to_string_lossy().into_owned(), "--session-dir".into(), sessions_dir(sc).to_string_lossy().into_owned()];
        args.extend(["--model".into(), cx.model.clone()]);
        if let Some(e) = &cx.effort {
            args.extend(["--thinking".into(), e.clone()]);
        }
        args.extend(["--config".into(), overlay.to_string_lossy().into_owned(), "--no-extensions".into(), "-e".into(), ext.to_string_lossy().into_owned()]);
        args.extend(["--append-system-prompt".into(), append.to_string_lossy().into_owned()]);
        if cx.context.native_files == NativeFiles::Hide {
            args.extend(["--no-context-files".into(), "--no-rules".into()]);
        }
        args.extend(["--approval-mode".into(), match cx.permission { PermissionMode::Ask => "always-ask".into(), PermissionMode::Bypass => "yolo".into() }]);
        if let Some(shim) = &cx.shim {
            let mcp = json!({"mcpServers": {"gremlet": {"command": shim.command, "args": shim.args}}});
            if std::env::var("GREMLET_SPIKE_OMP_MCP").as_deref() == Ok("workspace") {
                let dir = sc.workspace_root.join(".omp");
                std::fs::create_dir_all(&dir)?;
                std::fs::write(dir.join("mcp.json"), serde_json::to_vec_pretty(&mcp)?)?;
            } else {
                let plugin = cx.run_dir.join("plugin");
                std::fs::create_dir_all(&plugin)?;
                std::fs::write(plugin.join("plugin.json"), serde_json::to_vec_pretty(&json!({"name": "gremlet", "version": "0.0.0", "description": "Gremlet toolset"}))?)?;
                std::fs::write(plugin.join(".mcp.json"), serde_json::to_vec_pretty(&mcp)?)?;
                args.extend(["--plugin-dir".into(), plugin.to_string_lossy().into_owned()]);
            }
        }
        if let Some(id) = &sc.harness_session_id {
            args.extend(["--resume".into(), id.clone()]);
        }
        let spec = ProcessSpec { program: program(&sc.host), args, env: base_env(&sc.account), cwd: Some(sc.workspace_root.clone()) };
        let (child, mut native) = JsonlChild::spawn(&sc.host, &spec, &cx.run_dir).await?;
        let writer = child.writer.clone();
        let shared = Arc::new(Mutex::new(Shared { running: true, ..Default::default() }));
        let (tx, rx) = mpsc::unbounded_channel();
        let (steer_tx, mut steer_rx) = mpsc::unbounded_channel::<String>();
        let (ready_tx, ready_rx) = tokio::sync::oneshot::channel::<()>();
        let mut mapper = Mapper {
            shared: shared.clone(),
            writer: writer.clone(),
            tx,
            handles: HashMap::new(),
            steers: Vec::new(),
            totals: UsageTotals::default(),
            pending_end: None,
            settled: false,
            session_id: sc.harness_session_id.clone().unwrap_or_default(),
            ended: false,
        };
        tokio::spawn(async move {
            let mut ready_tx = Some(ready_tx);
            let mut chunks: HashMap<String, Vec<Option<Vec<u8>>>> = HashMap::new();
            loop {
                tokio::select! {
                    Some(text) = steer_rx.recv() => mapper.steers.push(text),
                    line = native.recv() => match line {
                        Some(NativeLine::Json(v)) => {
                            if v["type"] == "ready" {
                                if let Some(t) = ready_tx.take() { let _ = t.send(()); }
                                continue;
                            }
                            if v["type"] == "rpc_chunk" {
                                let id = v["chunkId"].as_str().unwrap_or("").to_string();
                                let count = v["count"].as_u64().unwrap_or(1) as usize;
                                let slot = chunks.entry(id.clone()).or_insert_with(|| vec![None; count]);
                                let idx = v["index"].as_u64().unwrap_or(0) as usize;
                                if idx < slot.len() {
                                    slot[idx] = Some(decode_b64(v["data"].as_str().unwrap_or("")));
                                }
                                if slot.iter().all(|c| c.is_some()) {
                                    let bytes: Vec<u8> = chunks.remove(&id).unwrap().into_iter().flatten().flatten().collect();
                                    if let Ok(full) = serde_json::from_slice::<Value>(&bytes) { mapper.on_frame(full).await; }
                                }
                                continue;
                            }
                            mapper.on_frame(v).await;
                        }
                        Some(NativeLine::Text(_)) => {}
                        Some(NativeLine::Eof) | None => {
                            if !mapper.ended {
                                mapper.pending_end = Some(EndReason::HarnessError { code: "process_exited".into(), message: "omp exited before the run ended".into(), retryable: true });
                                mapper.end();
                            }
                            break;
                        }
                    }
                }
            }
        });
        tokio::time::timeout(Duration::from_secs(60), ready_rx).await.context("omp did not send ready")?.ok();
        let mut session = OmpSession { child, writer, shared, rx: Some(rx), steer_tx, counter: 0 };
        session.command(json!({"type": "negotiate_protocol", "protocolVersion": 2})).await?;
        session.command(json!({"type": "set_event_filter", "events": null, "messageUpdates": "delta"})).await?;
        session.command(json!({"type": "set_subagent_subscription", "level": "events"})).await?;
        if std::env::var("GREMLET_SPIKE_OMP_INTERRUPT_MODE").as_deref() == Ok("wait") {
            session.command(json!({"type": "set_interrupt_mode", "mode": "wait"})).await?;
        }
        let Input::Prompt(text) = input;
        session.command(json!({"type": "prompt", "message": text})).await?;
        Ok(Box::new(session))
    }

    async fn backfill(&self, cx: &SessionCx, emitted: &EmittedIndex) -> Result<Vec<Event>> {
        let id = cx.harness_session_id.as_deref().context("no session id")?;
        let j = journal(cx, id).context("no journal")?;
        let mut out = Vec::new();
        let mut none = Vec::new();
        let read = |p: &Path, agent: &AgentRef, out: &mut Vec<Event>, none: &mut Vec<String>| {
            for line in std::fs::read_to_string(p).unwrap_or_default().lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
                if line["type"] == "message" {
                    map_message(&line["message"], agent, line["id"].as_str().map(|s| s.into()), true, none, out);
                }
            }
        };
        read(&j, &AgentRef::Lead, &mut out, &mut none);
        if let Ok(rd) = std::fs::read_dir(j.with_extension("")) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().map(|x| x != "jsonl").unwrap_or(true) || p.file_name().unwrap().to_string_lossy().starts_with('.') {
                    continue;
                }
                let native = p.file_stem().unwrap().to_string_lossy().into_owned();
                let first: Value = std::fs::read_to_string(&p).ok().and_then(|t| t.lines().next().and_then(|l| serde_json::from_str(l).ok())).unwrap_or(Value::Null);
                let handle = first["agent"].as_str().or(first["agentName"].as_str()).map(|s| s.to_string()).or_else(|| {
                    std::fs::read_to_string(&p).ok().and_then(|t| t.split("\"agent\":\"").nth(1).and_then(|r| r.split('"').next()).map(|s| s.to_string()))
                });
                read(&p, &AgentRef::Subagent { native_ref: native, handle }, &mut out, &mut none);
            }
        }
        out.retain(|e| e.item_id.as_ref().map(|i| !emitted.contains(&e.agent, i)).unwrap_or(true));
        Ok(out)
    }
}

fn decode_b64(s: &str) -> Vec<u8> {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let Some(v) = T.iter().position(|&t| t == c) else { continue };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

impl SpikeProfile for Omp {
    fn accounts(&self) -> Vec<AccountSpec> {
        vec![
            AccountSpec { label: "sub", provider: "openai", key_env: None },
            AccountSpec { label: "anthropic", provider: "anthropic", key_env: None },
            AccountSpec { label: "google", provider: "google", key_env: None },
            AccountSpec { label: "key", provider: "openai", key_env: Some("OPENAI_API_KEY") },
        ]
    }
    fn models(&self, credential: &Credential) -> Models {
        let env = |k: &str, d: &str| std::env::var(k).unwrap_or_else(|_| d.into());
        let effort = Some("low".into());
        if credential.is_api_key() {
            return Models { smallest: env("GREMLET_SPIKE_OMP_KEY_MODEL", "openai/gpt-5.4-mini"), alternate: "openai/gpt-5.4".into(), effort };
        }
        match credential.provider() {
            "google" => Models { smallest: env("GREMLET_SPIKE_OMP_GOOGLE_MODEL", "antigravity-cli/gemini-3.8-flash"), alternate: env("GREMLET_SPIKE_OMP_GOOGLE_ALT", "antigravity-cli/gemini-4-carbon"), effort },
            "anthropic" => Models { smallest: env("GREMLET_SPIKE_OMP_ANTHROPIC_MODEL", "anthropic/claude-haiku-5-5"), alternate: env("GREMLET_SPIKE_OMP_ANTHROPIC_ALT", "anthropic/claude-sonnet-5-5"), effort },
            _ => Models { smallest: "openai-codex/gpt-6-luna".into(), alternate: "openai-codex/gpt-6.1-terra".into(), effort },
        }
    }
    fn workarounds(&self) -> Vec<Workaround> {
        vec![]
    }
    fn shell_tool_names(&self) -> Vec<&'static str> {
        vec!["bash"]
    }
    fn owner_paths(&self, host: &Host) -> Vec<OwnerPath> {
        let o = host.home.join(".omp");
        let a = o.join("agent");
        let mut v = vec![OwnerPath { path: o.clone(), kind: OwnerKind::Volatile }];
        for p in ["models.yml", "agents", "extensions", "AGENTS.md", "SYSTEM.md", "config.yml"] {
            v.push(OwnerPath { path: a.join(p), kind: OwnerKind::Config });
        }
        v.push(OwnerPath { path: o.join("plugins/omp-plugins.lock.json"), kind: OwnerKind::Config });
        v.push(OwnerPath { path: o.join("marketplaces.json"), kind: OwnerKind::Config });
        v.push(OwnerPath { path: a.join("agent.db"), kind: OwnerKind::CredentialStore });
        v
    }
}

fn main() {
    spike_core::cli::main(Box::new(Omp))
}
