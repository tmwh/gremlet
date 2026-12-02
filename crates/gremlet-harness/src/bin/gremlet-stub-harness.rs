//! The stub harness. See the `gremlet_harness::stub` module for what it is for.
//!
//! `gremlet-stub-harness run --script <file> [options]` speaks the protocol of
//! `gremlet_harness::stub::protocol` on standard input and output; `status` and `login` act on
//! the config root; `mcp-shim --log <file>` is a stdio MCP server with three tools that logs every
//! call, standing in for the Gremlet toolset.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command as Process, ExitCode, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use gremlet_harness::stub::protocol::{
    API_KEY_ENV, CONFIG_DIR_ENV, Command, Entry, Frame, Login, RULE_CANARY, Script, Step,
    StubAgent, VERSION,
};
use gremlet_harness::{AccountStatus, FileChange, LimitWindow, McpServer, PathTrigger};
use serde_json::{Value, json};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest = args.get(1..).unwrap_or_default();
    let outcome = match args.first().map(String::as_str) {
        Some("--version") => {
            println!("gremlet-stub-harness {VERSION}");
            Ok(())
        }
        Some("run") => run(rest),
        Some("status") => status(),
        Some("login") => login(rest),
        Some("mcp-shim") => mcp_shim(rest),
        _ => Err(anyhow!(
            "usage: gremlet-stub-harness --version | run | status | login | mcp-shim"
        )),
    };
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("gremlet-stub-harness: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn config_root() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os(CONFIG_DIR_ENV) {
        return Ok(PathBuf::from(dir));
    }
    let home = std::env::var_os("HOME")
        .ok_or_else(|| anyhow!("neither {CONFIG_DIR_ENV} nor HOME is set"))?;
    Ok(PathBuf::from(home).join(".stub"))
}

/// The logins in the config root, one per provider. A file that holds a single login still reads.
fn read_logins(root: &Path) -> BTreeMap<String, Login> {
    let Ok(text) = fs::read_to_string(root.join("login.json")) else {
        return BTreeMap::new();
    };
    serde_json::from_str::<Login>(&text)
        .map(|login| BTreeMap::from([(login.provider.clone(), login)]))
        .or_else(|_| serde_json::from_str(&text))
        .unwrap_or_default()
}

fn status() -> Result<()> {
    let root = config_root()?;
    let logins = read_logins(&root);
    let status = match logins.values().next() {
        Some(login) => AccountStatus {
            signed_in: true,
            identity_hint: Some(login.identity.clone()),
            plan: Some(login.plan.clone()),
            limits: vec![LimitWindow {
                name: "five_hour".into(),
                used_fraction: Some(0.25),
                resets_at: Some("2026-12-01T00:00:00Z".into()),
                status: Some("allowed".into()),
            }],
            providers: logins.keys().cloned().collect(),
            ..Default::default()
        },
        None => AccountStatus::default(),
    };
    println!("{}", serde_json::to_string(&status)?);
    Ok(())
}

fn login(args: &[String]) -> Result<()> {
    let provider = flag(args, "--provider").unwrap_or_else(|| "stub".into());
    let root = config_root()?;
    println!("Open https://login.invalid/stub and paste the code here:");
    let mut code = String::new();
    std::io::stdin().read_line(&mut code)?;
    let code = code.trim();
    if code.is_empty() {
        bail!("no code entered");
    }
    fs::create_dir_all(&root)?;
    let mut logins = read_logins(&root);
    let login = Login {
        provider: provider.clone(),
        identity: "member@example.test".into(),
        plan: "stub-pro".into(),
        token: format!("token-{code}"),
    };
    logins.insert(provider.clone(), login);
    fs::write(root.join("login.json"), serde_json::to_string(&logins)?)?;
    println!("Signed in as {}", logins[&provider].identity);
    Ok(())
}

