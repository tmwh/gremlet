//! The harness adapter for Codex CLI (docs/architecture.md section 3; the research is in
//! docs/research/harness-codex-cli.md and the spike results in docs/research/spike-results.md).
//!
//! One `codex app-server` process per run attempt, speaking JSON-RPC on its standard streams.
//! The run is one thread: `thread/start` (or `thread/resume` with the new working directory)
//! carries the roster as role files, the MCP servers, the lead's instructions, and the permission
//! settings; `turn/start` sends the prompt, `turn/steer` and `turn/interrupt` reach the running
//! turn, and approvals arrive as server requests. The account home is `CODEX_HOME`.

mod account;
mod launch;
mod rpc;
mod session;
mod stream;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::stream::BoxStream;
use gremlet_harness::confine::confine;
use gremlet_harness::env_target::EnvTarget;
use gremlet_harness::process::{JsonlProcess, output_stream};
use gremlet_harness::suite::Models;
use gremlet_harness::{
    AccountHome, AccountStatus, AdapterOutput, AlwaysTextAfterCompaction, Bundle, Capabilities,
    CompactionSupport, CompactionThreshold, Credential, DeliverMode, Delivery, EmittedIndex,
    EndReason, Error, Event, HarnessAdapter, HarnessDescriptor, HarnessSession, ImportReport,
    Input, Installation, LimitReport, LoginMethod, Message, NativeFilesHide, PathTriggerDelivery,
    PermissionDecision, PermissionId, PermissionPrompts, ProcessSpec, Reasoning, Relocation,
    Result, RunCx, Sandbox, SessionCx, SessionLayout, Steer, SubagentEvents, SubagentTools,
    WorkspaceRuntime,
};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::rpc::{Incoming, Rpc};
use crate::stream::{Answer, Mapper, Shared, lock};

/// The adapter's name, which `GREMLET_CONTRACT_HARNESS` selects.
pub const NAME: &str = "codex";
/// The Codex CLI version this adapter is tested against.
pub const TESTED_VERSION: &str = "0.172.0";

const RPC_TIMEOUT: Duration = Duration::from_secs(30);
const THREAD_TIMEOUT: Duration = Duration::from_secs(120);

/// The Codex CLI adapter. `program` is the pinned binary, launched by full path, with
/// `codex-code-mode-host` and `codex-exec-server` beside it.
#[derive(Debug, Clone)]
pub struct Codex {
    program: PathBuf,
}

impl Codex {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
        }
    }

    /// The tested version in a releases directory laid out as Codex CLI's standalone installer
    /// lays it out (`<dir>/<version>-<target>/bin/codex`).
    pub fn pinned_in(releases_dir: &Path, target: &str) -> Self {
        Self::new(
            releases_dir
                .join(format!("{TESTED_VERSION}-{target}"))
                .join("bin/codex"),
        )
    }
}

/// The contract suite's target for this adapter, configured from the environment (see
/// [`EnvTarget`]). Without `GREMLET_CONTRACT_BIN` it uses the tested version from the member's
/// own standalone installation on macOS arm64, read-only and launched by full path. The lead runs
/// on gpt-6.1-terra because gpt-6-luna as the lead skipped steps of S6.
pub fn contract_target() -> EnvTarget {
    EnvTarget::new(
        NAME,
        "openai",
        Models {
            lead: "gpt-6.1-terra".into(),
            small: "gpt-6-luna".into(),
            large: "gpt-6.1-terra".into(),
            effort: Some("low".into()),
        },
        &[
            ".codex/config.toml",
            ".codex/hooks.json",
            ".codex/AGENTS.md",
            ".codex/agents",
            ".codex/rules",
            ".codex/prompts",
            ".codex/skills",
        ],
        |bin| {
            let adapter = match bin {
                Some(bin) => Codex::new(bin),
                None => Codex::pinned_in(
                    &PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                        .join(".codex/packages/standalone/releases"),
                    "aarch64-apple-darwin",
                ),
            };
            Arc::new(adapter)
        },
    )
}

#[async_trait]
impl HarnessAdapter for Codex {
    fn descriptor(&self) -> HarnessDescriptor {
        HarnessDescriptor {
            name: NAME.into(),
            tested_versions: format!("={TESTED_VERSION}"),
            capabilities: Capabilities {
                text_deltas: true,
                reasoning: Reasoning::Summaries,
                steer: Steer::InTurn,
                interrupt: true,
                subagent_events: SubagentEvents::LiveAttributed,
                subagent_model: true,
                subagent_tools: SubagentTools::FeatureGroups,
                subagent_brief: false,
                permission_prompts: PermissionPrompts::LeadAndSubagents,
                sandbox: Sandbox::OperatingSystem,
                cost_reported: false,
                limit_report: LimitReport::OnDemand,
                relocation: Relocation::Native,
                context_index_native: false,
                context_path_trigger: PathTriggerDelivery::Steer,
                native_files_hide: NativeFilesHide::Session,
                compaction: CompactionSupport {
                    reported: true,
                    on_demand: false,
                    threshold: CompactionThreshold::Tokens,
                    always_text: AlwaysTextAfterCompaction::Unverified,
                },
                native_fetch: false,
                stated_limits: vec![
                    "The lead's brief to a subagent is not readable on Codex CLI: Codex stores and sends it only encrypted (D38).".into(),
                    "Per-subagent tool limits are enforced only in part: a subagent's shell and web search can be switched off, but its file edits, MCP servers, sandbox, and approvals are those of the whole session (D39).".into(),
                    "Under a Codex permission profile, refused writes reach the model but not the event stream; they are only in the session's rollout file, so Gremlet confines runs with an operating-system sandbox instead.".into(),
                    "The cheapest model, gpt-6-luna, sometimes skips steps as the lead, such as calling a subagent or running a command after a resume; gpt-6.1-terra did not.".into(),
                ],
            },
        }
    }

