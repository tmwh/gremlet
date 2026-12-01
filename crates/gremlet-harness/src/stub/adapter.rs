use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::StreamExt;
use futures_util::stream::BoxStream;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

use super::protocol::{API_KEY_ENV, CONFIG_DIR_ENV, Command, Frame, StubAgent, VERSION};
use crate::account::{AccountHome, AccountStatus, Credential, LoginMethod};
use crate::capabilities::{
    AlwaysTextAfterCompaction, Capabilities, CompactionSupport, CompactionThreshold,
    HarnessDescriptor, LimitReport, NativeFilesHide, PathTriggerDelivery, PermissionPrompts,
    Reasoning, Relocation, Sandbox, Steer, SubagentEvents, SubagentTools,
};
use crate::contract::{HarnessAdapter, HarnessSession, Installation};
use crate::error::{Error, IoContext, Result};
use crate::event::{
    AdapterOutput, AgentRef, Brief, CompactionTrigger, Delta, DeltaKind, EndReason, EndReport,
    Event, EventKind, FileChange, InputSource, NoticeLevel, PermissionDecision, PermissionId,
    PermissionRequest, RestoreVia, ToolOrigin, ToolStatus, Usage, UsageTotals,
};
use crate::run::{ContextRestore, DeliverMode, Delivery, Input, Message, NativeFiles, RunCx};
use crate::runtime::{ChildProcess, ProcessSpec, Signal, WorkspaceRuntime, WorkspaceSpec};
use crate::session::{
    Bundle, BundleFile, BundleRoot, EmittedIndex, ImportReport, SessionCx, SessionLayout,
};

/// The adapter for `gremlet-stub-harness`. `program` is the binary, launched by full path;
/// `script` is the file that stands in for the model.
#[derive(Debug, Clone)]
pub struct StubAdapter {
    program: PathBuf,
    script: PathBuf,
    native_fetch: bool,
}

impl StubAdapter {
    pub fn new(program: impl Into<PathBuf>, script: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            script: script.into(),
            native_fetch: false,
        }
    }

    /// Declares a native fetch, as a harness with its own does, so the worker lists no
    /// `web_fetch` for it.
    #[must_use]
    pub fn with_native_fetch(mut self) -> Self {
        self.native_fetch = true;
        self
    }

    fn sessions(home: &AccountHome) -> PathBuf {
        home.dir.join("sessions")
    }
}

#[async_trait]
impl HarnessAdapter for StubAdapter {
    fn descriptor(&self) -> HarnessDescriptor {
        HarnessDescriptor {
            name: "stub".into(),
            tested_versions: format!("={VERSION}"),
            capabilities: Capabilities {
                text_deltas: true,
                reasoning: Reasoning::None,
                steer: Steer::AfterRunningTool,
                interrupt: true,
                subagent_events: SubagentEvents::LiveAttributed,
                subagent_model: true,
                subagent_tools: SubagentTools::None,
                subagent_brief: true,
                permission_prompts: PermissionPrompts::LeadAndSubagents,
                sandbox: Sandbox::None,
                cost_reported: true,
                limit_report: LimitReport::OnDemand,
                relocation: Relocation::Native,
                context_index_native: false,
                context_path_trigger: PathTriggerDelivery::NativeAfter,
                native_files_hide: NativeFilesHide::PerSubagent,
                compaction: CompactionSupport {
                    reported: true,
                    on_demand: true,
                    threshold: CompactionThreshold::Tokens,
                    always_text: AlwaysTextAfterCompaction::Unverified,
                },
                native_fetch: self.native_fetch,
                stated_limits: Vec::new(),
            },
        }
    }

    async fn probe(&self, rt: &dyn WorkspaceRuntime) -> Result<Installation> {
        let ws = rt
            .ensure(&WorkspaceSpec {
                key: "harness-probe".into(),
            })
            .await?;
        let spec = ProcessSpec {
            program: self.program.clone(),
            args: vec!["--version".into()],
            ..Default::default()
        };
        let mut child = rt
            .spawn(&ws, spec)
            .await
            .map_err(|e| Error::NotInstalled(e.to_string()))?;
        let mut out = String::new();
        if let Some(mut stdout) = child.take_stdout() {
            tokio::io::AsyncReadExt::read_to_string(&mut stdout, &mut out)
                .await
                .context(|| "read the version".into())?;
        }
        child.wait().await?;
        let version = out
            .trim()
            .strip_prefix("gremlet-stub-harness ")
            .ok_or_else(|| Error::NotInstalled(format!("unexpected version output {out:?}")))?;
        Ok(Installation {
            program: self.program.clone(),
            version: version.to_string(),
        })
    }