fn mcp_shim(args: &[String]) -> Result<()> {
    let log = flag(args, "--log").ok_or_else(|| anyhow!("mcp-shim needs --log <file>"))?;
    let mut out = std::io::stdout();
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        let Ok(request) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(id) = request.get("id").cloned() else {
            continue;
        };
        let params = request.get("params").cloned().unwrap_or(Value::Null);
        let reply = match request
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default()
        {
            "initialize" => json!({"jsonrpc": "2.0", "id": id, "result": {
                "protocolVersion": params.get("protocolVersion").cloned().unwrap_or(json!("2025-06-18")),
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "gremlet", "version": VERSION},
            }}),
            "tools/list" => json!({"jsonrpc": "2.0", "id": id, "result": {"tools": [
                {"name": "issue_comment", "description": "Post a comment on the issue.",
                 "inputSchema": {"type": "object", "properties": {"body": {"type": "string"}}, "required": ["body"]}},
                {"name": "wait_timer", "description": "Wait for a number of seconds.",
                 "inputSchema": {"type": "object", "properties": {"seconds": {"type": "number"}}, "required": ["seconds"]}},
                {"name": "rule_read", "description": "Read the full text of a rule from the list of rules to load when relevant, by its key.",
                 "inputSchema": {"type": "object", "properties": {"key": {"type": "string"}}, "required": ["key"]}},
            ]}}),
            "tools/call" => {
                let mut file = OpenOptions::new().create(true).append(true).open(&log)?;
                writeln!(file, "{}", serde_json::to_string(&params)?)?;
                let text = match params.get("name").and_then(Value::as_str) {
                    Some("rule_read") => format!(
                        "{RULE_CANARY}: the full text of the rule {}.",
                        params
                            .pointer("/arguments/key")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                    ),
                    _ => "ok".to_owned(),
                };
                json!({"jsonrpc": "2.0", "id": id, "result": {"content": [{"type": "text", "text": text}]}})
            }
            "ping" => json!({"jsonrpc": "2.0", "id": id, "result": {}}),
            other => {
                json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": format!("unknown method {other}")}})
            }
        };
        writeln!(out, "{reply}")?;
        out.flush()?;
    }
    Ok(())
}

/// How a step ended. An interrupt may carry the text to read next.
enum Flow {
    Continue,
    Interrupted(Option<String>),
    /// The account reached its limit; when it resets, if known.
    Limited(Option<String>),
}

/// What arrived on standard input while a step ran.
enum Seen {
    Nothing,
    Interrupt(Option<String>),
    Permission {
        id: String,
        allow: bool,
        message: Option<String>,
    },
}

struct Agent {
    sub: Option<String>,
    key: String,
    model: String,
    instructions: String,
    context: Vec<String>,
    stream: bool,
    file: PathBuf,
    results: Vec<String>,
    last_id: String,
    last_message: String,
    loaded: BTreeSet<PathBuf>,
}

struct Stub {
    cwd: PathBuf,
    sessions: PathBuf,
    id: String,
    script: Script,
    agents: Vec<StubAgent>,
    mcp: Vec<McpServer>,
    rules: Vec<PathTrigger>,
    model: String,
    system: String,
    hide_native: bool,
    commands: Receiver<Command>,
    first_prompt: Option<String>,
    delivered: BTreeSet<(String, String)>,
    subagent_count: usize,
    pending: Vec<String>,
    accepted: Vec<String>,
    /// What the lead was told since the last compaction: prompts and steers.
    conversation: Vec<String>,
    compact_requested: bool,
    /// Compact when the lead's context reaches this many tokens, like a harness's threshold.
    compact_at: Option<u64>,
}

fn read_json<T: serde::de::DeserializeOwned + Default>(path: Option<String>) -> Result<T> {
    match path {
        Some(p) => Ok(serde_json::from_str(
            &fs::read_to_string(&p).with_context(|| format!("read {p}"))?,
        )?),
        None => Ok(T::default()),
    }
}

fn run(args: &[String]) -> Result<()> {
    let root = config_root()?;
    let cwd = std::env::current_dir()?;
    if read_logins(&root).is_empty() && std::env::var(API_KEY_ENV).map_or(true, |k| k.is_empty()) {
        print_frame(&Frame::Error {
            code: "auth_required".into(),
            message: "not signed in".into(),
        })?;
        bail!("not signed in");
    }
    fs::create_dir_all(&root)?;
    fs::write(
        root.join("state.json"),
        json!({"last_start_pid": std::process::id()}).to_string(),
    )?;
    let sessions = root.join("sessions");
    fs::create_dir_all(&sessions)?;

    let (tx, commands) = mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if let Ok(command) = serde_json::from_str::<Command>(&line)
                && tx.send(command).is_err()
            {
                break;
            }
        }
    });

    let mut stub = Stub {
        cwd: cwd.clone(),
        sessions,
        id: String::new(),
        script: read_json(flag(args, "--script"))?,
        agents: read_json(flag(args, "--agents"))?,
        mcp: read_json(flag(args, "--mcp-config"))?,
        rules: read_json(flag(args, "--rules"))?,
        model: flag(args, "--model").unwrap_or_else(|| "stub-model".into()),
        system: match flag(args, "--append-system-prompt-file") {
            Some(p) => fs::read_to_string(p)?,
            None => String::new(),
        },
        hide_native: args.iter().any(|a| a == "--no-context-files"),
        commands,
        first_prompt: None,
        delivered: BTreeSet::new(),
        subagent_count: 0,
        pending: Vec::new(),
        accepted: Vec::new(),
        conversation: Vec::new(),
        compact_requested: false,
        compact_at: flag(args, "--compact-at").and_then(|n| n.parse().ok()),
    };
    match flag(args, "--resume") {
        Some(id) => stub.resume(id)?,
        None => {
            stub.id = uuid::Uuid::now_v7().to_string();
            let header = Frame::Session {
                id: stub.id.clone(),
                cwd: cwd.display().to_string(),
            };
            append(&stub.main_file(), &header)?;
            print_frame(&header)?;
        }
    }

    loop {
        match stub.commands.recv() {
            Ok(Command::Prompt { text }) => stub.turn(text, "prompt")?,
            Ok(Command::Steer { text }) => stub.turn(text, "steer")?,
            Ok(Command::Interrupt { .. } | Command::Permission { .. }) => {}
            Ok(Command::Compact) => stub.compact_requested = true,
            Ok(Command::Shutdown) | Err(_) => return Ok(()),
        }
    }
}