    async fn probe(&self, rt: &dyn WorkspaceRuntime) -> Result<Installation> {
        let spec = ProcessSpec {
            program: self.program.clone(),
            args: vec!["--version".into()],
            env: Default::default(),
            cwd: None,
        };
        Installation::probe(rt, spec).await
    }

    /// A root of Gremlet's own, `<worker_root>/homes/codex`, whose `auth.json` and `auth.lock`
    /// are links to the standard home's: Codex writes a refreshed login through the link, and
    /// the shared lock keeps the user's own Codex and Gremlet's from refreshing at once (D70).
    /// The standard home's configuration, instructions, skills and sessions stay out of runs.
    fn login_home(&self, worker_root: &Path) -> Result<PathBuf> {
        let standard = launch::standard_home().ok_or_else(|| {
            Error::NotInstalled(format!("neither {} nor HOME is set", launch::HOME_ENV))
        })?;
        let dir = worker_root.join("homes").join(NAME);
        launch::link_login(&dir, &standard).map_err(|source| Error::Io {
            context: format!(
                "link {} to the login in {}",
                dir.display(),
                standard.display()
            ),
            source,
        })?;
        Ok(dir)
    }

    async fn account_status(&self, home: &AccountHome) -> Result<AccountStatus> {
        account::status(&self.program, home).await
    }

    fn login_command(&self, home: &AccountHome, method: LoginMethod) -> ProcessSpec {
        let mut args = vec![
            "login".to_string(),
            "-c".into(),
            "cli_auth_credentials_store=\"file\"".into(),
        ];
        if matches!(method, LoginMethod::DeviceCode { .. }) {
            args.push("--device-auth".into());
        }
        let login = launch::standard_home().unwrap_or_else(|| home.dir.clone());
        ProcessSpec {
            program: self.program.clone(),
            args,
            env: [(launch::HOME_ENV.to_string(), login.display().to_string())].into(),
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
        let mut params = launch::thread_params(cx)?;
        let home = &cx.session.account_home;
        let spec = confine(
            launch::app_server(&self.program, home),
            cx.confinement.as_deref(),
        )?;
        let (process, lines) = JsonlProcess::spawn(
            cx.session.runtime.as_ref(),
            &cx.session.workspace,
            spec,
            &cx.run_dir,
        )
        .await?;
        let (rpc, mut incoming) = Rpc::new(process.writer(), lines);
        account::initialize(&rpc).await?;
        if let Credential::ApiKey { key, .. } = &home.credential {
            rpc.call(
                "account/login/start",
                json!({"type": "apiKey", "apiKey": key.expose()}),
                RPC_TIMEOUT,
            )
            .await?;
        }
        let result = match &cx.session.harness_session_id {
            None => {
                params["serviceName"] = json!("gremlet");
                rpc.call("thread/start", params, THREAD_TIMEOUT).await?
            }
            Some(id) => {
                params["threadId"] = json!(id);
                params["excludeTurns"] = json!(true);
                rpc.ask("thread/resume", params, THREAD_TIMEOUT)
                    .await?
                    .map_err(|message| Error::ResumeRefused(format!("thread/resume: {message}")))?
            }
        };
        let lead = result["thread"]["id"]
            .as_str()
            .ok_or_else(|| Error::Protocol("thread/start returned no thread id".into()))?
            .to_string();
        let lead_model = result["model"]
            .as_str()
            .or(result["thread"]["model"].as_str())
            .unwrap_or(&cx.team.lead.model)
            .to_string();
        let shared = Arc::new(Mutex::new(Shared {
            lead: lead.clone(),
            ..Default::default()
        }));
        let (tx, rx) = mpsc::unbounded_channel();
        let restored = tx.clone();
        let mut mapper = Mapper::new(shared.clone(), tx, home.dir.clone(), Some(lead_model));
        mapper.restore = cx
            .context
            .compaction
            .restore
            .clone()
            .map(|restore| (restore, cx.team.lead.instructions.clone()));
        let responder = rpc.clone();
        let thread = lead.clone();
        tokio::spawn(async move {
            while let Some(message) = incoming.recv().await {
                match message {
                    Incoming::Request { id, method, params } => {
                        if !mapper.on_request(id.clone(), &method, &params) {
                            let _ = responder.refuse(id, "not handled by Gremlet").await;
                        }
                    }
                    Incoming::Notification { method, params } => {
                        if let Some(text) = mapper.on_notification(&method, &params) {
                            let rpc = responder.clone();
                            let turn = json!({"threadId": thread, "input": [{"type": "text", "text": text}]});
                            tokio::spawn(
                                async move { rpc.call("turn/start", turn, RPC_TIMEOUT).await },
                            );
                        }
                        if let Some(redelivery) = mapper.take_redelivery() {
                            let rpc = responder.clone();
                            let restored = restored.clone();
                            tokio::spawn(async move {
                                if rpc
                                    .call("turn/steer", redelivery.steer, RPC_TIMEOUT)
                                    .await
                                    .is_ok()
                                {
                                    let _ =
                                        restored.send(AdapterOutput::Event(redelivery.restored));
                                }
                            });
                        }
                    }
                }
            }
            mapper.end(EndReason::HarnessError {
                code: "process_exited".into(),
                message: "the app-server exited before the run ended".into(),
                retryable: true,
            });
        });
        let Input::Prompt(text) = input;
        let mut turn = json!({"threadId": lead, "input": [{"type": "text", "text": text}]});
        if let Some(effort) = &cx.team.lead.effort {
            turn["effort"] = json!(effort);
        }
        rpc.call("turn/start", turn, RPC_TIMEOUT).await?;
        Ok(Box::new(CodexSession {
            process,
            rpc,
            shared,
            events: Some(rx),
            stopped: false,
        }))
    }

    async fn backfill(&self, cx: &SessionCx, emitted: &EmittedIndex) -> Result<Vec<Event>> {
        session::backfill(cx, emitted)
    }
}

struct CodexSession {
    process: JsonlProcess,
    rpc: Rpc,
    shared: Arc<Mutex<Shared>>,
    events: Option<mpsc::UnboundedReceiver<AdapterOutput>>,
    stopped: bool,
}

impl CodexSession {
    /// The lead thread and its running turn, if one is running.
    fn running(&self) -> Option<(String, String)> {
        if self.stopped {
            return None;
        }
        let shared = lock(&self.shared);
        Some((shared.lead.clone(), shared.active_turn.clone()?))
    }
}

#[async_trait]
impl HarnessSession for CodexSession {
    fn events(&mut self) -> BoxStream<'static, AdapterOutput> {
        output_stream(self.events.take())
    }