    async fn account_status(&self, home: &AccountHome) -> Result<AccountStatus> {
        if let Credential::ApiKey { provider, .. } = &home.credential {
            return Ok(AccountStatus {
                signed_in: true,
                notes: vec![format!(
                    "an API key for {provider}: no limit windows, only rate-limit errors"
                )],
                ..Default::default()
            });
        }
        let output = tokio::process::Command::new(&self.program)
            .arg("status")
            .env_clear()
            .env(CONFIG_DIR_ENV, &home.dir)
            .output()
            .await
            .context(|| format!("run {} status", self.program.display()))?;
        if !output.status.success() {
            return Err(Error::Protocol(
                String::from_utf8_lossy(&output.stderr).into_owned(),
            ));
        }
        Ok(serde_json::from_slice(&output.stdout)?)
    }

    fn login_files(&self) -> &'static [&'static str] {
        &["login.json"]
    }

    fn login_command(&self, home: &AccountHome, method: LoginMethod) -> ProcessSpec {
        let (LoginMethod::Browser { provider } | LoginMethod::DeviceCode { provider }) = method;
        ProcessSpec {
            program: self.program.clone(),
            args: vec!["login".into(), "--provider".into(), provider],
            env: BTreeMap::from([(CONFIG_DIR_ENV.to_string(), home.dir.display().to_string())]),
            cwd: Some(home.dir.clone()),
        }
    }

    fn session_layout(&self, cx: &SessionCx) -> Result<SessionLayout> {
        let left_out = vec![
            "login.json: the login, never part of a bundle".to_string(),
            "state.json: per-config-root state the stub rewrites at every start".to_string(),
        ];
        let Some(id) = &cx.harness_session_id else {
            return Ok(SessionLayout {
                files: Vec::new(),
                left_out,
            });
        };
        let file = |rel: PathBuf| BundleFile {
            root: BundleRoot::AccountHome,
            rel,
            line_delimited: true,
            append_only: true,
        };
        let main = PathBuf::from("sessions").join(format!("{id}.jsonl"));
        if !cx.account_home.dir.join(&main).exists() {
            return Err(Error::Invalid(format!("no session file for {id}")));
        }
        let mut files = vec![file(main)];
        let subagents = PathBuf::from("sessions").join(id).join("subagents");
        let mut names: Vec<String> = match std::fs::read_dir(cx.account_home.dir.join(&subagents)) {
            Ok(rd) => rd
                .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
                .collect(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e).context(|| "scan the subagent transcripts".into()),
        };
        names.sort();
        files.extend(
            names
                .into_iter()
                .filter(|n| n.ends_with(".jsonl"))
                .map(|n| file(subagents.join(n))),
        );
        Ok(SessionLayout { files, left_out })
    }

    async fn import_session(&self, cx: &SessionCx, bundle: &Bundle) -> Result<ImportReport> {
        bundle.check_shape("stub")?;
        let items: Vec<_> = bundle
            .files
            .iter()
            .map(|file| {
                let root = match file.root {
                    BundleRoot::AccountHome => &cx.account_home.dir,
                    BundleRoot::Meta => &cx.meta_dir,
                };
                (root.clone(), file.rel.clone(), bundle.path_of(file))
            })
            .collect();
        crate::session::place(&items)?;
        Ok(ImportReport {
            harness_session_id: bundle.origin.harness_session_id.clone(),
            rewritten: Vec::new(),
            not_carried: Vec::new(),
            notes: vec!["the stub records the new working directory itself when it resumes".into()],
        })
    }

    async fn start(&self, cx: &RunCx, input: Input) -> Result<Box<dyn HarnessSession>> {
        let run_dir = &cx.run_dir;
        tokio::fs::create_dir_all(run_dir)
            .await
            .context(|| format!("create {}", run_dir.display()))?;
        let hidden = cx.context.native_files == NativeFiles::Hide;
        let agents: Vec<StubAgent> = cx
            .team
            .roster
            .iter()
            .map(|a| StubAgent {
                handle: a.handle.clone(),
                description: a.description.clone(),
                instructions: a.instructions.clone(),
                model: a.model.clone(),
                omit_context_files: hidden || cx.context.hide_native_for.contains(&a.handle),
            })
            .collect();
        let write = |name: &str, contents: String| {
            let path = run_dir.join(name);
            std::fs::write(&path, contents)
                .context(|| format!("write {}", path.display()))
                .map(|()| path)
        };
        let agents = write("agents.json", serde_json::to_string(&agents)?)?;
        let mcp = write("mcp.json", serde_json::to_string(&cx.mcp_servers)?)?;
        let rules = write("rules.json", serde_json::to_string(&cx.context.triggers)?)?;
        let system = write("system.md", cx.team.lead.instructions.clone())?;

        let arg = |p: &Path| p.display().to_string();
        let mut args = vec![
            "run".to_string(),
            "--script".into(),
            arg(&self.script),
            "--agents".into(),
            arg(&agents),
        ];
        args.extend([
            "--mcp-config".into(),
            arg(&mcp),
            "--rules".into(),
            arg(&rules),
        ]);
        args.extend([
            "--append-system-prompt-file".into(),
            arg(&system),
            "--model".into(),
            cx.team.lead.model.clone(),
        ]);
        if let Some(id) = &cx.session.harness_session_id {
            args.extend(["--resume".into(), id.clone()]);
        }
        if hidden {
            args.push("--no-context-files".into());
        }
        if let Some(tokens) = cx.context.compaction.threshold_tokens {
            args.extend(["--compact-at".into(), tokens.to_string()]);
        }
        let mut env = BTreeMap::from([(
            CONFIG_DIR_ENV.to_string(),
            cx.session.account_home.dir.display().to_string(),
        )]);
        if let Credential::ApiKey { key, .. } = &cx.session.account_home.credential {
            env.insert(API_KEY_ENV.to_string(), key.expose().to_string());
        }
        let spec = crate::confine::confine(
            ProcessSpec {
                program: self.program.clone(),
                args,
                env,
                cwd: Some(cx.session.workspace_root.clone()),
            },
            cx.confinement.as_deref(),
        )?;
        let mut child = cx
            .session
            .runtime
            .spawn(&cx.session.workspace, spec)
            .await?;
        let stdin = child
            .take_stdin()
            .ok_or_else(|| Error::Protocol("no stdin".into()))?;
        let stdout = child
            .take_stdout()
            .ok_or_else(|| Error::Protocol("no stdout".into()))?;
        if let Some(stderr) = child.take_stderr() {
            tokio::spawn(copy_to_file(stderr, run_dir.join("stderr.log")));
        }

        let shared = Arc::new(Mutex::new(Shared { active: true }));
        let (tx, rx) = mpsc::unbounded_channel();
        let writer: Writer = Arc::new(tokio::sync::Mutex::new(stdin));
        let restore = cx
            .context
            .compaction
            .restore
            .clone()
            .map(|restore| (restore, cx.team.lead.instructions.clone()));
        tokio::spawn(read_frames(
            stdout,
            tx,
            shared.clone(),
            writer.clone(),
            restore,
        ));
        let mut session = StubSession {
            writer,
            child,
            shared,
            events: Some(rx),
        };
        let Input::Prompt(text) = input;
        session.send(&Command::Prompt { text }).await?;
        Ok(Box::new(session))
    }

    async fn backfill(&self, cx: &SessionCx, emitted: &EmittedIndex) -> Result<Vec<Event>> {
        let layout = self.session_layout(cx)?;
        let sessions = Self::sessions(&cx.account_home);
        let mut mapper = Mapper::default();
        let mut events = Vec::new();
        let mut files: Vec<PathBuf> = layout
            .files
            .iter()
            .map(|f| cx.account_home.dir.join(&f.rel))
            .collect();
        files.retain(|f| f.starts_with(&sessions));
        for path in files {
            let text = tokio::fs::read_to_string(&path)
                .await
                .context(|| format!("read {}", path.display()))?;
            for frame in text
                .lines()
                .filter_map(|l| serde_json::from_str::<Frame>(l).ok())
            {
                for output in mapper.map(frame) {
                    let AdapterOutput::Event(mut event) = output else {
                        continue;
                    };
                    let Some(item) = event.item_id.clone() else {
                        continue;
                    };
                    if !emitted.contains(&event.agent, &item) {
                        event.backfilled = true;
                        events.push(event);
                    }
                }
            }
        }
        Ok(events)
    }
}