fn print_frame(frame: &Frame) -> Result<()> {
    let mut out = std::io::stdout().lock();
    writeln!(out, "{}", serde_json::to_string(frame)?)?;
    out.flush()?;
    Ok(())
}

fn append(path: &Path, frame: &Frame) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{}", serde_json::to_string(frame)?)?;
    Ok(())
}

fn read_frames(path: &Path) -> Result<Vec<Frame>> {
    let text = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    Ok(text
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect())
}

/// The change a write makes: the whole text of a new file, or one hunk that replaces every line.
fn written(path: &str, before: Option<&str>, after: &str) -> FileChange {
    let Some(before) = before else {
        return FileChange {
            path: path.to_owned(),
            kind: "add".into(),
            move_path: None,
            diff: after.to_owned(),
        };
    };
    let lines = before
        .lines()
        .map(|line| format!("-{line}"))
        .chain(after.lines().map(|line| format!("+{line}")))
        .collect();
    FileChange {
        path: path.to_owned(),
        kind: "update".into(),
        move_path: None,
        diff: FileChange::unified(&[(1, 1, lines)]),
    }
}

fn new_item() -> String {
    uuid::Uuid::now_v7().simple().to_string()
}

/// A limit step: once per account home, and never on an API key.
fn limit(resets_at: Option<String>) -> Result<Flow> {
    if std::env::var(API_KEY_ENV).is_ok_and(|key| !key.is_empty()) {
        return Ok(Flow::Continue);
    }
    let marker = config_root()?.join("limit-reached");
    if marker.exists() {
        return Ok(Flow::Continue);
    }
    fs::create_dir_all(config_root()?)?;
    fs::write(&marker, resets_at.as_deref().unwrap_or_default())?;
    Ok(Flow::Limited(resets_at))
}

fn find(entries: &[Entry], text: &str) -> Vec<Step> {
    entries
        .iter()
        .find(|e| text.contains(&e.when))
        .map(|e| e.steps.clone())
        .unwrap_or_else(|| {
            vec![Step::Say {
                text: "I have no script for that.".into(),
            }]
        })
}

/// Matches a path relative to the workspace root against a glob: `**` is any number of
/// segments, `*` and `?` match within one segment.
fn glob_match(glob: &str, path: &str) -> bool {
    fn segments(globs: &[&str], parts: &[&str]) -> bool {
        match globs.split_first() {
            None => parts.is_empty(),
            Some((&"**", rest)) => (0..=parts.len()).any(|i| segments(rest, &parts[i..])),
            Some((g, rest)) => match parts.split_first() {
                Some((p, more)) => segment(g.as_bytes(), p.as_bytes()) && segments(rest, more),
                None => false,
            },
        }
    }
    fn segment(g: &[u8], p: &[u8]) -> bool {
        match (g.split_first(), p.split_first()) {
            (None, None) => true,
            (Some((b'*', rest)), _) => (0..=p.len()).any(|i| segment(rest, &p[i..])),
            (Some((b'?', rest)), Some((_, more))) => segment(rest, more),
            (Some((a, rest)), Some((b, more))) => a == b && segment(rest, more),
            _ => false,
        }
    }
    let globs: Vec<&str> = glob.split('/').filter(|s| !s.is_empty()).collect();
    let parts: Vec<&str> = path
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect();
    segments(&globs, &parts)
}

impl Stub {
    fn main_file(&self) -> PathBuf {
        self.sessions.join(format!("{}.jsonl", self.id))
    }

    fn subagent_file(&self, native_ref: &str) -> PathBuf {
        self.sessions
            .join(&self.id)
            .join("subagents")
            .join(format!("{native_ref}.jsonl"))
    }

