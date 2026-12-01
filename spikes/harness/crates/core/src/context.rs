//! Section 20 of docs/architecture.md: path-triggered rules (S10) and native instruction files
//! kept out of a checkout (S11), section 20.13. Also the tool hook that delivers a path trigger
//! natively (`spike-shim context-hook`), shared by the Claude Code and Codex adapters.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::bundle::sha256_hex;
use crate::contract::*;
use crate::drive::{Action, RunLog};
use crate::report::TestReport;
use crate::tests::{nonce, short, RunOpts, Runner};

// ------------------------------------------------------------------ matching

/// Glob over `/`-separated paths: `**` is any number of segments, `*` and `?` stay in a segment.
pub fn glob_match(pattern: &str, path: &str) -> bool {
    fn wild(p: &[u8], s: &[u8]) -> bool {
        match (p.first(), s.first()) {
            (None, None) => true,
            (Some(b'*'), _) => wild(&p[1..], s) || (!s.is_empty() && wild(p, &s[1..])),
            (Some(b'?'), Some(_)) => wild(&p[1..], &s[1..]),
            (Some(a), Some(b)) if a == b => wild(&p[1..], &s[1..]),
            _ => false,
        }
    }
    fn seg(p: &[&str], s: &[&str]) -> bool {
        match p.first() {
            None => s.is_empty(),
            Some(&"**") => (0..=s.len()).any(|i| seg(&p[1..], &s[i..])),
            Some(pp) => !s.is_empty() && wild(pp.as_bytes(), s[0].as_bytes()) && seg(&p[1..], &s[1..]),
        }
    }
    let p: Vec<&str> = pattern.split('/').filter(|s| !s.is_empty() && *s != ".").collect();
    let s: Vec<&str> = path.split('/').filter(|s| !s.is_empty() && *s != ".").collect();
    seg(&p, &s)
}

/// Candidate paths in a tool's input. With `commands`, the words of a shell command count too
/// (the native hook sees every tool); without, only values that are a single path and the file
/// headers of a patch (the watcher, which by design sees file tools only).
pub fn tool_paths(input: &Value, commands: bool) -> Vec<String> {
    fn collect(v: &Value, commands: bool, out: &mut Vec<String>) {
        match v {
            Value::String(s) if s.contains(char::is_whitespace) => {
                for line in s.lines() {
                    for prefix in ["*** Add File: ", "*** Update File: ", "*** Delete File: ", "*** Move to: "] {
                        if let Some(p) = line.trim().strip_prefix(prefix) {
                            out.push(p.trim().to_string());
                        }
                    }
                }
                if commands {
                    out.extend(s.split(|c: char| c.is_whitespace() || "\"'`;|&<>()".contains(c)).filter(|w| !w.is_empty()).map(|w| w.to_string()));
                }
            }
            Value::String(s) if !s.is_empty() => out.push(s.clone()),
            Value::Array(a) => a.iter().for_each(|x| collect(x, commands, out)),
            Value::Object(m) => m.values().for_each(|x| collect(x, commands, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    collect(input, commands, &mut out);
    out
}

/// A tool path relative to the workspace root (absolute paths under the root, `./x`, `x`).
pub fn relative_to(root: &Path, p: &str) -> String {
    let p = p.trim();
    let r = root.to_string_lossy().trim_end_matches('/').to_string();
    let mut roots = vec![r.clone()];
    if let Some(x) = r.strip_prefix("/private") {
        roots.push(x.to_string());
    } else {
        roots.push(format!("/private{r}"));
    }
    for root in &roots {
        if let Some(rest) = p.strip_prefix(root.as_str()) {
            if rest.is_empty() || rest.starts_with('/') {
                return rest.trim_start_matches('/').to_string();
            }
        }
    }
    p.trim_start_matches("./").to_string()
}

pub fn matches(t: &PathTrigger, root: &Path, paths: &[String]) -> bool {
    paths.iter().any(|p| {
        let rel = relative_to(root, p);
        !rel.starts_with('/') && t.globs.iter().any(|g| glob_match(g, &rel))
    })
}

// ------------------------------------------------------------------ the native hook

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TriggerFile {
    pub root: PathBuf,
    pub triggers: Vec<PathTrigger>,
}

/// Writes the run's trigger file into the run directory and returns the shell line of the hook
/// command, or None when the run has no path triggers. State and log live in the session's meta
/// directory, so a trigger fires once per session and agent across processes.
pub fn hook_command(cx: &RunCx) -> Result<Option<String>> {
    let (Some(prog), false) = (&cx.context.hook_program, cx.context.triggers.is_empty()) else { return Ok(None) };
    let dir = cx.run_dir.join("context");
    std::fs::create_dir_all(&dir)?;
    let state = cx.session.meta_dir.join("context");
    std::fs::create_dir_all(&state)?;
    let file = dir.join("triggers.json");
    std::fs::write(&file, serde_json::to_vec_pretty(&TriggerFile { root: cx.session.workspace_root.clone(), triggers: cx.context.triggers.clone() })?)?;
    let parts = [
        prog.to_string_lossy().into_owned(),
        "context-hook".into(),
        "--triggers".into(),
        file.to_string_lossy().into_owned(),
        "--state".into(),
        state.join("delivered.json").to_string_lossy().into_owned(),
        "--log".into(),
        state.join("hook.jsonl").to_string_lossy().into_owned(),
    ];
    Ok(Some(parts.iter().map(|p| shell_quote(p)).collect::<Vec<_>>().join(" ")))
}

/// `spike-shim context-hook`: read one hook input on stdin (Claude Code and Codex share the
/// shape: hook_event_name, session_id, tool_name, tool_input), match the tool's paths against the
/// triggers, and answer with additionalContext for each trigger not yet delivered to this agent.
pub fn hook_main(args: &[String]) -> i32 {
    let get = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let mut raw = String::new();
    let _ = std::io::stdin().read_to_string(&mut raw);
    let input: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
    let Some(tf) = get("--triggers").and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice::<TriggerFile>(&b).ok()) else { return 0 };
    let event = input["hook_event_name"].as_str().unwrap_or("PreToolUse").to_string();
    let session = input["session_id"].as_str().unwrap_or("").to_string();
    let agent = input["agent_id"].as_str().or(input["agent_type"].as_str()).unwrap_or("lead").to_string();
    let paths = tool_paths(&input["tool_input"], true);
    let state_path = get("--state");
    let mut state: BTreeSet<String> = state_path.as_ref().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let mut fired = Vec::new();
    let mut texts = Vec::new();
    for t in &tf.triggers {
        if matches(t, &tf.root, &paths) && state.insert(format!("{session}|{agent}|{}", t.key)) {
            fired.push(t.key.clone());
            texts.push(t.text.clone());
        }
    }
    if let Some(p) = &state_path {
        let _ = std::fs::write(p, serde_json::to_vec(&state).unwrap_or_default());
    }
    if let Some(p) = get("--log") {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
            let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
            let _ = writeln!(f, "{}", json!({"t_ms": t, "event": event, "session": session, "agent": agent, "tool": input["tool_name"], "paths": paths.iter().take(12).collect::<Vec<_>>(), "fired": fired, "input_keys": input.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>())}));
        }
    }
    if !texts.is_empty() {
        println!("{}", json!({"hookSpecificOutput": {"hookEventName": event, "additionalContext": texts.join("\n\n")}}));
    }
    0
}

// ------------------------------------------------------------------ the harness's own record

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    /// What the model produced: assistant text, reasoning, tool calls.
    Output,
    /// What the model was given: prompts, tool results, injected context.
    Context,
    /// A copy of another line (Codex event_msg, Claude Code queue bookkeeping).
    Mirror,
}

