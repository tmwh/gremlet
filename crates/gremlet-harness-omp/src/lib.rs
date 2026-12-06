//! The harness adapter for oh-my-pi (docs/architecture.md section 3; the research is in
//! docs/research/harness-oh-my-pi.md and the spike results in docs/research/spike-results.md).
//!
//! One `omp --mode rpc` process per run attempt, with JSON lines on its standard streams:
//! commands in, session events, responses, and UI requests out. A permission prompt is a UI
//! request answered with one of its options; a steer is `steer` with the interrupt mode set to
//! `wait`, so that a running tool finishes first; an interrupt is `abort`. The account home is
//! the agent directory (`PI_CODING_AGENT_DIR`), and the session lives in a directory under the
//! meta directory.
//!
//! oh-my-pi runs with `--approval-mode yolo` and Gremlet's gate extension, which asks the worker
//! about every tool call of the lead and of every subagent. The first prompt is sent only after
//! the gate has announced itself with its version; a session without it ends the run.

mod account;
mod launch;

pub use launch::KEY_VARIABLES;
mod session;
mod stream;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::stream::BoxStream;
use gremlet_harness::confine::confine;
use gremlet_harness::env_target::EnvTarget;
use gremlet_harness::process::{JsonlProcess, JsonlWriter, NativeLine, output_stream};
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
use tokio::sync::{mpsc, oneshot};

use crate::stream::{Mapper, Shared, gate_announcement, gate_status, lock};

/// The adapter's name, which `GREMLET_CONTRACT_HARNESS` selects.
pub const NAME: &str = "omp";
/// The oh-my-pi version this adapter is tested against.
pub const TESTED_VERSION: &str = "19.2.1";