    fn subagent_files(&self) -> Vec<PathBuf> {
        let dir = self.sessions.join(&self.id).join("subagents");
        let mut files: Vec<PathBuf> = fs::read_dir(dir)
            .map(|rd| rd.filter_map(|e| e.ok().map(|e| e.path())).collect())
            .unwrap_or_default();
        files.sort();
        files
    }

    fn resume(&mut self, id: String) -> Result<()> {
        self.id = id;
        let main = self.main_file();
        if !main.exists() {
            print_frame(&Frame::Error {
                code: "session_not_found".into(),
                message: self.id.clone(),
            })?;
            bail!("no session {}", self.id);
        }
        let mut handles = BTreeMap::new();
        let mut recorded_cwd = None;
        let mut open_calls = Vec::new();
        for frame in read_frames(&main)? {
            match frame {
                Frame::Session { cwd, .. } => recorded_cwd = Some(cwd),
                Frame::Relocated { to, .. } => recorded_cwd = Some(to),
                Frame::User { text, source } => {
                    if source == "prompt" && self.first_prompt.is_none() {
                        self.first_prompt = Some(text.clone());
                    }
                    self.conversation.push(text);
                }
                Frame::Compacted { .. } => {
                    self.first_prompt = None;
                    self.conversation.clear();
                }
                Frame::SubagentStarted {
                    native_ref, handle, ..
                } => {
                    self.subagent_count += 1;
                    handles.insert(native_ref, handle);
                }
                Frame::ToolCall {
                    sub: None, item, ..
                } => open_calls.push(item),
                Frame::ToolResult {
                    sub: None, item, ..
                } => open_calls.retain(|i| *i != item),
                Frame::RuleLoaded { sub: None, key, .. } => {
                    self.delivered.insert(("lead".into(), key));
                }
                _ => {}
            }
        }
        for file in self.subagent_files() {
            for frame in read_frames(&file)? {
                if let Frame::RuleLoaded {
                    sub: Some(r), key, ..
                } = frame
                {
                    self.delivered
                        .insert((handles.get(&r).cloned().unwrap_or(r), key));
                }
            }
        }
        for item in open_calls {
            let closed = Frame::ToolResult {
                sub: None,
                item,
                status: "error".into(),
                output: "No result provided".into(),
                changes: Vec::new(),
            };
            append(&main, &closed)?;
        }
        print_frame(&Frame::Session {
            id: self.id.clone(),
            cwd: self.cwd.display().to_string(),
        })?;
        let here = self.cwd.display().to_string();
        if let Some(from) = recorded_cwd.filter(|c| *c != here) {
            let moved = Frame::Relocated { from, to: here };
            append(&main, &moved)?;
            print_frame(&moved)?;
        }
        Ok(())
    }

    fn emit(&self, agent: &Agent, frame: Frame) -> Result<()> {
        if !matches!(frame, Frame::TextDelta { .. }) {
            append(&agent.file, &frame)?;
        }
        if agent.stream {
            print_frame(&frame)?;
        }
        Ok(())
    }

    fn native_files(&self, dir: &Path) -> Vec<String> {
        let mut files = Vec::new();
        for ancestor in dir.ancestors() {
            files.push(ancestor.join("AGENTS.md"));
            files.push(ancestor.join("CLAUDE.md"));
        }
        files.push(dir.join(".github/copilot-instructions.md"));
        for rules in [dir.join(".claude/rules"), dir.join(".cursor/rules")] {
            if let Ok(rd) = fs::read_dir(rules) {
                let mut found: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
                found.sort();
                files.extend(found);
            }
        }
        lines_of(&files)
    }

    fn lead(&self) -> Agent {
        let mut context: Vec<String> = self.system.lines().map(str::to_string).collect();
        if !self.hide_native {
            context.extend(self.native_files(&self.cwd));
        }
        Agent {
            sub: None,
            key: "lead".into(),
            model: self
                .script
                .report_model
                .clone()
                .unwrap_or_else(|| self.model.clone()),
            instructions: self.system.clone(),
            context,
            stream: true,
            file: self.main_file(),
            results: Vec::new(),
            last_id: String::new(),
            last_message: String::new(),
            loaded: BTreeSet::new(),
        }
    }

    fn note(&mut self, command: Command) -> Seen {
        match command {
            Command::Steer { text } | Command::Prompt { text } => {
                self.pending.push(text);
                Seen::Nothing
            }
            Command::Interrupt { text } => Seen::Interrupt(text),
            Command::Permission { id, allow, message } => Seen::Permission { id, allow, message },
            Command::Compact => {
                self.compact_requested = true;
                Seen::Nothing
            }
            Command::Shutdown => std::process::exit(0),
        }
    }

