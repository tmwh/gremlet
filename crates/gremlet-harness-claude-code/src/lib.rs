//! The harness adapter for Claude Code (docs/architecture.md section 3; the research is in
//! docs/research/harness-claude-code.md and the spike results in docs/research/spike-results.md).
//!
//! One `claude -p` process per run attempt, with stream-json on both standard streams and
//! Claude Code's control protocol on the same pipes: permission prompts arrive as
//! `can_use_tool` requests, an interrupt and `get_usage` are control requests, and a steer is a
//! `user` line with priority `next`. The account home is the config root
//! (`CLAUDE_CONFIG_DIR`), and the session lives under a project directory named by Gremlet's
//! session key.

mod account;
mod launch;
mod session;
mod stream;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::stream::BoxStream;
use gremlet_harness::env_target::EnvTarget;
use gremlet_harness::process::{JsonlProcess, JsonlWriter, NativeLine, output_stream};
use gremlet_harness::suite::Models;
use gremlet_harness::{
    AccountHome, AccountStatus, AdapterOutput, AlwaysTextAfterCompaction, Bundle, Capabilities,
    CompactionSupport, CompactionThreshold, DeliverMode, Delivery, EmittedIndex, EndReason, Error,
    Event, HarnessAdapter, HarnessDescriptor, HarnessSession, ImportReport, Input, Installation,
    LimitReport, LoginMethod, Message, NativeFilesHide, PathTriggerDelivery, PermissionDecision,
    PermissionId, PermissionPrompts, ProcessSpec, Reasoning, Relocation, Result, RunCx, Sandbox,
    SessionCx, SessionLayout, Steer, SubagentEvents, SubagentTools, WorkspaceRuntime,
};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::stream::{Mapper, Shared};

/// The adapter's name, which `GREMLET_CONTRACT_HARNESS` selects.
pub const NAME: &str = "claude-code";
/// The Claude Code version this adapter is tested against.
pub const TESTED_VERSION: &str = "2.1.286";

/// The Claude Code adapter. `program` is the pinned binary, launched by full path.
#[derive(Debug, Clone)]
pub struct ClaudeCode {
    program: PathBuf,
}

impl ClaudeCode {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
        }
    }

    /// The tested version in a versions directory laid out as Claude Code's own
    /// (`<dir>/<version>`).
    pub fn pinned_in(versions_dir: &Path) -> Self {
        Self::new(versions_dir.join(TESTED_VERSION))
    }
}

/// The contract suite's target for this adapter, configured from the environment (see
/// [`EnvTarget`]). Without `GREMLET_CONTRACT_BIN` it uses the tested version from the member's
/// own versions directory, read-only and launched by full path.
pub fn contract_target() -> EnvTarget {
    EnvTarget::new(
        NAME,
        "anthropic",
        Models {
            lead: "claude-haiku-4-5-20251001".into(),
            small: "claude-haiku-4-5-20251001".into(),
            large: "claude-sonnet-5-5".into(),
            effort: None,
        },
        &[
            ".claude/settings.json",
            ".claude/settings.local.json",
            ".claude/CLAUDE.md",
            ".claude/agents",
            ".claude/commands",
            ".claude/skills",
            ".claude/hooks",
        ],
        |bin| {
            let adapter = match bin {
                Some(bin) => ClaudeCode::new(bin),
                None => ClaudeCode::pinned_in(
                    &PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                        .join(".local/share/claude/versions"),
                ),
            };
            Arc::new(adapter)
        },
    )
}