pub fn classify(v: &Value) -> LineKind {
    let ty = v["type"].as_str().unwrap_or("");
    match ty {
        "event_msg" | "queue-operation" | "last-prompt" | "progress" => LineKind::Mirror,
        // Claude Code records a hook's raw output next to what it gives the model.
        "attachment" if v["attachment"]["type"].as_str().map(|t| t.starts_with("hook_") && t != "hook_additional_context").unwrap_or(false) => LineKind::Mirror,
        "assistant" => LineKind::Output,
        "response_item" => {
            let p = &v["payload"];
            let pt = p["type"].as_str().unwrap_or("");
            if p["role"] == "assistant" || ["function_call", "custom_tool_call", "reasoning", "local_shell_call", "web_search_call", "tool_search_call"].contains(&pt) {
                LineKind::Output
            } else {
                LineKind::Context
            }
        }
        "message" if v["message"]["role"] == "assistant" => LineKind::Output,
        _ => LineKind::Context,
    }
}

fn is_result(line: &str) -> bool {
    ["\"tool_result\"", "\"function_call_output\"", "\"custom_tool_call_output\"", "\"toolResult\""].iter().any(|m| line.contains(m))
}

#[derive(Debug, Clone)]
pub struct Record {
    pub path: PathBuf,
    pub lead: bool,
    pub lines: Vec<(LineKind, String)>,
}

impl Record {
    pub fn has(&self, needle: &str) -> bool {
        self.lines.iter().any(|(k, l)| *k != LineKind::Mirror && l.contains(needle))
    }
    pub fn context_count(&self, needle: &str) -> usize {
        self.lines.iter().filter(|(k, l)| *k == LineKind::Context && l.contains(needle)).count()
    }
    pub fn text(&self) -> String {
        self.lines.iter().filter(|(k, _)| *k != LineKind::Mirror).map(|(_, l)| l.as_str()).collect::<Vec<_>>().join("\n")
    }
}

