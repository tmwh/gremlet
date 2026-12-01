//! The harness adapter for oh-my-pi (docs/architecture.md section 3; the research is in
//! docs/research/harness-oh-my-pi.md and the spike results in docs/research/spike-results.md).
//!
//! One `omp --mode rpc` process per run attempt, with JSON lines on its standard streams:
//! commands in, session events, responses, and UI requests out. A permission prompt is a UI
//! request answered with one of its options; a steer is `steer` with the interrupt mode set to
//! `wait`, so that a running tool finishes first; an interrupt is `abort`. The account home is
//! the agent directory (`PI_CODING_AGENT_DIR`), and the session lives in a directory under the
//! meta directory.

mod account;
mod launch;
mod session;
mod stream;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::stream::BoxStream;
use gremlet_harness::confine::confine;
use gremlet_harness::env_target::EnvTarget;
use gremlet_harness::process::{JsonlProcess, JsonlWriter, NativeLine, output_stream};
use gremlet_harness::suite::Models;
use gremlet_harness::{
    AccountHome, AccountStatus, AdapterOutput, Bundle, Capabilities, Credential, DeliverMode,
    Delivery, EmittedIndex, EndReason, Error, Event, HarnessAdapter, HarnessDescriptor,
    HarnessSession, ImportReport, Input, Installation, LimitReport, LoginMethod, Message,
    NativeFilesHide, PathTriggerDelivery, PermissionDecision, PermissionId, PermissionPrompts,
    ProcessSpec, Reasoning, Relocation, Result, RunCx, Sandbox, SessionCx, SessionLayout, Steer,
    SubagentEvents, SubagentTools, WorkspaceRuntime,
};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};

use crate::stream::{Mapper, Shared, lock};

/// The adapter's name, which `GREMLET_CONTRACT_HARNESS` selects.
pub const NAME: &str = "omp";
/// The oh-my-pi version this adapter is tested against.
pub const TESTED_VERSION: &str = "19.2.1";

const READY_TIMEOUT: Duration = Duration::from_secs(60);

/// The oh-my-pi adapter. `program` is the pinned binary, launched by full path: oh-my-pi
/// replaces its own installed binary when it updates, so the worker keeps a copy per version.
#[derive(Debug, Clone)]
pub struct Omp {
    program: PathBuf,
}

impl Omp {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
        }
    }
}

/// The contract suite's target for this adapter, configured from the environment (see
/// [`EnvTarget`]). `GREMLET_CONTRACT_BIN` names the pinned copy; without it, `omp` is looked up
/// on the path. The models are those of the member's ChatGPT login (`openai-codex/…`); the lead
/// runs on gpt-6.1-terra because gpt-6-luna as the lead skipped steps of S6.
pub fn contract_target() -> EnvTarget {
    EnvTarget::new(
        NAME,
        "openai",
        Models {
            lead: "openai-codex/gpt-6.1-terra".into(),
            small: "openai-codex/gpt-6-luna".into(),
            large: "openai-codex/gpt-6.1-terra".into(),
            effort: Some("low".into()),
        },
        &[
            ".omp/agent/config.yml",
            ".omp/agent/models.yml",
            ".omp/agent/AGENTS.md",
            ".omp/agent/SYSTEM.md",
            ".omp/agent/agents",
            ".omp/agent/extensions",
            ".omp/plugins",
            ".omp/marketplaces.json",
        ],
        |bin| Arc::new(Omp::new(bin.unwrap_or_else(|| PathBuf::from("omp")))),
    )
}

#[async_trait]
impl HarnessAdapter for Omp {
    fn descriptor(&self) -> HarnessDescriptor {
        HarnessDescriptor {
            name: NAME.into(),
            tested_versions: format!("={TESTED_VERSION}"),
            capabilities: Capabilities {
                text_deltas: true,
                reasoning: Reasoning::Readable,
                steer: Steer::AfterRunningTool,
                interrupt: true,
                subagent_events: SubagentEvents::LiveAttributed,
                subagent_model: true,
                subagent_tools: SubagentTools::BuiltinOnly,
                subagent_brief: true,
                permission_prompts: PermissionPrompts::LeadOnly,
                sandbox: Sandbox::None,
                cost_reported: true,
                limit_report: LimitReport::OnDemand,
                relocation: Relocation::Native,
                context_index_native: false,
                context_path_trigger: PathTriggerDelivery::Steer,
                native_files_hide: NativeFilesHide::Session,
                stated_limits: vec![
                    "oh-my-pi is not an official client of any provider: a subscription login is used at the member's own risk, and the provider may restrict the account (D28).".into(),
                    "Subagents cannot ask for permission: they run every tool without asking, whatever the lead's permission mode.".into(),
                    "Per-subagent tool limits cover built-in tools only: MCP tools, the Gremlet toolset included, are available to every subagent (D39).".into(),
                    "oh-my-pi has no sandbox of its own: a confined run relies on the operating-system confinement around the process, and on a host directory nothing confines it (N-9).".into(),
                    "Limit windows are read between runs with oh-my-pi's usage command; no event reports a limit during a run.".into(),
                    "After a crash in the middle of a tool call, the resumed session gives that call a placeholder result, and the model may run the command again.".into(),
                    "The cheapest model of the ChatGPT login, gpt-6-luna, skipped steps as the lead after a resume, such as calling a subagent or running a command; gpt-6.1-terra did not.".into(),
                ],
            },
        }
    }

    async fn probe(&self, rt: &dyn WorkspaceRuntime) -> Result<Installation> {
        let spec = ProcessSpec {
            program: self.program.clone(),
            args: vec!["--version".into()],
            env: [("PI_SKIP_VERSION_CHECK".to_string(), "1".to_string())].into(),
            cwd: None,
        };
        Installation::probe(rt, spec).await
    }