    fn turn(&mut self, text: String, source: &str) -> Result<()> {
        let mut lead = self.lead();
        let mut next = Some((text, source.to_string()));
        let mut status = "completed";
        let mut resets_at = None;
        self.accepted.clear();
        while let Some((text, source)) = next.take() {
            self.emit(
                &lead,
                Frame::User {
                    text: text.clone(),
                    source: source.clone(),
                },
            )?;
            if source == "prompt" && self.first_prompt.is_none() {
                self.first_prompt = Some(text.clone());
            }
            self.conversation.push(text.clone());
            let steps = find(&self.script.lead, &text);
            match self.steps(&mut lead, &steps)? {
                Flow::Continue => {}
                Flow::Interrupted(Some(more)) => next = Some((more, "interrupt".into())),
                Flow::Interrupted(None) => status = "interrupted",
                Flow::Limited(at) => {
                    status = "limit";
                    resets_at = at;
                }
            }
        }
        print_frame(&Frame::TurnEnd {
            status: status.into(),
            resets_at,
        })
    }

    fn steps(&mut self, agent: &mut Agent, steps: &[Step]) -> Result<Flow> {
        for (i, step) in steps.iter().enumerate() {
            if i > 0
                && let Flow::Interrupted(more) = self.boundary(agent)?
            {
                return Ok(Flow::Interrupted(more));
            }
            let last = i + 1 == steps.len();
            let flow = match step {
                Step::Say { text } => self.say(agent, text, last)?,
                Step::Tool {
                    name,
                    server,
                    input,
                    ask,
                } => self.tool(agent, name, server.as_deref(), input, *ask)?,
                Step::Limit { resets_at } => limit(resets_at.clone())?,
                Step::Compact { drop_system } => {
                    let before = self.tokens(agent);
                    if *drop_system {
                        self.system.clear();
                        agent.instructions.clear();
                        agent.context = if self.hide_native {
                            Vec::new()
                        } else {
                            self.native_files(&self.cwd)
                        };
                    }
                    self.compact(agent, "auto", before, *drop_system)?;
                    Flow::Continue
                }
                Step::Subagent {
                    handle,
                    task,
                    stream,
                } => self.subagent(agent, handle, task, *stream)?,
            };
            if !matches!(flow, Flow::Continue) {
                return Ok(flow);
            }
            if self
                .compact_at
                .is_some_and(|at| agent.sub.is_none() && self.tokens(agent) >= at)
            {
                self.compact(agent, "auto", self.tokens(agent), false)?;
            }
        }
        Ok(Flow::Continue)
    }

    /// The lead's context in tokens, as the stub counts it: its context lines and the
    /// conversation since the last compaction.
    fn tokens(&self, agent: &Agent) -> u64 {
        let chars: usize = agent
            .context
            .iter()
            .chain(&self.conversation)
            .map(String::len)
            .sum();
        200 + (chars / 4) as u64
    }

    /// Drops the conversation and reports the compaction; the caller has dropped the system text
    /// already when `system_dropped`.
    fn compact(
        &mut self,
        agent: &Agent,
        trigger: &str,
        tokens_before: u64,
        system_dropped: bool,
    ) -> Result<()> {
        self.first_prompt = None;
        self.conversation.clear();
        self.accepted.clear();
        let frame = Frame::Compacted {
            trigger: trigger.into(),
            tokens_before,
            tokens_after: self.tokens(agent),
            summary: "The stub dropped the earlier turns.".into(),
            system: (!system_dropped).then(|| self.system.clone()),
        };
        self.emit(agent, frame)
    }

    /// A step boundary: take what arrived meanwhile and accept pending steers.
    fn boundary(&mut self, agent: &Agent) -> Result<Flow> {
        while let Ok(command) = self.commands.try_recv() {
            if let Seen::Interrupt(more) = self.note(command) {
                return Ok(Flow::Interrupted(more));
            }
        }
        if agent.sub.is_none() && std::mem::take(&mut self.compact_requested) {
            self.compact(agent, "manual", self.tokens(agent), false)?;
        }
        for text in std::mem::take(&mut self.pending) {
            print_frame(&Frame::SteerAccepted { text: text.clone() })?;
            append(
                &self.main_file(),
                &Frame::User {
                    text: text.clone(),
                    source: "steer".into(),
                },
            )?;
            if agent.sub.is_none() {
                self.conversation.push(text.clone());
                self.accepted.push(text);
            }
        }
        Ok(Flow::Continue)
    }