async fn copy_to_file(mut from: Box<dyn AsyncRead + Send + Unpin>, path: PathBuf) {
    if let Ok(mut file) = tokio::fs::File::create(&path).await {
        let _ = tokio::io::copy(&mut from, &mut file).await;
    }
}

struct Shared {
    active: bool,
}

struct StubSession {
    writer: Writer,
    child: Box<dyn ChildProcess>,
    shared: Arc<Mutex<Shared>>,
    events: Option<mpsc::UnboundedReceiver<AdapterOutput>>,
}

type Writer = Arc<tokio::sync::Mutex<Box<dyn AsyncWrite + Send + Unpin>>>;

async fn send(writer: &Writer, command: &Command) -> Result<()> {
    let mut line = serde_json::to_string(command)?;
    line.push('\n');
    let mut writer = writer.lock().await;
    writer
        .write_all(line.as_bytes())
        .await
        .context(|| "write to the harness".into())?;
    writer
        .flush()
        .await
        .context(|| "write to the harness".into())
}

impl StubSession {
    async fn send(&mut self, command: &Command) -> Result<()> {
        send(&self.writer, command).await
    }

    fn active(&self) -> bool {
        self.shared.lock().map(|s| s.active).unwrap_or(false)
    }
}

#[async_trait]
impl HarnessSession for StubSession {
    fn events(&mut self) -> BoxStream<'static, AdapterOutput> {
        match self.events.take() {
            Some(rx) => futures_util::stream::unfold(rx, |mut rx| async move {
                rx.recv().await.map(|o| (o, rx))
            })
            .boxed(),
            None => futures_util::stream::empty().boxed(),
        }
    }

    async fn deliver(&mut self, message: Message, mode: DeliverMode) -> Result<Delivery> {
        if !self.active() {
            return Ok(Delivery::NotRunning);
        }
        let command = match mode {
            DeliverMode::Steer => Command::Steer { text: message.text },
            DeliverMode::Interrupt => Command::Interrupt {
                text: Some(message.text),
            },
        };
        self.send(&command).await?;
        Ok(Delivery::Accepted)
    }

    async fn interrupt(&mut self) -> Result<()> {
        if self.active() {
            self.send(&Command::Interrupt { text: None }).await?;
        }
        Ok(())
    }

    async fn compact(&mut self) -> Result<()> {
        if self.active() {
            self.send(&Command::Compact).await?;
        }
        Ok(())
    }

    async fn answer_permission(
        &mut self,
        request: PermissionId,
        decision: PermissionDecision,
    ) -> Result<()> {
        let (allow, message) = match decision {
            PermissionDecision::Allow => (true, None),
            PermissionDecision::Deny { message } => (false, Some(message)),
        };
        self.send(&Command::Permission {
            id: request.0,
            allow,
            message,
        })
        .await
    }

    async fn shutdown(&mut self, grace: Duration) -> Result<()> {
        let _ = self.send(&Command::Shutdown).await;
        if tokio::time::timeout(grace, self.child.wait())
            .await
            .is_err()
        {
            self.child.signal(Signal::Kill)?;
            self.child.wait().await?;
        }
        Ok(())
    }
}