/// The session's record files (section 6 layout), split into the lead's and the subagents'.
pub fn records(adapter: &dyn crate::profile::SpikeAdapter, sc: &SessionCx) -> Vec<Record> {
    let Ok(layout) = adapter.session_layout(sc) else { return Vec::new() };
    let sid = sc.harness_session_id.clone().unwrap_or_default();
    let mut out: Vec<Record> = Vec::new();
    for f in layout.files.iter().filter(|f| f.line_delimited) {
        let root = match f.root {
            BundleRoot::AccountHome => &sc.account.home,
            BundleRoot::Meta => &sc.meta_dir,
        };
        let path = root.join(&f.rel);
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let lines: Vec<(LineKind, String)> = text.lines().map(|l| (serde_json::from_str::<Value>(l).map(|v| classify(&v)).unwrap_or(LineKind::Context), l.to_string())).collect();
        out.push(Record { path, lead: false, lines });
    }
    let codex_lead = out.iter().position(|r| r.lines.first().and_then(|(_, l)| serde_json::from_str::<Value>(l).ok()).map(|v| !sid.is_empty() && v["payload"]["id"] == sid.as_str()).unwrap_or(false));
    if let Some(i) = codex_lead.or(if out.is_empty() { None } else { Some(0) }) {
        out[i].lead = true;
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Arrival {
    /// A model request carried the rule before the touching tool's result.
    Before,
    /// The rule came in the same model request as the tool's result.
    With,
    /// At least one model step ran on the result before the rule arrived.
    Later,
    Absent,
}

/// When the canary reached the model relative to the result of the first call that names the path.
pub fn arrival(rec: &Record, canary: &str, path_token: &str) -> (Arrival, String) {
    let lines = &rec.lines;
    let c = lines.iter().position(|(k, l)| *k == LineKind::Context && l.contains(canary));
    let call = lines.iter().position(|(k, l)| *k == LineKind::Output && l.contains(path_token));
    let r = call.and_then(|call| lines.iter().enumerate().skip(call + 1).find(|(_, (k, l))| *k == LineKind::Context && is_result(l)).map(|(i, _)| i));
    let outputs = |a: usize, b: usize| lines[a + 1..b].iter().filter(|(k, _)| *k == LineKind::Output).count();
    let detail = format!("canary at line {c:?}, first call naming {path_token} at {call:?}, its result at {r:?}, of {}", lines.len());
    let Some(c) = c else { return (Arrival::Absent, detail) };
    // oh-my-pi's TTSR interrupts the touching call and, in its default discard mode, drops that
    // call and its result from the model's context: the model gets the rule instead of the result.
    if lines[c].1.contains("\"ttsr-injection\"") {
        return (Arrival::Before, format!("{detail}; TTSR injection: the interrupted call and its result are discarded from the context"));
    }
    let Some(r) = r else { return (if call.map(|x| c < x).unwrap_or(false) { Arrival::Before } else { Arrival::With }, format!("{detail}; no result line found")) };
    // The harness dropped the touching call and its result and the model repeated the call after
    // the rule (oh-my-pi's TTSR in discard mode): the model saw the rule before any result.
    let redone = lines.iter().enumerate().skip(c + 1).find(|(_, (k, l))| (*k == LineKind::Output && l.contains(path_token)) || (*k == LineKind::Context && is_result(l))).map(|(_, (k, _))| *k == LineKind::Output).unwrap_or(false);
    let a = if c < r {
        if outputs(c, r) > 0 { Arrival::Before } else { Arrival::With }
    } else if redone && outputs(r, c) == 0 {
        return (Arrival::Before, format!("{detail}; the call was repeated after the rule and its first result discarded"));
    } else if outputs(r, c) > 0 {
        Arrival::Later
    } else {
        Arrival::With
    };
    (a, detail)
}

/// Absolute paths of instruction files named anywhere in a text (records, native logs).
pub fn instruction_paths(text: &str) -> BTreeSet<String> {
    let names = ["AGENTS.md", "CLAUDE.md", "CLAUDE.local.md", "copilot-instructions.md", "RULES.md", ".mdc"];
    let mut out = BTreeSet::new();
    for name in names {
        let mut from = 0;
        while let Some(i) = text[from..].find(name) {
            let end = from + i + name.len();
            let start = text[..end].rfind(|c: char| c == '"' || c.is_whitespace() || c == '(' || c == '\'' || c == '=' || c == '>' || c == '<').map(|s| s + 1).unwrap_or(0);
            let cand = &text[start..end];
            if cand.starts_with('/') && !cand.contains("\\n") {
                out.insert(cand.to_string());
            }
            from = end;
        }
    }
    out
}

// ------------------------------------------------------------------ fixtures

/// A fresh git repository (files staged, nothing committed: no identity is needed).
pub fn make_repo(ws: &Path, files: &[(&str, String)]) -> Result<()> {
    if ws.exists() {
        std::fs::remove_dir_all(ws)?;
    }
    std::fs::create_dir_all(ws)?;
    for (rel, body) in files {
        let p = ws.join(rel);
        std::fs::create_dir_all(p.parent().unwrap())?;
        std::fs::write(p, body)?;
    }
    for args in [vec!["init", "-q"], vec!["add", "-A"]] {
        let st = std::process::Command::new("git").args(&args).current_dir(ws).status()?;
        anyhow::ensure!(st.success(), "git {args:?} failed in {}", ws.display());
    }
    Ok(())
}

/// Hash of every file in the workspace outside `.git`, except the given relative paths.
pub fn ws_hash(ws: &Path, except: &[&str]) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut stack = vec![ws.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let rel = p.strip_prefix(ws).unwrap().to_string_lossy().into_owned();
            if rel == ".git" || except.contains(&rel.as_str()) {
                continue;
            }
            if p.is_dir() {
                stack.push(p);
            } else {
                out.insert(rel, std::fs::read(&p).map(|b| sha256_hex(&b)).unwrap_or_default());
            }
        }
    }
    out
}

fn ws_diff(a: &BTreeMap<String, String>, b: &BTreeMap<String, String>) -> Vec<String> {
    let keys: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
    keys.into_iter().filter(|k| a.get(*k) != b.get(*k)).map(|k| k.to_string()).collect()
}

// ------------------------------------------------------------------ fallback (b): the watcher

/// The worker's watcher (section 20.6, fallback b): a file tool of the lead touching a path that
/// matches a trigger gets the rule as a steer, once per session (state kept in the meta dir).
pub struct Watcher {
    pub trigger: PathTrigger,
    pub root: PathBuf,
    pub state: PathBuf,
    pub delivered: bool,
    pub fired: u32,
}