const READY_TIMEOUT: Duration = Duration::from_secs(60);
/// How long after `ready` the gate may take to announce itself.
const GATE_TIMEOUT: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 20 });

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
        "openai-codex",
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
                permission_prompts: PermissionPrompts::LeadAndSubagents,
                sandbox: Sandbox::None,
                cost_reported: true,
                limit_report: LimitReport::OnDemand,
                relocation: Relocation::Native,
                context_index_native: false,
                context_path_trigger: PathTriggerDelivery::Steer,
                native_files_hide: NativeFilesHide::Session,
                compaction: CompactionSupport {
                    reported: true,
                    on_demand: true,
                    threshold: CompactionThreshold::Tokens,
                    always_text: AlwaysTextAfterCompaction::Kept,
                },
                native_fetch: true,
                stated_limits: vec![
                    "oh-my-pi is not an official client of any provider: a subscription login is used at the member's own risk, and the provider may restrict the account (D28).".into(),
                    "Every tool call, reads included, of the lead and of every subagent is asked about through Gremlet's gate extension; a run whose gate does not announce itself ends before its first prompt.".into(),
                    "Per-subagent tool limits cover built-in tools only: MCP tools, the Gremlet toolset included, are available to every subagent (D39).".into(),
                    "oh-my-pi has no sandbox of its own: a confined run relies on the operating-system confinement around the process, and on a host directory nothing confines it (N-9).".into(),
                    "Limit windows are read between runs with oh-my-pi's usage command; no event reports a limit during a run.".into(),
                    "After a crash in the middle of a tool call, the resumed session gives that call a placeholder result, and the model may run the command again.".into(),
                    "The cheapest model of the ChatGPT login, gpt-6-luna, skipped steps as the lead after a resume, such as calling a subagent or running a command; gpt-6.1-terra did not.".into(),
                ],
            },
        }
    }

    /// The login is `agent.db`, a SQLite database in write-ahead mode: its `-wal` and `-shm`
    /// files and oh-my-pi's locks sit beside it in the standard directory, which a container is
    /// not given, and on Docker Desktop the database would be shared by two kernels. So a run in a
    /// container uses the organization's key (section 7.3).
    fn login_in_container(&self) -> bool {
        false
    }

    /// A root of Gremlet's own, `<worker_root>/homes/omp`, whose `agent.db` is a link to the
    /// standard agent directory's: the login is kept there, and oh-my-pi writes a refreshed one
    /// through the link (D70). The standard directory's configuration, extensions, agents,
    /// plugins and sessions stay out of runs.
    fn login_home(&self, worker_root: &Path) -> Result<PathBuf> {
        let standard = launch::standard_home().ok_or_else(|| {
            Error::NotInstalled(format!("neither {} nor HOME is set", launch::HOME_ENV))
        })?;
        let dir = worker_root.join("homes").join(NAME);
        gremlet_harness::link_login(&dir, &standard, &launch::LOGIN_FILES).map_err(|source| {
            Error::Io {
                context: format!(
                    "link {} to the login in {}",
                    dir.display(),
                    standard.display()
                ),
                source,
            }
        })?;
        Ok(dir)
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
        mapper.restore = cx.context.compaction.restore.clone();
        mapper.threshold_tokens = cx.context.compaction.threshold_tokens.map(u64::from);
        let (ready_tx, ready_rx) = oneshot::channel::<()>();
        let Input::Prompt(prompt) = input;
        let expected_gate = gate_status(launch::credential_provider(cx));
        tokio::spawn(async move {
            let mut start = Some((ready_tx, prompt));
            let mut ready = false;
            let mut gate = false;
            let mut gate_deadline = None;
            loop {
                let line = match gate_deadline {
                    Some(deadline) if start.is_some() => {
                        match tokio::time::timeout_at(deadline, lines.recv()).await {
                            Ok(line) => line,
                            Err(_) => {
                                mapper.end(gate_missing(format!(
                                    "the Gremlet permission gate did not announce itself within {GATE_TIMEOUT:?}"
                                )));
                                start.take().map(|(tx, _)| tx.send(()));
                                break;
                            }
                        }
                    }
                    _ => lines.recv().await,
                };
                let Some(line) = line else { break };
                let frame = match line {
                    NativeLine::Json(frame) => frame,
                    NativeLine::Text(_) => continue,
                    NativeLine::Eof => break,
                };
                if start.is_some() {
                    if frame["type"] == "ready" && !ready {
                        ready = true;
                        gate_deadline = Some(tokio::time::Instant::now() + GATE_TIMEOUT);
                        mapper.configure().await;
                    } else if let Some(status) = gate_announcement(&frame) {
                        if status != expected_gate {
                            mapper.end(gate_missing(format!(
                                "the permission gate announced {status}, not {expected_gate}"
                            )));
                            start.take().map(|(tx, _)| tx.send(()));
                            break;
                        }
                        gate = true;
                    }
                    if ready && gate {
                        let (tx, prompt) = start.take().expect("checked above");
                        mapper.prompt(&prompt).await;
                        let _ = tx.send(());
                    }
                }
                mapper.on_frame(frame).await;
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

/// The end of a run whose gate did not announce itself as this adapter's version: no prompt was
/// sent, and a retry would meet the same session.
fn gate_missing(message: String) -> EndReason {
    EndReason::HarnessError {
        code: "permission_gate_missing".into(),
        message,
        retryable: false,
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

    async fn compact(&mut self) -> Result<()> {
        if self.running() {
            self.command(json!({"type": "compact"})).await?;
        }
        Ok(())
    }

    async fn answer_permission(
        &mut self,
        request: PermissionId,
        decision: PermissionDecision,
    ) -> Result<()> {
        if !lock(&self.shared).permissions.remove(&request.0) {
            return Err(Error::Invalid(format!(
                "no pending permission request {}",
                request.0
            )));
        }
        if lock(&self.shared).stopped {
            return Ok(());
        }
        let value = match decision {
            PermissionDecision::Allow => "allow".to_string(),
            PermissionDecision::Deny { message } => format!("deny:{message}"),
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

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use futures_util::StreamExt as _;
    use gremlet_harness::ContextSpec;

    use super::*;

    /// A stand-in for oh-my-pi that sends `ready`, then `announce` if given, then `after`, and
    /// keeps what it receives in `stdin.log` in its working directory until its input closes.
    async fn fake(
        dir: &Path,
        announce: Option<&str>,
        after: &[Value],
    ) -> (RunCx, Result<Box<dyn HarnessSession>>) {
        let program = dir.join("omp");
        let mut status = announce.map_or(String::new(), |text| {
            let frame = json!({"type": "extension_ui_request", "id": "s1", "method": "setStatus", "statusKey": "gremlet-gate", "statusText": text});
            format!("echo '{frame}'\n")
        });
        for frame in after {
            status.push_str(&format!("sleep 0.2\necho '{frame}'\n"));
        }
        std::fs::write(
            &program,
            format!("#!/bin/sh\necho '{{\"type\":\"ready\"}}'\n{status}cat > stdin.log\n"),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut cx = launch::tests::cx(dir, None, ContextSpec::default());
        cx.mcp_servers.clear();
        std::fs::create_dir_all(&cx.session.workspace_root).unwrap();
        let session = Omp::new(program)
            .start(&cx, Input::Prompt("S-gate. Reply OK.".into()))
            .await;
        (cx, session)
    }

    async fn end_of(session: &mut Box<dyn HarnessSession>) -> EndReason {
        let mut events = session.events();
        loop {
            match events.next().await.expect("an Ended") {
                AdapterOutput::Ended(end) => return end.reason,
                _ => continue,
            }
        }
    }

    fn sent(cx: &RunCx) -> String {
        std::fs::read_to_string(cx.session.workspace_root.join("stdin.log")).unwrap_or_default()
    }

    #[tokio::test]
    async fn a_session_whose_gate_never_announces_itself_ends_without_a_prompt() {
        let dir = tempfile::tempdir().unwrap();
        let (cx, session) = fake(dir.path(), None, &[]).await;
        let mut session = session.unwrap();
        let reason = end_of(&mut session).await;
        assert!(
            matches!(&reason, EndReason::HarnessError { code, retryable: false, .. } if code == "permission_gate_missing"),
            "{reason:?}"
        );
        session.shutdown(Duration::ZERO).await.unwrap();
        assert!(!sent(&cx).contains("S-gate"), "{}", sent(&cx));
    }

    /// A gate file of version 1, which does not refuse a provider switch, fails the handshake;
    /// so does a gate announcing another provider than the run's credential's.
    #[tokio::test]
    async fn a_gate_of_another_version_or_provider_ends_the_run_without_a_prompt() {
        for announced in [r#"{"gate":1}"#, r#"{"gate":2,"provider":"xai-oauth"}"#] {
            let dir = tempfile::tempdir().unwrap();
            let (cx, session) = fake(dir.path(), Some(announced), &[]).await;
            let mut session = session.unwrap();
            let reason = end_of(&mut session).await;
            assert!(
                matches!(&reason, EndReason::HarnessError { code, .. } if code == "permission_gate_missing"),
                "{announced}: {reason:?}"
            );
            session.shutdown(Duration::ZERO).await.unwrap();
            assert!(!sent(&cx).contains("S-gate"), "{}", sent(&cx));
        }
    }

    /// oh-my-pi moved to a model of another provider than the run's credential's: the gate
    /// reports its refusal and the run ends, not to be retried on the same session.
    #[tokio::test]
    async fn a_refused_provider_switch_ends_the_run() {
        let dir = tempfile::tempdir().unwrap();
        let refusal = json!({
            "type": "extension_ui_request", "id": "s2", "method": "setStatus",
            "statusKey": stream::GATE_REFUSAL_KEY,
            "statusText": json!({"provider": "xai-oauth", "model": "xai-oauth/grok-4.7", "expected": "openai-codex"}).to_string(),
        });
        let (_cx, session) = fake(
            dir.path(),
            Some(&stream::gate_status("openai-codex")),
            &[refusal],
        )
        .await;
        let mut session = session.unwrap();
        let reason = end_of(&mut session).await;
        assert!(
            matches!(&reason, EndReason::HarnessError { code, retryable: false, .. } if code == "provider_switch_refused"),
            "{reason:?}"
        );
        session.shutdown(Duration::ZERO).await.unwrap();
    }

    #[tokio::test]
    async fn the_prompt_follows_the_gate_announcement() {
        let dir = tempfile::tempdir().unwrap();
        let (cx, session) = fake(dir.path(), Some(&stream::gate_status("openai-codex")), &[]).await;
        let mut session = session.unwrap();
        for _ in 0..50 {
            if sent(&cx).contains("S-gate") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        session.shutdown(Duration::ZERO).await.unwrap();
        let sent = sent(&cx);
        let prompt = sent.find("S-gate").expect("the prompt was sent");
        assert!(
            sent[..prompt].contains("set_subagent_subscription"),
            "{sent}"
        );
    }

    #[test]
    fn the_login_does_not_serve_a_run_in_a_container() {
        assert!(!Omp::new(PathBuf::from("omp")).login_in_container());
    }
}