#[async_trait]
impl HarnessAdapter for ClaudeCode {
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
                subagent_tools: SubagentTools::AllowAndDeny,
                subagent_brief: true,
                permission_prompts: PermissionPrompts::LeadAndSubagents,
                sandbox: Sandbox::None,
                cost_reported: true,
                limit_report: LimitReport::OnDemand,
                relocation: Relocation::Native,
                context_index_native: false,
                context_path_trigger: PathTriggerDelivery::Steer,
                native_files_hide: NativeFilesHide::PerSubagent,
                compaction: CompactionSupport {
                    reported: true,
                    on_demand: true,
                    threshold: CompactionThreshold::Tokens,
                    always_text: AlwaysTextAfterCompaction::Kept,
                },
                stated_limits: Vec::new(),
            },
        }
    }

    async fn probe(&self, rt: &dyn WorkspaceRuntime) -> Result<Installation> {
        let spec = ProcessSpec {
            program: self.program.clone(),
            args: vec!["--version".into()],
            env: [("DISABLE_AUTOUPDATER".to_string(), "1".to_string())].into(),
            cwd: None,
        };
        Installation::probe(rt, spec).await
    }

    /// On Linux the login is a file in the root; on macOS it is a Keychain item.
    fn login_files(&self) -> &'static [&'static str] {
        &[".credentials.json"]
    }

    /// The standard config root itself: on macOS the login is a Keychain item keyed by the root,
    /// so no other root can use it (D70).
    fn login_home(&self, _worker_root: &Path) -> Result<PathBuf> {
        launch::standard_root()
            .ok_or_else(|| Error::NotInstalled("neither CLAUDE_CONFIG_DIR nor HOME is set".into()))
    }

    async fn account_status(&self, home: &AccountHome) -> Result<AccountStatus> {
        account::status(&self.program, home).await
    }

    fn login_command(&self, home: &AccountHome, _method: LoginMethod) -> ProcessSpec {
        ProcessSpec {
            program: self.program.clone(),
            args: vec!["auth".into(), "login".into()],
            env: launch::home_env(&home.dir, &home.credential),
            cwd: Some(home.dir.clone()),
        }
    }

    fn session_layout(&self, cx: &SessionCx) -> Result<SessionLayout> {
        session::layout(cx)
    }

    async fn import_session(&self, cx: &SessionCx, bundle: &Bundle) -> Result<ImportReport> {
        session::import(cx, bundle)
    }

    async fn start(&self, cx: &RunCx, input: Input) -> Result<Box<dyn HarnessSession>> {
        let launch = launch::launch(&self.program, cx, || uuid::Uuid::now_v7().to_string())?;
        let (process, mut lines) = JsonlProcess::spawn(
            cx.session.runtime.as_ref(),
            &cx.session.workspace,
            launch.spec,
            &cx.run_dir,
        )
        .await?;
        let shared = Arc::new(Mutex::new(Shared {
            turn_active: true,
            ..Default::default()
        }));
        let (tx, rx) = mpsc::unbounded_channel();
        let mut mapper = Mapper::new(
            shared.clone(),
            tx,
            launch.session_id,
            cx.session.harness_session_id.is_some(),
        );
        mapper.restore_hash = cx
            .context
            .compaction
            .restore
            .as_ref()
            .map(|restore| restore.hash.clone());
        tokio::spawn(async move {
            while let Some(line) = lines.recv().await {
                match line {
                    NativeLine::Json(v) => mapper.on_line(v),
                    NativeLine::Text(t) => mapper.on_text(t),
                    NativeLine::Eof => break,
                }
            }
            mapper.end(EndReason::HarnessError {
                code: "process_exited".into(),
                message: "the harness process exited before the run ended".into(),
                retryable: true,
            });
        });
        let mut session = ClaudeSession {
            writer: process.writer(),
            process,
            shared,
            events: Some(rx),
            requests: 0,
        };
        session.control(json!({"subtype": "initialize"})).await?;
        session
            .writer
            .send(&json!({
                "type": "control_request",
                "request_id": stream::USAGE_BASE_REQUEST,
                "request": {"subtype": "get_usage"},
            }))
            .await?;
        let Input::Prompt(text) = input;
        session.user(&text, None).await?;
        Ok(Box::new(session))
    }

    async fn backfill(&self, cx: &SessionCx, emitted: &EmittedIndex) -> Result<Vec<Event>> {
        session::backfill(cx, emitted)
    }
}

struct ClaudeSession {
    process: JsonlProcess,
    writer: JsonlWriter,
    shared: Arc<Mutex<Shared>>,
    events: Option<mpsc::UnboundedReceiver<AdapterOutput>>,
    requests: u64,
}

impl ClaudeSession {
    fn shared(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner())
    }

    async fn control(&mut self, request: Value) -> Result<()> {
        self.requests += 1;
        self.writer
            .send(&json!({
                "type": "control_request",
                "request_id": format!("gremlet-{}", self.requests),
                "request": request,
            }))
            .await
    }

    async fn user(&mut self, text: &str, priority: Option<&str>) -> Result<()> {
        let mut line = json!({
            "type": "user",
            "message": {"role": "user", "content": text},
            "parent_tool_use_id": null,
        });
        if let Some(p) = priority {
            line["priority"] = json!(p);
        }
        self.writer.send(&line).await
    }
}

#[async_trait]
impl HarnessSession for ClaudeSession {
    fn events(&mut self) -> BoxStream<'static, AdapterOutput> {
        output_stream(self.events.take())
    }

    async fn deliver(&mut self, message: Message, mode: DeliverMode) -> Result<Delivery> {
        if !self.shared().turn_active {
            return Ok(Delivery::NotRunning);
        }
        match mode {
            DeliverMode::Steer => {
                self.shared().steers.push(message.text.clone());
                self.user(&message.text, Some("next")).await?;
            }
            DeliverMode::Interrupt => {
                self.shared().interrupts_with_message += 1;
                self.control(json!({"subtype": "interrupt"})).await?;
                self.user(&message.text, None).await?;
            }
        }
        Ok(Delivery::Accepted)
    }

    async fn interrupt(&mut self) -> Result<()> {
        if self.shared().turn_active {
            self.control(json!({"subtype": "interrupt"})).await?;
        }
        Ok(())
    }

    async fn compact(&mut self) -> Result<()> {
        if self.shared().turn_active {
            self.user("/compact", Some("next")).await?;
        }
        Ok(())
    }

    async fn answer_permission(
        &mut self,
        request: PermissionId,
        decision: PermissionDecision,
    ) -> Result<()> {
        let input = self
            .shared()
            .pending_inputs
            .remove(&request.0)
            .unwrap_or_else(|| json!({}));
        let response = match decision {
            PermissionDecision::Allow => json!({"behavior": "allow", "updatedInput": input}),
            PermissionDecision::Deny { message } => {
                json!({"behavior": "deny", "message": message, "interrupt": false})
            }
        };
        self.writer
            .send(&json!({
                "type": "control_response",
                "response": {"subtype": "success", "request_id": request.0, "response": response},
            }))
            .await
    }

    async fn shutdown(&mut self, grace: Duration) -> Result<()> {
        self.process.shutdown(grace).await
    }
}