    fn render(&self, agent: &Agent, text: &str) -> String {
        let canaries: Vec<&str> = agent
            .context
            .iter()
            .filter(|l| l.contains("CANARY"))
            .map(String::as_str)
            .collect();
        let canaries = if canaries.is_empty() {
            "NONE".to_string()
        } else {
            canaries.join(" | ")
        };
        let said: Vec<&str> = self
            .conversation
            .iter()
            .flat_map(|text| text.lines())
            .filter(|l| l.contains("CANARY"))
            .collect();
        let said = if said.is_empty() {
            "NONE".to_string()
        } else {
            said.join(" | ")
        };
        text.replace(
            "{{first_prompt}}",
            self.first_prompt.as_deref().unwrap_or_default(),
        )
        .replace("{{steers}}", &self.accepted.join(" "))
        .replace("{{canaries}}", &canaries)
        .replace("{{conversation}}", &said)
        .replace("{{instructions}}", &agent.instructions)
        .replace("{{results}}", &agent.results.join("; "))
        .replace("{{last_id}}", &agent.last_id)
    }

    fn render_value(&self, agent: &Agent, value: &Value) -> Value {
        match value {
            Value::String(s) => Value::String(self.render(agent, s)),
            Value::Array(items) => {
                Value::Array(items.iter().map(|v| self.render_value(agent, v)).collect())
            }
            Value::Object(map) => Value::Object(
                map.iter()
                    .map(|(k, v)| (k.clone(), self.render_value(agent, v)))
                    .collect(),
            ),
            other => other.clone(),
        }
    }

    fn usage(&self, agent: &Agent, item: &str) -> Result<()> {
        let context: usize = agent.context.iter().map(String::len).sum();
        self.emit(
            agent,
            Frame::Usage {
                sub: agent.sub.clone(),
                item: item.to_string(),
                model: agent.model.clone(),
                input_tokens: 200 + (context / 4) as u64,
                output_tokens: 20,
                cost_usd: 0.0001,
            },
        )
    }

    fn say(&mut self, agent: &mut Agent, text: &str, last: bool) -> Result<Flow> {
        let text = self.render(agent, text);
        let item = new_item();
        let middle = text
            .char_indices()
            .nth(text.chars().count() / 2)
            .map_or(text.len(), |(i, _)| i);
        for part in [&text[..middle], &text[middle..]] {
            self.emit(
                agent,
                Frame::TextDelta {
                    sub: agent.sub.clone(),
                    item: item.clone(),
                    text: part.to_string(),
                },
            )?;
        }
        let last = last && agent.sub.is_none();
        self.emit(
            agent,
            Frame::Message {
                sub: agent.sub.clone(),
                item: item.clone(),
                text: text.clone(),
                last,
            },
        )?;
        self.usage(agent, &item)?;
        agent.last_message = text;
        Ok(Flow::Continue)
    }