    async fn deliver(&mut self, message: Message, mode: DeliverMode) -> Result<Delivery> {
        let Some((lead, turn)) = self.running() else {
            return Ok(Delivery::NotRunning);
        };
        if mode == DeliverMode::Interrupt {
            lock(&self.shared).after_interrupt = Some(message.text);
            self.rpc
                .call(
                    "turn/interrupt",
                    json!({"threadId": lead, "turnId": turn}),
                    RPC_TIMEOUT,
                )
                .await?;
            return Ok(Delivery::Accepted);
        }
        lock(&self.shared).steers.push(message.text.clone());
        let steer = json!({
            "threadId": lead,
            "expectedTurnId": turn,
            "input": [{"type": "text", "text": message.text}],
        });
        match self.rpc.call("turn/steer", steer, RPC_TIMEOUT).await {
            Ok(_) => Ok(Delivery::Accepted),
            Err(Error::Protocol(_)) if self.running().is_none() => {
                lock(&self.shared).steers.retain(|s| s != &message.text);
                Ok(Delivery::NotRunning)
            }
            Err(e) => Err(e),
        }
    }

    async fn interrupt(&mut self) -> Result<()> {
        if let Some((lead, turn)) = self.running() {
            self.rpc
                .call(
                    "turn/interrupt",
                    json!({"threadId": lead, "turnId": turn}),
                    RPC_TIMEOUT,
                )
                .await?;
        }
        Ok(())
    }

    /// Refused: `thread/compact/start` ends the running turn as interrupted (spike S14), which
    /// would end the run. Codex compacts at the team's threshold instead.
    async fn compact(&mut self) -> Result<()> {
        Err(Error::Invalid(
            "Codex compacts only at its threshold: an on-demand compaction ends the running turn"
                .into(),
        ))
    }

    async fn answer_permission(
        &mut self,
        request: PermissionId,
        decision: PermissionDecision,
    ) -> Result<()> {
        let (id, answer) = lock(&self.shared)
            .permissions
            .remove(&request.0)
            .ok_or_else(|| {
                Error::Invalid(format!("no pending permission request {}", request.0))
            })?;
        if self.stopped {
            return Ok(());
        }
        let allow = matches!(decision, PermissionDecision::Allow);
        let result = match answer {
            Answer::Decision => json!({"decision": if allow { "accept" } else { "decline" }}),
            Answer::Permissions => {
                json!({"permissions": if allow { json!({}) } else { Value::Null }})
            }
            Answer::Elicitation => {
                json!({"action": if allow { "accept" } else { "decline" }, "content": {}})
            }
            Answer::Legacy => json!({"decision": if allow { "approved" } else { "denied" }}),
        };
        self.rpc.respond(id, result).await
    }

    async fn shutdown(&mut self, grace: Duration) -> Result<()> {
        self.stopped = true;
        self.process.shutdown(grace).await
    }
}
