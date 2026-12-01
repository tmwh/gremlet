use std::path::{Path, PathBuf};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::stream::BoxStream;
use serde::{Deserialize, Serialize};

use crate::account::{AccountHome, AccountStatus, LoginMethod};
use crate::capabilities::HarnessDescriptor;
use crate::error::Error;
use crate::error::Result;
use crate::event::{AdapterOutput, Event, PermissionDecision, PermissionId};
use crate::run::{DeliverMode, Delivery, Input, Message, RunCx};
use crate::runtime::{ProcessSpec, WorkspaceRuntime, WorkspaceSpec};
use crate::session::{Bundle, EmittedIndex, ImportReport, SessionCx, SessionLayout};

/// One implementation per harness. Stateless; all state is in the arguments.
#[async_trait]
pub trait HarnessAdapter: Send + Sync {
    /// Name, the version range this adapter is tested against, and capability flags (section 3.4).
    fn descriptor(&self) -> HarnessDescriptor;

    /// Find the harness binary and report its version.
    async fn probe(&self, rt: &dyn WorkspaceRuntime) -> Result<Installation>;

    /// The config root this harness's runs, account status and sign-in use on this worker
    /// (D70): the harness's standard location for the worker's user, where the user's own login
    /// is, or a root of Gremlet's own under `worker_root` that refers to the login there. Makes a
    /// root of Gremlet's own ready; writes nothing at the standard location. By default a root of
    /// Gremlet's own that refers to nothing, `<worker_root>/homes/<name>`.
    fn login_home(&self, worker_root: &Path) -> Result<PathBuf> {
        let dir = worker_root.join("homes").join(self.descriptor().name);
        crate::account::private_dir(&dir).map_err(|source| Error::Io {
            context: format!("create {}", dir.display()),
            source,
        })?;
        Ok(dir)
    }

    /// Whether the worker's own login can serve a run in a container (section 7.3). When it
    /// cannot, a worker in containers refuses a run that would use the login, before anything is
    /// prepared, and a container is never given the login's targets for this harness.
    fn login_in_container(&self) -> bool {
        true
    }

    /// The files directly in the login home that hold the login itself, by name: a container hides
    /// them from a run that does not use the login (D70). None by default.
    fn login_files(&self) -> &'static [&'static str] {
        &[]
    }

    /// Is this account home signed in, as whom, on what plan, with what limit state?
    /// Must not read or return credential material.
    async fn account_status(&self, home: &AccountHome) -> Result<AccountStatus>;

    /// The command a member runs in the sign-in terminal for this account home.
    fn login_command(&self, home: &AccountHome, method: LoginMethod) -> ProcessSpec;

    /// Which files under the account home and the run's directories make up this session:
    /// the bundle that is synced, and which of them are line-delimited and append-only.
    /// Resolved to concrete files: Codex CLI and oh-my-pi need a directory scan (one file per subagent).
    fn session_layout(&self, cx: &SessionCx) -> Result<SessionLayout>;

    /// Place a restored bundle (its files and manifest, which carries the Origin) so that the
    /// harness can resume it at cx.workspace_root, using the harness's own relocation facility.
    /// Returns the session id to resume, what was rewritten and by whom, and what was not carried.
    async fn import_session(&self, cx: &SessionCx, bundle: &Bundle) -> Result<ImportReport>;

    /// Start the harness for one run attempt: a new session if cx.harness_session_id is None,
    /// otherwise a resume. Writes roster, MCP, instruction, and permission configuration first.
    async fn start(&self, cx: &RunCx, input: Input) -> Result<Box<dyn HarnessSession>>;

    /// Read the session files and return events for records not yet emitted (section 11.1).
    async fn backfill(&self, cx: &SessionCx, emitted: &EmittedIndex) -> Result<Vec<Event>>;
}

/// One running harness process.
#[async_trait]
pub trait HarnessSession: Send {
    /// Normalized events and deltas, permission requests, and finally exactly one Ended.
    /// An owned stream, taken once: the worker reads it in one task while another task
    /// delivers messages and answers permissions on the same session.
    fn events(&mut self) -> BoxStream<'static, AdapterOutput>;

    /// Hand a message to the running session. Safe to call while the events are being read.
    /// Steer: read after the current step, turn continues. Interrupt: stop the step, then read.
    async fn deliver(&mut self, message: Message, mode: DeliverMode) -> Result<Delivery>;

    /// Stop the current step without a new message.
    async fn interrupt(&mut self) -> Result<()>;

    /// Ask the harness to compact the session's conversation now (D69). The `compaction` event
    /// and the `context.restored` that follows it arrive in the events.
    async fn compact(&mut self) -> Result<()>;

    async fn answer_permission(
        &mut self,
        request: PermissionId,
        decision: PermissionDecision,
    ) -> Result<()>;

    /// Ask the process to exit cleanly; kill the process group after the grace period.
    async fn shutdown(&mut self, grace: Duration) -> Result<()>;
}

/// A harness binary the worker can launch by full path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installation {
    pub program: PathBuf,
    pub version: String,
}

impl Installation {
    /// Runs `spec` (the harness's `--version`) in a probe workspace and takes the first word of
    /// its output that starts with a digit as the version; a word is also split at `/`, as in
    /// `omp/19.2.1`.
    pub async fn probe(rt: &dyn WorkspaceRuntime, spec: ProcessSpec) -> Result<Self> {
        let ws = rt
            .ensure(&WorkspaceSpec {
                key: "harness-probe".into(),
            })
            .await?;
        let program = spec.program.clone();
        let mut child = rt
            .spawn(&ws, spec)
            .await
            .map_err(|e| Error::NotInstalled(e.to_string()))?;
        let mut out = String::new();
        if let Some(mut stdout) = child.take_stdout() {
            tokio::io::AsyncReadExt::read_to_string(&mut stdout, &mut out)
                .await
                .map_err(|source| Error::Io {
                    context: "read the version".into(),
                    source,
                })?;
        }
        child.wait().await?;
        let version = out
            .split(|c: char| c.is_whitespace() || c == '/')
            .find(|w| w.starts_with(|c: char| c.is_ascii_digit()))
            .ok_or_else(|| Error::NotInstalled(format!("unexpected version output {out:?}")))?;
        Ok(Self {
            program,
            version: version.to_string(),
        })
    }
}