    fn tool(
        &mut self,
        agent: &mut Agent,
        name: &str,
        server: Option<&str>,
        input: &Value,
        ask: bool,
    ) -> Result<Flow> {
        let input = self.render_value(agent, input);
        let item = new_item();
        let sub = agent.sub.clone();
        let call = Frame::ToolCall {
            sub: sub.clone(),
            item: item.clone(),
            name: name.into(),
            server: server.map(str::to_string),
            input: input.clone(),
        };
        self.emit(agent, call)?;
        if ask {
            let id = new_item();
            self.emit(
                agent,
                Frame::PermissionRequest {
                    sub: sub.clone(),
                    id: id.clone(),
                    tool: name.into(),
                    input: input.clone(),
                },
            )?;
            let (allow, message) = loop {
                let Ok(command) = self.commands.recv() else {
                    std::process::exit(0)
                };
                match self.note(command) {
                    Seen::Permission {
                        id: answered,
                        allow,
                        message,
                    } if answered == id => break (allow, message),
                    Seen::Interrupt(more) => {
                        self.emit(
                            agent,
                            Frame::ToolResult {
                                sub,
                                item,
                                status: "interrupted".into(),
                                output: String::new(),
                                changes: Vec::new(),
                            },
                        )?;
                        return Ok(Flow::Interrupted(more));
                    }
                    _ => {}
                }
            };
            self.emit(
                agent,
                Frame::PermissionDecided {
                    sub: sub.clone(),
                    id,
                    allow,
                    message: message.clone(),
                },
            )?;
            if !allow {
                let output = message.unwrap_or_else(|| "denied".into());
                self.emit(
                    agent,
                    Frame::ToolResult {
                        sub,
                        item: item.clone(),
                        status: "denied".into(),
                        output,
                        changes: Vec::new(),
                    },
                )?;
                self.usage(agent, &item)?;
                return Ok(Flow::Continue);
            }
        }
        let text = |key: &str| {
            input
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        let mut touched = Vec::new();
        let mut changes = Vec::new();
        let outcome: Result<String> = match (server, name) {
            (Some(key), _) => self.mcp_call(key, name, &input, agent),
            (None, "read") => {
                let path = text("path");
                touched.push(path.clone());
                let full = self.cwd.join(&path);
                let content = fs::read_to_string(&full).with_context(|| format!("read {path}"));
                if let Some(dir) = full.parent() {
                    self.load_nested(agent, dir);
                }
                content
            }
            (None, "write") => {
                let path = text("path");
                touched.push(path.clone());
                let full = self.cwd.join(&path);
                if let Some(dir) = full.parent() {
                    fs::create_dir_all(dir)?;
                }
                let before = fs::read_to_string(&full).ok();
                let after = text("text");
                changes.push(written(&path, before.as_deref(), &after));
                fs::write(&full, after)
                    .map(|()| format!("wrote {path}"))
                    .map_err(Into::into)
            }
            (None, "list") => {
                let path = text("path");
                touched.push(path.clone());
                fs::read_dir(self.cwd.join(&path))
                    .map(|rd| {
                        let mut names: Vec<String> = rd
                            .filter_map(|e| {
                                e.ok().map(|e| e.file_name().to_string_lossy().into_owned())
                            })
                            .collect();
                        names.sort();
                        names.join("\n")
                    })
                    .map_err(Into::into)
            }
            (None, "shell") => {
                let command = text("command");
                touched.extend(
                    command
                        .split_whitespace()
                        .map(|w| w.trim_matches(|c| c == '\'' || c == '"').to_string()),
                );
                match self.shell(&command)? {
                    Ok(output) => Ok(output),
                    Err(more) => {
                        self.emit(
                            agent,
                            Frame::ToolResult {
                                sub,
                                item,
                                status: "interrupted".into(),
                                output: String::new(),
                                changes: Vec::new(),
                            },
                        )?;
                        return Ok(Flow::Interrupted(more));
                    }
                }
            }
            (None, other) => Err(anyhow!("no tool {other}")),
        };
        if let (Some(_), Ok(output)) = (server, &outcome) {
            agent.context.extend(output.lines().map(str::to_string));
        }
        if outcome.is_err() {
            changes.clear();
        }
        let (status, output) = match outcome {
            Ok(output) => {
                if let Some(id) = serde_json::from_str::<Value>(&output)
                    .ok()
                    .and_then(|value| value.get("id")?.as_str().map(str::to_string))
                {
                    agent.last_id = id;
                }
                ("ok", output)
            }
            Err(e) => ("error", format!("{e:#}")),
        };
        self.emit(
            agent,
            Frame::ToolResult {
                sub: sub.clone(),
                item: item.clone(),
                status: status.into(),
                output,
                changes,
            },
        )?;
        for path in touched {
            self.deliver_rules(agent, &item, &path)?;
        }
        self.usage(agent, &item)?;
        Ok(Flow::Continue)
    }

    fn load_nested(&self, agent: &mut Agent, dir: &Path) {
        let hidden = self.hide_native || agent.sub.as_ref().is_some_and(|_| self.omits(&agent.key));
        if hidden
            || dir == self.cwd
            || !dir.starts_with(&self.cwd)
            || !agent.loaded.insert(dir.to_path_buf())
        {
            return;
        }
        agent.context.extend(lines_of(&[dir.join("AGENTS.md")]));
    }

    fn omits(&self, handle: &str) -> bool {
        self.agents
            .iter()
            .any(|a| a.handle == handle && a.omit_context_files)
    }

    fn deliver_rules(&mut self, agent: &mut Agent, item: &str, path: &str) -> Result<()> {
        let here = format!("{}/", self.cwd.display());
        let rel = path
            .strip_prefix(&here)
            .unwrap_or(path)
            .trim_start_matches("./")
            .to_string();
        let matching: Vec<PathTrigger> = self
            .rules
            .iter()
            .filter(|r| r.globs.iter().any(|g| glob_match(g, &rel)))
            .cloned()
            .collect();
        for rule in matching {
            if !self.delivered.insert((agent.key.clone(), rule.key.clone())) {
                continue;
            }
            agent.context.extend(rule.text.lines().map(str::to_string));
            self.emit(
                agent,
                Frame::RuleLoaded {
                    sub: agent.sub.clone(),
                    item: item.to_string(),
                    key: rule.key,
                },
            )?;
        }
        Ok(())
    }

    /// Runs a shell command while watching standard input. Err carries an interrupt.
    fn shell(&mut self, command: &str) -> Result<Result<String, Option<String>>> {
        let mut child = Process::new("/bin/sh")
            .arg("-c")
            .arg(command)
            .current_dir(&self.cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        loop {
            if child.try_wait()?.is_some() {
                let output = child.wait_with_output()?;
                let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
                text.push_str(&String::from_utf8_lossy(&output.stderr));
                return Ok(Ok(text));
            }
            match self.commands.recv_timeout(Duration::from_millis(20)) {
                Ok(command) => {
                    if let Seen::Interrupt(more) = self.note(command) {
                        child.kill()?;
                        child.wait()?;
                        return Ok(Err(more));
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => std::process::exit(0),
            }
        }
    }

    fn mcp_call(&self, key: &str, name: &str, input: &Value, agent: &Agent) -> Result<String> {
        let server = self
            .mcp
            .iter()
            .find(|s| s.key == key)
            .ok_or_else(|| anyhow!("no MCP server {key}"))?;
        let mut child = Process::new(&server.command)
            .args(&server.args)
            .current_dir(&self.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .with_context(|| format!("start MCP server {key}"))?;
        let mut stdin = child.stdin.take().ok_or_else(|| anyhow!("no stdin"))?;
        let mut stdout = BufReader::new(child.stdout.take().ok_or_else(|| anyhow!("no stdout"))?);
        let mut reply = String::new();
        let init = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": {"name": "gremlet-stub-harness", "version": VERSION}}});
        writeln!(stdin, "{init}")?;
        stdout.read_line(&mut reply)?;
        writeln!(
            stdin,
            "{}",
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
        )?;
        let call = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
            "name": name, "arguments": input, "_meta": {"agent": agent.key}}});
        writeln!(stdin, "{call}")?;
        reply.clear();
        stdout.read_line(&mut reply)?;
        drop(stdin);
        child.wait()?;
        let reply: Value = serde_json::from_str(&reply).context("MCP reply")?;
        if let Some(error) = reply.get("error") {
            bail!("MCP error: {error}");
        }
        Ok(reply
            .pointer("/result/content/0/text")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string())
    }

    fn subagent(
        &mut self,
        lead: &mut Agent,
        handle: &str,
        task: &str,
        stream: bool,
    ) -> Result<Flow> {
        let Some(def) = self.agents.iter().find(|a| a.handle == handle).cloned() else {
            lead.results.push(format!("{handle}: no such subagent"));
            return Ok(Flow::Continue);
        };
        self.subagent_count += 1;
        let native_ref = format!("agent-{}", self.subagent_count);
        let started = Frame::SubagentStarted {
            native_ref: native_ref.clone(),
            handle: handle.into(),
            task: task.into(),
        };
        append(&self.main_file(), &started)?;
        print_frame(&started)?;
        let mut context: Vec<String> = def.instructions.lines().map(str::to_string).collect();
        if !self.hide_native && !def.omit_context_files {
            context.extend(self.native_files(&self.cwd));
        }
        let mut agent = Agent {
            sub: Some(native_ref.clone()),
            key: handle.into(),
            model: def.model.clone().unwrap_or_else(|| self.model.clone()),
            instructions: def.instructions.clone(),
            context,
            stream,
            file: self.subagent_file(&native_ref),
            results: Vec::new(),
            last_id: String::new(),
            last_message: String::new(),
            loaded: BTreeSet::new(),
        };
        self.emit(
            &agent,
            Frame::User {
                text: task.into(),
                source: "prompt".into(),
            },
        )?;
        let steps = find(&self.script.subagents, task);
        let flow = self.steps(&mut agent, &steps)?;
        let ended = Frame::SubagentEnded {
            native_ref,
            result: agent.last_message.clone(),
        };
        append(&self.main_file(), &ended)?;
        print_frame(&ended)?;
        lead.results
            .push(format!("{handle}: {}", agent.last_message));
        Ok(flow)
    }
}

fn lines_of(files: &[PathBuf]) -> Vec<String> {
    files
        .iter()
        .filter_map(|f| fs::read_to_string(f).ok())
        .flat_map(|t| t.lines().map(str::to_string).collect::<Vec<_>>())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::glob_match;

    #[test]
    fn globs() {
        assert!(glob_match("src/alpha/**", "src/alpha/x.txt"));
        assert!(glob_match("src/alpha/**", "src/alpha/deep/x.txt"));
        assert!(!glob_match("src/alpha/**", "src/beta/y.txt"));
        assert!(!glob_match("src/alpha/**", "src"));
        assert!(glob_match("**/*.rs", "crates/a/src/lib.rs"));
        assert!(glob_match("src/?eta/*.txt", "src/beta/y.txt"));
    }
}