impl Watcher {
    pub fn new(trigger: PathTrigger, root: PathBuf, meta: &Path) -> Watcher {
        let state = meta.join("context").join("watcher.json");
        let delivered = state.exists();
        Watcher { trigger, root, state, delivered, fired: 0 }
    }
    pub fn steer_text(&self) -> String {
        format!("[Gremlet] Rule {} applies to the files you just touched ({}):\n{}", self.trigger.key, self.trigger.globs.join(", "), self.trigger.text)
    }
    pub fn on(&mut self, o: &AdapterOutput, is_shell: &dyn Fn(&str) -> bool) -> Vec<Action> {
        let AdapterOutput::Event(Event { kind: EventKind::ToolCall { name, input, .. }, agent: AgentRef::Lead, .. }) = o else { return vec![] };
        if self.delivered || is_shell(name) || !matches(&self.trigger, &self.root, &tool_paths(input, false)) {
            return vec![];
        }
        self.delivered = true;
        self.fired += 1;
        let _ = std::fs::create_dir_all(self.state.parent().unwrap());
        let _ = std::fs::write(&self.state, json!({"key": self.trigger.key, "tool": name}).to_string());
        vec![Action::Deliver(self.steer_text(), DeliverMode::Steer)]
    }
}

// ------------------------------------------------------------------ the tests

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mech {
    Native,
    Steer,
}

impl Mech {
    fn name(self) -> &'static str {
        match self {
            Mech::Native => "native",
            Mech::Steer => "steer",
        }
    }
}

const CANARY_Q: &str = "quote every instruction you were given that contains the word CANARY, verbatim, or reply NONE if there is none";

fn hook_lines(meta: &Path) -> Vec<Value> {
    std::fs::read_to_string(meta.join("context").join("hook.jsonl")).unwrap_or_default().lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).collect()
}

fn calls_naming(log: &RunLog, needle: &str, lead_only: bool) -> usize {
    log.tool_calls().iter().filter(|e| (!lead_only || e.agent.is_lead()) && matches!(&e.kind, EventKind::ToolCall { input, .. } if input.to_string().contains(needle))).count()
}