    async fn account_status(&self, home: &AccountHome) -> Result<AccountStatus> {
        account::status(&self.program, home).await
    }

    fn login_command(&self, home: &AccountHome, _method: LoginMethod) -> ProcessSpec {
        let (Credential::Subscription { provider } | Credential::ApiKey { provider, .. }) =
            &home.credential;
        let provider = match provider.as_str() {
            "openai" => "openai-codex",
            other => other,
        };
        ProcessSpec {
            program: self.program.clone(),
            args: vec!["login".into(), provider.into()],
            env: launch::home_env(home),
            cwd: Some(home.dir.clone()),
        }
    }

    fn session_layout(&self, cx: &SessionCx) -> Result<SessionLayout> {
        session::layout(cx)
    }

    async fn import_session(&self, cx: &SessionCx, bundle: &Bundle) -> Result<ImportReport> {
        session::import(&self.program, cx, bundle).await
    }

    async fn start(&self, cx: &RunCx, input: Input) -> Result<Box<dyn HarnessSession>> {
        let spec = confine(
            launch::launch(&self.program, cx)?,
            cx.confinement.as_deref(),
        )?;
        let (process, mut lines) = JsonlProcess::spawn(
            cx.session.runtime.as_ref(),
            &cx.session.workspace,
            spec,
            &cx.run_dir,
        )
        .await?;
        let writer = process.writer();
        let shared = Arc::new(Mutex::new(Shared {
            running: true,
            ..Default::default()
        }));
        let (tx, rx) = mpsc::unbounded_channel();
        let servers = cx.mcp_servers.iter().map(|s| s.key.clone()).collect();
        let mut mapper = Mapper::new(
            shared.clone(),
            tx,
            writer.clone(),
            servers,
            cx.session.harness_session_id.clone(),
        );
        let (ready_tx, ready_rx) = oneshot::channel::<()>();
        let Input::Prompt(prompt) = input;
        tokio::spawn(async move {
            let mut ready = Some((ready_tx, prompt));
            while let Some(line) = lines.recv().await {
                match line {
                    NativeLine::Json(frame) if frame["type"] == "ready" => {
                        if let Some((tx, prompt)) = ready.take() {
                            mapper.configure().await;
                            mapper.prompt(&prompt).await;
                            let _ = tx.send(());
                        }
                    }
                    NativeLine::Json(frame) => mapper.on_frame(frame).await,
                    NativeLine::Text(_) => {}
                    NativeLine::Eof => break,
                }
            }
            mapper.end(EndReason::HarnessError {
                code: "process_exited".into(),
                message: "oh-my-pi exited before the run ended".into(),
                retryable: true,
            });
        });
        let mut session = OmpSession {
            process,
            writer,
            shared,
            events: Some(rx),
            commands: 0,
        };
        if tokio::time::timeout(READY_TIMEOUT, ready_rx).await.is_err() {
            session.shutdown(Duration::ZERO).await?;
            return Err(Error::Protocol(format!(
                "oh-my-pi sent no ready frame within {READY_TIMEOUT:?}"
            )));
        }
        Ok(Box::new(session))
    }

    async fn backfill(&self, cx: &SessionCx, emitted: &EmittedIndex) -> Result<Vec<Event>> {
        session::backfill(cx, emitted, &["gremlet".to_string()])
    }
}

struct OmpSession {
    process: JsonlProcess,
    writer: JsonlWriter,
    shared: Arc<Mutex<Shared>>,
    events: Option<mpsc::UnboundedReceiver<AdapterOutput>>,
    commands: u64,
}

impl OmpSession {
    fn running(&self) -> bool {
        let shared = lock(&self.shared);
        shared.running && !shared.stopped
    }

    async fn command(&mut self, mut command: Value) -> Result<()> {
        self.commands += 1;
        command["id"] = json!(format!("gremlet-{}", self.commands));
        self.writer.send(&command).await
    }
}

#[async_trait]
impl HarnessSession for OmpSession {
    fn events(&mut self) -> BoxStream<'static, AdapterOutput> {
        output_stream(self.events.take())
    }

    async fn deliver(&mut self, message: Message, mode: DeliverMode) -> Result<Delivery> {
        if !self.running() {
            return Ok(Delivery::NotRunning);
        }
        match mode {
            DeliverMode::Steer => {
                lock(&self.shared).steers.push(message.text.clone());
                self.command(json!({"type": "steer", "message": message.text}))
                    .await?;
            }
            DeliverMode::Interrupt => {
                lock(&self.shared).after_interrupt = Some(message.text);
                self.command(json!({"type": "abort"})).await?;
            }
        }
        Ok(Delivery::Accepted)
    }

    async fn interrupt(&mut self) -> Result<()> {
        if self.running() {
            self.command(json!({"type": "abort"})).await?;
        }
        Ok(())
    }

    async fn answer_permission(
        &mut self,
        request: PermissionId,
        decision: PermissionDecision,
    ) -> Result<()> {
        let (approve, deny) = lock(&self.shared)
            .permissions
            .remove(&request.0)
            .ok_or_else(|| {
                Error::Invalid(format!("no pending permission request {}", request.0))
            })?;
        if lock(&self.shared).stopped {
            return Ok(());
        }
        let value = match decision {
            PermissionDecision::Allow => approve,
            PermissionDecision::Deny { .. } => deny,
        };
        self.writer
            .send(&json!({"type": "extension_ui_response", "id": request.0, "value": value}))
            .await
    }

    async fn shutdown(&mut self, grace: Duration) -> Result<()> {
        lock(&self.shared).stopped = true;
        self.process.shutdown(grace).await
    }
}