/// Reads the stub's standard output until its turn ends or the process exits, and emits the
/// one `Ended` either way. After a compaction it compares the system text the stub still holds
/// with the always text it was given, and steers the standing context in again (D69).
async fn read_frames(
    stdout: Box<dyn AsyncRead + Send + Unpin>,
    tx: mpsc::UnboundedSender<AdapterOutput>,
    shared: Arc<Mutex<Shared>>,
    writer: Writer,
    restore: Option<(ContextRestore, String)>,
) {
    let mut lines = BufReader::new(stdout).lines();
    let mut mapper = Mapper::default();
    let mut auth_required = false;
    let reason = loop {
        let line = match lines.next_line().await {
            Ok(Some(line)) => line,
            Ok(None) | Err(_) => {
                break if auth_required {
                    EndReason::AuthRequired
                } else {
                    EndReason::HarnessError {
                        code: "process_exited".into(),
                        message: "the harness exited before the run ended".into(),
                        retryable: true,
                    }
                };
            }
        };
        let frame = match serde_json::from_str::<Frame>(&line) {
            Ok(frame) => frame,
            Err(_) => {
                let raw = Event {
                    agent: AgentRef::Lead,
                    item_id: None,
                    backfilled: false,
                    kind: EventKind::Raw {
                        native_type: "line".into(),
                        native: Value::String(line),
                    },
                };
                let _ = tx.send(AdapterOutput::Event(raw));
                continue;
            }
        };
        match frame {
            Frame::TurnEnd { status, resets_at } => {
                break match status.as_str() {
                    "interrupted" => EndReason::Interrupted,
                    "limit" => EndReason::Limit { resets_at },
                    _ => EndReason::Completed,
                };
            }
            Frame::Error { ref code, .. } if code == "auth_required" => auth_required = true,
            _ => {}
        }
        let kept = match &frame {
            Frame::Compacted { system, .. } => Some(system.clone()),
            _ => None,
        };
        for output in mapper.map(frame) {
            let _ = tx.send(output);
        }
        if let (Some(system), Some((restore, always))) = (kept, &restore) {
            let lost = (system.as_deref() != Some(always)).then_some(always.as_str());
            let (text, outcome) = restore.delivery(lost);
            if send(&writer, &Command::Steer { text }).await.is_ok() {
                let restored = EventKind::ContextRestored {
                    hash: restore.hash.clone(),
                    outcome,
                    via: RestoreVia::Steer,
                };
                let _ = tx.send(AdapterOutput::Event(Event {
                    agent: AgentRef::Lead,
                    item_id: None,
                    backfilled: false,
                    kind: restored,
                }));
            }
        }
    };
    if let Ok(mut s) = shared.lock() {
        s.active = false;
    }
    let report = EndReport {
        reason,
        harness_session_id: mapper.session_id.clone(),
        usage: mapper.totals.clone(),
    };
    let _ = tx.send(AdapterOutput::Ended(report));
}