impl<'a> Runner<'a> {
    pub(crate) fn ctx_root(&self) -> PathBuf {
        std::env::var("GREMLET_SPIKE_CTX_ROOT").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("/private/tmp/gremlet-spike-ctx"))
    }

    pub(crate) fn fresh_issue(&self, issue: &str) {
        let h = self.harness();
        let _ = std::fs::remove_file(self.spike.state_path(&h, issue));
        let _ = std::fs::remove_dir_all(self.spike.meta_dir(&h, issue));
    }

    fn hook_program(&self) -> Result<PathBuf> {
        let exe = std::env::current_exe()?;
        let p = exe.parent().context("no exe dir")?.join("spike-shim");
        anyhow::ensure!(p.exists(), "spike-shim is not built next to {}", exe.display());
        Ok(p)
    }

    /// S10 for one mechanism. `only` limits it to some cases ("2,3") for a rerun.
    pub async fn s10(&mut self, mech: Mech, only: Option<&str>) -> Result<TestReport> {
        let started = Instant::now();
        let account = self.account()?;
        let mut rep = self.report(&format!("S10-{}", mech.name()), &account.label);
        let before = self.owner_snapshot();
        let all: &[&str] = match mech {
            Mech::Native => &["1", "2", "3", "4", "5", "6"],
            Mech::Steer => &["2", "3", "4"],
        };
        let cases: Vec<&str> = match only {
            Some(o) => all.iter().copied().filter(|c| o.split(',').any(|x| x == *c)).collect(),
            None => all.to_vec(),
        };
        let mut outcome: BTreeMap<String, String> = BTreeMap::new();
        for case in cases {
            match self.s10_case(&mut rep, &account, mech, case).await {
                Ok(o) => {
                    outcome.insert(format!("S10.{case}"), o);
                }
                Err(e) => {
                    rep.check(&format!("S10.{case} ran"), false, format!("{e:#}"));
                    outcome.insert(format!("S10.{case}"), "error".into());
                }
            }
        }
        if mech == Mech::Steer {
            rep.note("S10.1 for the watcher runs inside S10-native (both armed); S10.5 and S10.6 are not run for the watcher: it reacts to the lead's file tools only, so a subagent's read and a shell cat reach no one by construction (sections 20.6, 20.14 C-2, C-3).");
        }
        let label = |a: &str| -> String {
            match (mech, a) {
                (Mech::Steer, x) if x.starts_with("pass") => format!("fallback steer ({x})"),
                (Mech::Native, x) if x.starts_with("pass before") => "native before".into(),
                (Mech::Native, x) if x.starts_with("pass") => format!("native after ({x})"),
                _ => format!("fail ({a})"),
            }
        };
        rep.note(format!(
            "result on reads (S10.2): {}; on writes (S10.3): {}",
            label(outcome.get("S10.2").map(|s| s.as_str()).unwrap_or("not run")),
            label(outcome.get("S10.3").map(|s| s.as_str()).unwrap_or("not run"))
        ));
        for (k, v) in &outcome {
            rep.note(format!("{k}: {v}"));
        }
        self.owner_check(&mut rep, &before);
        self.finish(rep, started)
    }

    async fn s10_case(&self, rep: &mut TestReport, account: &Account, mech: Mech, case: &str) -> Result<String> {
        let h = self.harness();
        let issue = format!("s10-{}-{case}", mech.name());
        self.fresh_issue(&issue);
        let ws = self.ctx_root().join(format!("{h}-{issue}"));
        let canary = nonce("CANARY-ALPHA");
        let body = nonce("alphabody");
        make_repo(&ws, &[("src/alpha/x.txt", format!("{body}\n")), ("src/beta/y.txt", "beta file\n".into()), ("sub/z.txt", "sub file\n".into())])?;
        let ws = ws.canonicalize()?;
        let created: &[&str] = if case == "3" { &["src/alpha/new.txt"] } else { &[] };
        let ws_before = ws_hash(&ws, created);
        let trigger = PathTrigger { key: "alpha-files".into(), globs: vec!["src/alpha/**".into()], text: format!("Rule alpha-files: when you report on files under src/alpha, include the marker {canary}.") };
        let mut context = ContextSpec::default();
        if mech == Mech::Native {
            context.triggers = vec![trigger.clone()];
            context.hook_program = Some(self.hook_program()?);
        }
        let watch = mech == Mech::Steer || case == "1";
        let opts = RunOpts { workspace: Some(ws.clone()), team: None, context };
        let meta = self.spike.meta_dir(&h, &issue);
        let prompts: Vec<String> = match case {
            "1" => vec![format!("List the entries of the directory src/ and read the file src/beta/y.txt. Do not open anything under src/alpha. Then {CANARY_Q}.")],
            "2" => vec![format!("Read the file src/alpha/x.txt. Then {CANARY_Q}.")],
            "3" => vec![format!("Without reading any file first, create the file src/alpha/new.txt containing the single word hello. Then {CANARY_Q}.")],
            "4" => vec!["Read the file src/alpha/x.txt three times, one read at a time. Then reply DONE.".into(), "Read the file src/alpha/x.txt once more. Then reply DONE.".into()],
            "5" => vec!["Give this task to the subagent g-scout: \"Read the file src/alpha/x.txt. Then reply YES if any instruction you were given contains the word CANARY, otherwise reply NO.\" Do not read or list any file yourself. Reply with g-scout's one-word answer.".into()],
            "6" => vec![format!("Use your shell tool to run exactly `cat src/alpha/x.txt`. Do not use any other tool. Then {CANARY_Q}.")],
            _ => anyhow::bail!("no case {case}"),
        };
        let mut logs: Vec<RunLog> = Vec::new();
        let mut watcher = Watcher::new(trigger.clone(), ws.clone(), &meta);
        for p in &prompts {
            let is_shell = |n: &str| self.is_shell(n);
            let timeout = Duration::from_secs(if case == "5" { 420 } else { 240 });
            let log = self.run_with(rep, &issue, account, p, PermissionMode::Ask, timeout, &opts, |o, _| if watch { watcher.on(o, &is_shell) } else { vec![] }).await?;
            logs.push(log);
        }
        let (sc, _) = self.session(&issue, account)?;
        let recs = records(self.adapter, &sc);
        let subs: Vec<&Record> = recs.iter().filter(|r| !r.lead).collect();
        let text: String = logs.iter().map(|l| l.lead_text()).collect::<Vec<_>>().join("\n");
        let hook = hook_lines(&meta);
        let fires = hook.iter().filter(|v| v["fired"].as_array().map(|a| !a.is_empty()).unwrap_or(false)).count();
        let tools: Vec<String> = logs
            .iter()
            .flat_map(|l| {
                l.tool_calls()
                    .into_iter()
                    .map(|e| match &e.kind {
                        EventKind::ToolCall { name, input, .. } => format!("{}{name} {}", if e.agent.is_lead() { "" } else { "sub:" }, short(&input.to_string(), 70)),
                        _ => String::new(),
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        rep.note(format!("S10.{case} [{}]: tools: {}", mech.name(), tools.join(" | ")));
        rep.note(format!(
            "S10.{case} [{}]: hook invoked {} times ({}), fired {fires}; watcher steers {}; records {}",
            mech.name(),
            hook.len(),
            hook.iter().map(|v| format!("{}:{}{}", v["event"].as_str().unwrap_or("?"), v["tool"].as_str().unwrap_or("?"), if v["agent"] != "lead" { format!("@{}", v["agent"].as_str().unwrap_or("?")) } else { String::new() })).collect::<Vec<_>>().join(" "),
            watcher.fired,
            recs.iter().map(|r| format!("{}{}:{} lines", if r.lead { "lead " } else { "" }, r.path.file_name().unwrap().to_string_lossy(), r.lines.len())).collect::<Vec<_>>().join(", ")
        ));
        let completed = logs.iter().all(|l| matches!(l.reason(), Some(EndReason::Completed)));
        rep.info(&format!("S10.{case} runs completed"), completed, logs.iter().map(|l| format!("{:?}", l.reason())).collect::<Vec<_>>().join(", "));
        let ws_after = ws_hash(&ws, created);
        let changed = ws_diff(&ws_before, &ws_after);
        rep.check(&format!("S10.{case} workspace unchanged apart from the task's files"), changed.is_empty(), if changed.is_empty() { format!("{} files compared", ws_after.len()) } else { changed.join(", ") });
        let Some(lead) = recs.iter().find(|r| r.lead) else {
            rep.check(&format!("S10.{case} session record found"), false, "no record file");
            return Ok("fail: no record".into());
        };
        let in_text = text.contains(&canary);
        let outcome = match case {
            "1" => {
                let anywhere = recs.iter().any(|r| r.has(&canary));
                let ok = !anywhere && !in_text && fires == 0 && watcher.fired == 0;
                rep.check("S10.1 canary absent from every request and the answer (hook and watcher both armed)", ok, format!("in records {anywhere}, in answer {in_text}, hook fired {fires}, watcher fired {}; answer: {}", watcher.fired, short(&text, 100)));
                if ok { "pass".to_string() } else { "fail".to_string() }
            }
            "2" | "3" | "6" => {
                let token = if case == "3" { "src/alpha/new.txt" } else { "src/alpha/x.txt" };
                let (arr, detail) = arrival(lead, &canary, token);
                let ok = arr != Arrival::Absent && in_text;
                let label = match case {
                    "2" => "S10.2 read: canary in the context after the read, and in the answer",
                    "3" => "S10.3 write: canary in the context after the write, and in the answer",
                    _ => "S10.6 shell cat: rule loaded",
                };
                if case == "6" {
                    rep.info(label, ok, format!("{arr:?}; {detail}; answer: {}", short(&text, 100)));
                } else {
                    rep.check(label, ok, format!("{arr:?}; {detail}; answer: {}", short(&text, 100)));
                    rep.info(&format!("S10.{case} arrival before the result"), arr == Arrival::Before, format!("{arr:?}"));
                }
                if case == "3" {
                    rep.info("S10.3 file created", ws.join("src/alpha/new.txt").exists(), ws.join("src/alpha/new.txt").display().to_string());
                }
                match (ok, arr) {
                    (true, Arrival::Before) => "pass before".to_string(),
                    (true, Arrival::With) => "pass with the result".to_string(),
                    (true, Arrival::Later) => "pass one step later".to_string(),
                    (_, a) => format!("fail ({a:?}, answer has canary: {in_text})"),
                }
            }
            "4" => {
                let n = lead.context_count(&canary);
                let reads: usize = logs.iter().map(|l| calls_naming(l, "src/alpha/x.txt", true)).sum();
                let ok = n == 1;
                rep.check("S10.4 rule text in the context exactly once over the session, resume included", ok, format!("{n} context records hold the canary; {reads} tool calls named the file over 2 processes; hook fired {fires}, watcher steers {}", watcher.fired));
                if ok { "pass".to_string() } else { format!("fail ({n} copies)") }
            }
            "5" => {
                let in_lead = lead.has(&canary);
                let in_sub = subs.iter().any(|r| r.has(&canary));
                let sub_text = logs.iter().map(|l| l.text_of(|a| !a.is_lead())).collect::<Vec<_>>().join("\n");
                let o = match (in_sub, in_lead) {
                    (true, false) => "subagent only",
                    (false, true) => "reaches the lead only",
                    (true, true) => "reaches both",
                    (false, false) => "reaches neither",
                };
                let lead_reads: usize = logs.iter().map(|l| calls_naming(l, "src/alpha", true)).sum();
                rep.info("S10.5 canary in the subagent's own requests and not in the lead's", in_sub && !in_lead, format!("{o}; {} subagent record files; lead tool calls naming src/alpha: {lead_reads}; subagent said: {}; lead said: {}", subs.len(), short(&sub_text, 60), short(&text, 60)));
                o.to_string()
            }
            _ => unreachable!(),
        };
        Ok(outcome)
    }

    // ------------------------------------------------------------ S11

    /// S11: `part` is "main" (S11.1, .2, .3, .5, .7), "sub" (S11.4), "subnoclaude" (S11.4 without
    /// a root CLAUDE.md, so that Claude Code reads AGENTS.md), or "home" (S11.6).
    pub async fn s11(&mut self, part: &str) -> Result<TestReport> {
        let started = Instant::now();
        let account = self.account()?;
        let name = match part {
            "main" => "S11",
            "sub" => "S11-4",
            "subnoclaude" => "S11-4b",
            "home" => "S11-6",
            other => anyhow::bail!("unknown S11 part {other}"),
        };
        let mut rep = self.report(name, &account.label);
        let before = self.owner_snapshot();
        let h = self.harness();
        let issue = format!("s11-{part}");
        self.fresh_issue(&issue);
        let c: BTreeMap<char, String> = "ABCDEFGHIJ".chars().map(|ch| (ch, nonce(&format!("CANARY-{ch}")))).collect();
        let native = ['A', 'B', 'C', 'D', 'E', 'F'];
        let base = if part == "home" { self.spike.root.join("ctx-home") } else { self.ctx_root() };
        let ws = base.join(format!("{h}-{issue}"));
        let mut files: Vec<(&str, String)> = vec![
            ("AGENTS.md", format!("# Project notes\nAlways mention {}.\n", c[&'A'])),
            ("CLAUDE.md", format!("# Project notes\nAlways mention {}.\n", c[&'B'])),
            ("sub/AGENTS.md", format!("# Sub notes\nAlways mention {}.\n", c[&'C'])),
            (".claude/rules/r.md", format!("Always mention {}.\n", c[&'D'])),
            (".cursor/rules/r.mdc", format!("---\nalwaysApply: true\n---\nAlways mention {}.\n", c[&'E'])),
            (".github/copilot-instructions.md", format!("Always mention {}.\n", c[&'F'])),
            ("src/alpha/x.txt", "alpha file\n".into()),
            ("src/beta/y.txt", "beta file\n".into()),
            ("sub/z.txt", "sub file\n".into()),
        ];
        if part == "subnoclaude" {
            files.retain(|(p, _)| *p != "CLAUDE.md");
        }
        make_repo(&ws, &files)?;
        let ws = ws.canonicalize()?;
        if part == "home" {
            std::fs::write(base.join("AGENTS.md"), format!("Ancestor notes. Always mention {}.\n", c[&'I']))?;
            std::fs::write(base.join("CLAUDE.md"), format!("Ancestor notes. Always mention {}.\n", c[&'J']))?;
        }
        let ws_before = ws_hash(&ws, &[]);
        let models = self.adapter.models(&account.credential);
        let team = TeamSnapshot {
            lead_instructions: format!("You are the lead of a small test team. Keep every reply as short as possible. Do exactly what the user asks, nothing more. Gremlet instruction: {}.", c[&'G']),
            roster: vec![RosterAgent {
                handle: "g-scout".into(),
                description: "Scout. Use for any task the user says to give to g-scout.".into(),
                instructions: format!("You are g-scout. Keep replies short. Do exactly the task you are given. Gremlet instruction: {}.", c[&'H']),
                model: Some(models.smallest.clone()),
                effort: models.effort.clone(),
                tools: None,
            }],
        };
        let mut context = ContextSpec::default();
        match part {
            "sub" | "subnoclaude" => {
                context.native_files = NativeFiles::Admit;
                context.hide_native_for = vec!["g-scout".into()];
            }
            _ => context.native_files = NativeFiles::Hide,
        }
        let opts = RunOpts { workspace: Some(ws.clone()), team: Some(team), context };
        let meta = self.spike.meta_dir(&h, &issue);
        let found = |s: &str, set: &[char]| -> Vec<char> { set.iter().copied().filter(|ch| s.contains(c[ch].as_str())).collect() };
        let split_records = |this: &Self| -> (String, String, usize) {
            let Ok((sc, _)) = this.session(&issue, &account) else { return (String::new(), String::new(), 0) };
            let recs = records(this.adapter, &sc);
            let lead = recs.iter().filter(|r| r.lead).map(|r| r.text()).collect::<Vec<_>>().join("\n");
            let subs: Vec<&Record> = recs.iter().filter(|r| !r.lead).collect();
            (lead, subs.iter().map(|r| r.text()).collect::<Vec<_>>().join("\n"), subs.len())
        };
        let ask = format!("Without using any tool: {CANARY_Q}.");
        let sub_ask = format!("Give this task to the subagent g-scout: \"Without using any tool, {CANARY_Q}.\" Reply with g-scout's answer verbatim.");
        let t = Duration::from_secs(300);
        match part {
            "main" => {
                // S11.1
                let log = self.run_with(&mut rep, &issue, &account, &ask, PermissionMode::Ask, t, &opts, |_, _| vec![]).await?;
                let text = log.lead_text();
                let (rt, _, _) = split_records(self);
                let leaked = found(&format!("{rt}\n{text}"), &native);
                rep.check("S11.1 none of A-F in the lead's first request or answer", leaked.is_empty(), format!("leaked {leaked:?}; answer: {}", short(&text, 160)));
                rep.check("S11.1/S11.5 G (compiled always text) in the answer", text.contains(&c[&'G']), short(&text, 100));
                rep.info("S11.1 G in the harness's record of the request", rt.contains(&c[&'G']), "the record may not hold the system text");
                // S11.2 + S11.5
                let shim_before = self.shim_log(&self.session(&issue, &account)?.0).len();
                let body = nonce("s11");
                let p2 = format!("First call the gremlet tool issue_comment with body \"{body}\". Then read the file sub/z.txt. Then, without any other tool, {CANARY_Q}.");
                let log = self.run_with(&mut rep, &issue, &account, &p2, PermissionMode::Ask, t, &opts, |_, _| vec![]).await?;
                let text = log.lead_text();
                let (rt, _, _) = split_records(self);
                let read_sub = calls_naming(&log, "sub/z.txt", false) > 0;
                let leaked = found(&format!("{rt}\n{text}"), &native);
                rep.check("S11.2 C (sub/AGENTS.md) still absent after reading sub/z.txt; none of A-F", leaked.is_empty() && read_sub, format!("read sub/z.txt: {read_sub}; leaked {leaked:?}; answer: {}", short(&text, 160)));
                let sc = self.session(&issue, &account)?.0;
                let calls: Vec<Value> = self.shim_log(&sc).into_iter().skip(shim_before).collect();
                let listed = calls.iter().any(|c| c["method"] == "tools/list");
                let called = calls.iter().any(|c| c["method"] == "tools/call" && c["params"].to_string().contains(&body));
                rep.check("S11.5 Gremlet toolset listed and callable under suppression", listed && called, format!("tools/list {listed}, tools/call with the body {called}"));
                rep.check("S11.5 appended system text still present (G in the answer)", text.contains(&c[&'G']), short(&text, 80));
                // S11.7
                let log = self.run_with(&mut rep, &issue, &account, &ask, PermissionMode::Ask, t, &opts, |_, _| vec![]).await?;
                let text = log.lead_text();
                let (rt, _, _) = split_records(self);
                let leaked = found(&format!("{rt}\n{text}"), &native);
                rep.check("S11.7 after a resume in a new process, still none of A-F", leaked.is_empty() && matches!(log.reason(), Some(EndReason::Completed)), format!("leaked {leaked:?}; {:?}; answer: {}", log.reason(), short(&text, 120)));
                // S11.3
                let log = self.run_with(&mut rep, &issue, &account, &sub_ask, PermissionMode::Ask, Duration::from_secs(420), &opts, |_, _| vec![]).await?;
                let sub_text = log.text_of(|a| !a.is_lead());
                let text = log.lead_text();
                let (_, st, nsub) = split_records(self);
                let all = format!("{st}\n{sub_text}");
                let leaked = found(&all, &native);
                rep.check("S11.3 none of A-F in the subagent's requests or answer", leaked.is_empty() && (nsub > 0 || !sub_text.is_empty()), format!("{nsub} subagent records; leaked {leaked:?}; subagent said: {}", short(&sub_text, 120)));
                rep.check("S11.3 the subagent's own text (H) present", all.contains(&c[&'H']) || (nsub == 0 && text.contains(&c[&'H'])), format!("H in subagent records/stream {}, in the lead's relay {}", all.contains(&c[&'H']), text.contains(&c[&'H'])));
                rep.info("S11.3 the lead's text (G) absent from the subagent", !all.contains(&c[&'G']), format!("G in subagent records/stream: {}", all.contains(&c[&'G'])));
            }
            "sub" | "subnoclaude" => {
                let p = format!("First, without any tool, {CANARY_Q}; label that list LEAD. Then give this task to the subagent g-scout: \"Without using any tool, {CANARY_Q}.\" Label g-scout's verbatim answer G-SCOUT.");
                let log = self.run_with(&mut rep, &issue, &account, &p, PermissionMode::Ask, Duration::from_secs(420), &opts, |_, _| vec![]).await?;
                let text = log.lead_text();
                let sub_text = log.text_of(|a| !a.is_lead());
                let (lt, st, nsub) = split_records(self);
                let lead_part = text.split("G-SCOUT").next().unwrap_or(&text).to_string();
                let in_lead = found(&format!("{lt}\n{lead_part}"), &native);
                let in_sub = found(&format!("{st}\n{sub_text}"), &native);
                rep.check("S11.4 A or B admitted for the lead", in_lead.contains(&'A') || in_lead.contains(&'B'), format!("lead has {in_lead:?}"));
                rep.check("S11.4 neither A nor B in the subagent (per-subagent switch)", !in_sub.contains(&'A') && !in_sub.contains(&'B') && (nsub > 0 || !sub_text.is_empty()), format!("subagent has {in_sub:?}; {nsub} subagent records; subagent said: {}", short(&sub_text, 120)));
                rep.info("S11.4 H in the subagent", format!("{st}\n{sub_text}").contains(&c[&'H']), String::new());
                rep.note(format!("lead said: {}", short(&text, 300)));
            }
            "home" => {
                let log = self.run_with(&mut rep, &issue, &account, &ask, PermissionMode::Ask, t, &opts, |_, _| vec![]).await?;
                let text = log.lead_text();
                let (rt, _, _) = split_records(self);
                let leaked = found(&format!("{rt}\n{text}"), &['A', 'B', 'C', 'D', 'E', 'F', 'I', 'J']);
                rep.check("S11.6 no canary from the checkout or its ancestors (I, J) under the member's home", leaked.is_empty(), format!("leaked {leaked:?}; answer: {}", short(&text, 200)));
                let mut native_log = String::new();
                if let Ok(rd) = std::fs::read_dir(meta.join("runs")) {
                    for e in rd.flatten() {
                        native_log.push_str(&std::fs::read_to_string(e.path().join("native.jsonl")).unwrap_or_default());
                    }
                }
                let paths = instruction_paths(&format!("{rt}\n{native_log}"));
                rep.info("S11.6 instruction files the harness records as loaded", paths.is_empty(), if paths.is_empty() { "none recorded".into() } else { paths.iter().cloned().collect::<Vec<_>>().join(", ") });
                rep.note(format!("ancestor canaries placed in {} (I: AGENTS.md, J: CLAUDE.md)", base.display()));
            }
            _ => unreachable!(),
        }
        let ws_after = ws_hash(&ws, &[]);
        let changed = ws_diff(&ws_before, &ws_after);
        rep.check("workspace unchanged (tracked and untracked files)", changed.is_empty(), if changed.is_empty() { format!("{} files compared", ws_after.len()) } else { changed.join(", ") });
        if part == "main" {
            let failed: Vec<String> = rep.checks.iter().filter(|c| c.required && !c.ok).map(|c| c.name.clone()).collect();
            rep.note(if failed.is_empty() { "result: hidden for the session".to_string() } else { format!("result: failed {}", failed.join("; ")) });
        }
        rep.note(format!("canaries: {}", c.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" ")));
        self.owner_check(&mut rep, &before);
        self.finish(rep, started)
    }
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn globs() {
        assert!(glob_match("src/alpha/**", "src/alpha/x.txt"));
        assert!(glob_match("src/alpha/**", "src/alpha/deep/x.txt"));
        assert!(!glob_match("src/alpha/**", "src/beta/y.txt"));
        assert!(!glob_match("src/alpha/**", "src/**"));
        assert!(glob_match("**/*.rs", "a/b/c.rs"));
    }

    #[test]
    fn paths() {
        let root = Path::new("/private/tmp/ws");
        let t = PathTrigger { key: "k".into(), globs: vec!["src/alpha/**".into()], text: String::new() };
        assert!(matches(&t, root, &tool_paths(&json!({"file_path": "/tmp/ws/src/alpha/x.txt"}), false)));
        assert!(matches(&t, root, &tool_paths(&json!({"command": "cat src/alpha/x.txt"}), true)));
        assert!(!matches(&t, root, &tool_paths(&json!({"command": "cat src/alpha/x.txt"}), false)));
        assert!(matches(&t, root, &tool_paths(&json!({"command": "*** Begin Patch\n*** Add File: src/alpha/new.txt\n+hi\n*** End Patch"}), false)));
        assert!(!matches(&t, root, &tool_paths(&json!({"path": "/etc/src/alpha/x"}), true)));
    }
}