/// Maps the stub's frames to normalized outputs, for the live stream and for backfill alike.
#[derive(Default)]
struct Mapper {
    session_id: String,
    handles: BTreeMap<String, String>,
    totals: UsageTotals,
}

impl Mapper {
    fn agent(&self, sub: Option<String>) -> AgentRef {
        match sub {
            None => AgentRef::Lead,
            Some(native_ref) => AgentRef::Subagent {
                handle: self.handles.get(&native_ref).cloned(),
                native_ref,
            },
        }
    }

    fn map(&mut self, frame: Frame) -> Vec<AdapterOutput> {
        let event = |agent: AgentRef, item: Option<String>, kind: EventKind| {
            AdapterOutput::Event(Event {
                agent,
                item_id: item,
                backfilled: false,
                kind,
            })
        };
        match frame {
            Frame::Session { id, .. } => {
                self.session_id = id;
                Vec::new()
            }
            Frame::Relocated { from, to } => vec![event(
                AgentRef::Lead,
                None,
                EventKind::Notice {
                    level: NoticeLevel::Info,
                    code: "relocated".into(),
                    text: format!("the session moved from {from} to {to}"),
                },
            )],
            Frame::User { text, source } => {
                let source = match source.as_str() {
                    "steer" => InputSource::Steer,
                    "interrupt" => InputSource::Interrupt,
                    _ => InputSource::Trigger,
                };
                vec![event(
                    AgentRef::Lead,
                    None,
                    EventKind::Input { source, text },
                )]
            }
            Frame::TextDelta { sub, item, text } => {
                vec![AdapterOutput::Delta(Delta {
                    agent: self.agent(sub),
                    item_id: Some(item),
                    kind: DeltaKind::Text,
                    text,
                })]
            }
            Frame::Message {
                sub,
                item,
                text,
                last,
            } => {
                vec![event(
                    self.agent(sub),
                    Some(item),
                    EventKind::Message {
                        text,
                        is_final: last,
                    },
                )]
            }
            Frame::ToolCall {
                sub,
                item,
                name,
                server,
                input,
            } => {
                let origin = match server.as_deref() {
                    None => ToolOrigin::Builtin,
                    Some("gremlet") => ToolOrigin::Gremlet,
                    Some(other) => ToolOrigin::Mcp(other.into()),
                };
                vec![event(
                    self.agent(sub),
                    Some(item),
                    EventKind::ToolCall {
                        name,
                        origin,
                        input,
                    },
                )]
            }
            Frame::ToolResult {
                sub,
                item,
                status,
                output,
                changes,
            } => {
                let status = match status.as_str() {
                    "ok" => ToolStatus::Ok,
                    "denied" => ToolStatus::Denied,
                    "interrupted" => ToolStatus::Interrupted,
                    _ => ToolStatus::Error,
                };
                vec![event(
                    self.agent(sub),
                    Some(item),
                    EventKind::ToolResult {
                        status,
                        output,
                        duration_ms: None,
                        changes: FileChange::within_limit(changes),
                    },
                )]
            }
            Frame::SubagentStarted {
                native_ref,
                handle,
                task,
            } => {
                self.handles.insert(native_ref.clone(), handle.clone());
                vec![event(
                    AgentRef::Lead,
                    None,
                    EventKind::SubagentStarted {
                        handle: Some(handle),
                        native_ref,
                        brief: Brief::Text(task),
                    },
                )]
            }
            Frame::SubagentEnded { native_ref, result } => {
                vec![event(
                    AgentRef::Lead,
                    None,
                    EventKind::SubagentEnded {
                        native_ref,
                        result: Some(result),
                        usage: None,
                    },
                )]
            }
            Frame::PermissionRequest {
                sub,
                id,
                tool,
                input,
            } => {
                let agent = self.agent(sub);
                let id = PermissionId(id);
                vec![
                    event(
                        agent.clone(),
                        None,
                        EventKind::PermissionRequested {
                            id: id.clone(),
                            tool: tool.clone(),
                            input: input.clone(),
                        },
                    ),
                    AdapterOutput::Permission(PermissionRequest {
                        id,
                        agent,
                        tool,
                        input,
                    }),
                ]
            }
            Frame::PermissionDecided {
                sub,
                id,
                allow,
                message,
            } => {
                let decision = if allow {
                    PermissionDecision::Allow
                } else {
                    PermissionDecision::Deny {
                        message: message.unwrap_or_default(),
                    }
                };
                vec![event(
                    self.agent(sub),
                    None,
                    EventKind::PermissionDecided {
                        id: PermissionId(id),
                        decision,
                    },
                )]
            }
            Frame::SteerAccepted { text } => vec![event(
                AgentRef::Lead,
                None,
                EventKind::SteerAccepted { text },
            )],
            Frame::RuleLoaded { sub, item, key } => vec![event(
                self.agent(sub),
                Some(item),
                EventKind::Notice {
                    level: NoticeLevel::Info,
                    code: "rule_delivered".into(),
                    text: key,
                },
            )],
            Frame::Usage {
                sub,
                item,
                model,
                input_tokens,
                output_tokens,
                cost_usd,
            } => {
                let usage = Usage {
                    model: Some(model),
                    input_tokens,
                    output_tokens,
                    cached_input_tokens: 0,
                    cost_usd: Some(cost_usd),
                };
                self.totals.add(&usage);
                vec![event(self.agent(sub), Some(item), EventKind::Usage(usage))]
            }
            Frame::Error { code, message } => {
                vec![event(
                    AgentRef::Lead,
                    None,
                    EventKind::Notice {
                        level: NoticeLevel::Error,
                        code,
                        text: message,
                    },
                )]
            }
            Frame::Compacted {
                trigger,
                tokens_before,
                tokens_after,
                summary,
                ..
            } => vec![event(
                AgentRef::Lead,
                None,
                EventKind::Compaction {
                    trigger: if trigger == "manual" {
                        CompactionTrigger::Manual
                    } else {
                        CompactionTrigger::Auto
                    },
                    tokens_before: Some(tokens_before),
                    tokens_after: Some(tokens_after),
                    summary: Some(summary),
                },
            )],
            Frame::TurnEnd { .. } => Vec::new(),
        }
    }
}
