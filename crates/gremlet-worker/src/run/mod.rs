//! The run supervisor (sections 2.3, 4.4 to 4.6, 5.7, 5.8, and 9.3): it takes run attempts from
//! the platform, prepares their workspace, drives the harness through its adapter, spools every
//! durable event until the platform acknowledges it, delivers steers and interrupts, runs
//! background commands outside the harness's process group, and serves the injected toolset on
//! one Unix socket per workspace.
//!
//! The supervisor does not own the connection. Whoever holds it ([`Worker`](crate::Worker), or a
//! test standing in for the platform) tells it when a connection is welcomed and lost, hands it
//! the platform's run frames, and forwards the frames it produces:
//!
//! - [`Supervisor::resumes`] is what `Hello.runs` lists;
//! - [`Supervisor::connected`] takes the `Welcome`, reconciles the attempts the worker still has,
//!   and returns the channel of frames to send on that connection;
//! - [`Supervisor::handle`] applies one platform frame;
//! - [`Supervisor::disconnected`] says the connection is gone. Runs go on; events accumulate in
//!   the spool and are sent again from the platform's resume point after the next `Welcome`.

mod changes;
pub mod checkpoint;
mod commands;
mod convert;
mod drive;
mod git;
mod permissions;
mod repo_read;
mod spool;
pub mod sync;
mod toolset;
pub mod web_fetch;
mod workspace;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use base64::Engine as _;
use futures_util::StreamExt as _;
use gremlet_harness::confine::Confinement;
use gremlet_harness::{
    AccountHome, AdapterOutput, AgentRef, Credential, DeliverMode, Delivery, Delta, EmittedIndex,
    EndReason, EndReport, EventKind, HarnessAdapter, HarnessSession, Input, InputSource,
    IsolationLevel, McpServer, Message, PermissionDecision, PermissionId, ProcessSpec,
    RESUME_REFUSED, RunCx, Secret, SessionCx, WorkspaceHandle, WorkspaceRuntime, host::HostRuntime,
};
use gremlet_proto::v1::{self, platform_frame, worker_frame};
use prost::Message as _;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio::sync::{Notify, mpsc, oneshot, watch};
use tokio_util::sync::CancellationToken;

pub(crate) use toolset::socket_path as toolset_socket;
pub use toolset::{git_credential_helper, mcp_shim};
pub use workspace::{
    PlainWorktrees, PrepareError, ReaderWorkspace, RegisteredCheckout, WorkspacePreparer,
    WorkspaceReport, register_checkout, registered_checkouts, unregister_checkout,
};

use crate::container::{CodexSandbox, ContainerConfig, ContainerConfinement, ContainerRuntime};
use crate::sandbox::Seatbelt;
use checkpoint::{AutoCheckpoint, Checkpointer};
use commands::Commands;
use spool::Spool;
use sync::{LiveSync, SessionRemote, Target};
use web_fetch::{WebFetch, WebFetchSettings};

/// The adapter contract version this worker implements (section 4.3, rule 4). An `Assign` that
/// names another major version is rejected.
pub const ADAPTER_CONTRACT: &str = "1";

const DEFAULT_WINDOW_EVENTS: usize = 1024;
const DEFAULT_WINDOW_BYTES: usize = 4 * 1024 * 1024;
const DEFAULT_SPOOL_CAP: u64 = 1024 * 1024 * 1024;
const BATCH_EVENTS: usize = 256;
const BATCH_BYTES: usize = 1024 * 1024;
/// How long sent events may wait for an acknowledgement before they are sent again: a batch the
/// platform could not store is left unacknowledged (section 4.5).
const RESEND_AFTER: Duration = Duration::from_secs(5);
const SHUTDOWN_GRACE: Duration = Duration::from_secs(5);
const APPLIED_KEPT: usize = 10_000;
const LINK_CAPACITY: usize = 256;
/// The free disk a host worker keeps: below it, new workspaces are refused (section 7.4).
const MIN_FREE_BYTES: u64 = 1 << 30;
/// Present in the worker's root while the platform last said the worker is shared.
pub(crate) const SHARED_FILE: &str = "shared";
/// A read-access team's scratch path, in the workspace's directory under `meta/` (section 7.7).
const READER_SCRATCH: &str = "tmp";
/// Automatic checkpoints during a run are at most this frequent (section 6.5).
const CHECKPOINT_INTERVAL: Duration = Duration::from_secs(30);

/// What the supervisor is made of. [`SupervisorConfig::host`] is the worker's default: plain
/// directories on this machine with git worktrees, and no adapters until they are added.
pub struct SupervisorConfig {
    /// The worker's root (section 7.2): `ws/`, `meta/`, `repos/`, `homes/`, `spool/`, and
    /// the toolset sockets live under it.
    pub root: PathBuf,
    /// Where workspaces live and processes start.
    pub runtime: Arc<dyn WorkspaceRuntime>,
    /// Makes the workspace of an issue (the seam for the workspace policy, W1).
    pub preparer: Arc<dyn WorkspacePreparer>,
    /// One adapter per harness name, as `TeamSnapshot.harness` names it.
    pub adapters: BTreeMap<String, Arc<dyn HarnessAdapter>>,
    /// The program that serves the toolset to a harness over stdio: the `gremlet` binary, run
    /// as `gremlet mcp-shim <socket> --server gremlet`.
    pub shim_program: PathBuf,
    /// Where sessions and workspace checkpoints are stored (section 6). Without it the worker
    /// keeps sessions only on this machine.
    pub sessions: Option<Arc<dyn SessionRemote>>,
    /// The shortest wait between automatic workspace checkpoints during a run (section 6.5).
    pub checkpoint_interval: Duration,
    /// The confinement from outside a harness's runs get, by harness name: in a container with
    /// Codex's own sandbox off, the container confines Codex (section 3.8).
    pub confinements: BTreeMap<String, Arc<dyn Confinement>>,
    /// The worker's `web_fetch`, for teams whose harness has no fetch of its own (section 9.8).
    pub web_fetch: Arc<WebFetch>,
}

impl SupervisorConfig {
    /// Workspaces under `root/ws` on this machine, processes with `base_env` and nothing else
    /// (section 7.6), git worktrees from mirrors under `root/repos`.
    pub fn host(
        root: impl Into<PathBuf>,
        shim_program: impl Into<PathBuf>,
        base_env: BTreeMap<String, String>,
    ) -> Self {
        let root = root.into();
        Self {
            runtime: Arc::new(HostRuntime::new(&root, base_env)),
            preparer: Arc::new(PlainWorktrees::new(&root).with_min_free_bytes(MIN_FREE_BYTES)),
            adapters: BTreeMap::new(),
            shim_program: shim_program.into(),
            sessions: None,
            checkpoint_interval: CHECKPOINT_INTERVAL,
            confinements: BTreeMap::new(),
            web_fetch: Arc::new(WebFetch::new(WebFetchSettings::default())),
            root,
        }
    }

    /// Workspaces under `root/ws` as with [`SupervisorConfig::host`], every process in a
    /// container of its own (section 7.3). With [`CodexSandbox::Container`], Codex runs with
    /// its own sandbox off and the container confines it.
    pub fn container(
        root: impl Into<PathBuf>,
        shim_program: impl Into<PathBuf>,
        container: ContainerConfig,
    ) -> Self {
        let root = root.into();
        let shim_program = shim_program.into();
        let mut confinements: BTreeMap<String, Arc<dyn Confinement>> = BTreeMap::new();
        if container.codex_sandbox == CodexSandbox::Container {
            confinements.insert("codex".to_owned(), Arc::new(ContainerConfinement));
        }
        Self {
            runtime: Arc::new(ContainerRuntime::new(&root, &shim_program, container)),
            confinements,
            ..Self::host(root, shim_program, BTreeMap::new())
        }
    }

    /// Sync sessions to, and store checkpoints on, `remote`.
    #[must_use]
    pub fn with_sessions(mut self, remote: Arc<dyn SessionRemote>) -> Self {
        self.sessions = Some(remote);
        self
    }

    /// Wait at least `interval` between automatic checkpoints during a run.
    #[must_use]
    pub fn with_checkpoint_interval(mut self, interval: Duration) -> Self {
        self.checkpoint_interval = interval;
        self
    }

    /// Fetch web pages for `web_fetch` with `settings`.
    #[must_use]
    pub fn with_web_fetch(mut self, settings: WebFetchSettings) -> Self {
        self.web_fetch = Arc::new(WebFetch::new(settings));
        self
    }

    /// Drive harness `name` with `adapter`.
    #[must_use]
    pub fn with_adapter(
        mut self,
        name: impl Into<String>,
        adapter: Arc<dyn HarnessAdapter>,
    ) -> Self {
        self.adapters.insert(name.into(), adapter);
        self
    }
}

/// Why the supervisor could not start.
#[derive(Debug, thiserror::Error)]
#[error("{context}: {source}")]
pub struct SupervisorError {
    context: String,
    #[source]
    source: std::io::Error,
}

fn io_context(context: impl Into<String>) -> impl FnOnce(std::io::Error) -> SupervisorError {
    let context = context.into();
    move |source| SupervisorError { context, source }
}

/// The run supervisor. Cheap to clone; every clone is the same supervisor.
#[derive(Clone)]
pub struct Supervisor {
    inner: Arc<Inner>,
}

type Key = (String, u32);

struct Inner {
    config: SupervisorConfig,
    state: Mutex<State>,
    link: watch::Sender<Option<Link>>,
    commands: Commands,
    idle: Notify,
}

#[derive(Clone)]
struct Link {
    epoch: u64,
    tx: mpsc::Sender<worker_frame::Frame>,
    window_events: usize,
    window_bytes: usize,
}

struct State {
    attempts: HashMap<Key, Arc<Attempt>>,
    workspaces: HashMap<String, Arc<toolset::Workspace>>,
    /// Credential requests of git's helper waiting for the platform, by request id.
    git_credentials: HashMap<String, oneshot::Sender<v1::GitCredential>>,
    applied: Applied,
    signals: Vec<v1::Signal>,
    epoch: u64,
    accepting: bool,
    /// The last Welcome said this worker is shared, remembered across restarts in
    /// [`SHARED_FILE`] (section 7.2). Until a Welcome says so, the worker is personal.
    shared: bool,
    /// The OS sandbox of each workspace whose runs share a reader copy: background commands
    /// started in it run under it too.
    confined: HashMap<String, Arc<dyn Confinement>>,
    /// The prefetch commands being fetched now, by command id.
    prefetching: HashSet<String>,
}

/// Where an attempt is, persisted next to its spool.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Record {
    run_id: String,
    attempt: u32,
    issue_id: String,
    workspace_id: String,
    phase: i32,
    /// The protobuf `EndReport`, base64, once the attempt ended.
    end: Option<String>,
}

impl Record {
    fn phase(&self) -> v1::RunPhase {
        v1::RunPhase::try_from(self.phase).unwrap_or(v1::RunPhase::Unspecified)
    }

    fn ended(&self) -> bool {
        self.phase() == v1::RunPhase::Ended
    }

    fn end_report(&self) -> Option<v1::EndReport> {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(self.end.as_deref()?)
            .ok()?;
        v1::EndReport::decode(bytes.as_slice()).ok()
    }
}

/// How far the attempt's events went on the current connection.
#[derive(Default)]
struct Flow {
    /// The connection this flow belongs to; events are sent only on it.
    epoch: u64,
    /// Whether the platform said where to resume on this connection.
    resumed: bool,
    /// The highest sequence number sent on it.
    sent: u64,
    /// The phase last reported on it, and whether the end was among them.
    reported: Option<i32>,
    /// The acknowledged mark, and since when the events sent past it have waited for more.
    waiting: Option<(u64, Instant)>,
}

enum Control {
    Deliver {
        text: String,
        mode: DeliverMode,
        comment_id: String,
    },
    Permission {
        id: String,
        decision: PermissionDecision,
    },
    Shutdown {
        grace: Duration,
    },
}

/// A prompt waiting for the platform, and what its decision records of it: `tool`, `agent`,
/// and `target`.
struct PendingPermission {
    request: v1::PermissionRequest,
    asked: Map<String, Value>,
}

struct Attempt {
    key: Key,
    dir: PathBuf,
    spool: Mutex<Spool>,
    record: Mutex<Record>,
    flow: Mutex<Flow>,
    wake: Notify,
    space: Notify,
    spool_cap: u64,
    control: Mutex<Option<mpsc::UnboundedSender<Control>>>,
    cancelled: CancellationToken,
    /// Set when the platform fenced the attempt: its events are dropped and nothing is reported.
    discarded: Mutex<bool>,
    gone: CancellationToken,
    toolset: Vec<String>,
    tool_definitions: Vec<v1::ToolDefinition>,
    tool_calls: Mutex<HashMap<String, (v1::ToolCall, oneshot::Sender<v1::ToolResult>)>>,
    /// Prompts waiting for the platform: the request and what the decision will record of it.
    permissions: Mutex<HashMap<String, PendingPermission>>,
    /// Steers and interrupts delivered and not yet acknowledged, oldest first: text and comment id.
    delivered: Mutex<VecDeque<(String, String, DeliverMode)>>,
    /// The compiled context the assignment carried, which `rule_read` answers from.
    context: Option<Arc<gremlet_core::context::Bundle>>,
    /// The environment the attempt's processes get beside the harness's own, for background
    /// commands as well as the harness: git's credential helper and commit identity (sections
    /// 14.2 and 14.3) and the assignment's secrets (section 7.6).
    process_env: Mutex<BTreeMap<String, String>>,
    /// Secret values the attempt's events must not carry, each with the text that replaces it
    /// (section 10.5 rule 5).
    secrets: Mutex<Vec<(String, String)>>,
    /// The end of each streaming item's text held back because it is the start of a secret
    /// value, by agent and item, in the piece it came with.
    held: Mutex<HashMap<(String, String), Delta>>,
    /// The worker answers `web_fetch`: the attempt's harness has no fetch of its own.
    web_fetch: bool,
    /// The repositories the repository tools read for a team without a checkout (section 20.8).
    readable: Vec<v1::RepositorySpec>,
}

/// The shortest secret value scrubbed from events. The platform accepts no shorter value; one
/// stored before that rule is passed to the run but not scrubbed.
const SCRUB_MIN_BYTES: usize = gremlet_core::model::SECRET_MIN_BYTES;

/// `text` with every occurrence of each secret value replaced by its label.
fn clean(text: &str, secrets: &[(String, String)]) -> String {
    secrets
        .iter()
        .fold(text.to_owned(), |text, (secret, label)| {
            text.replace(secret.as_str(), label)
        })
}

/// Scrub the next piece of an item that is still streaming, after `held`, what its last piece
/// held back. Returns what may go out now and what to hold back: the longest end that is the
/// start of a secret value, which the next piece may complete. Text that cannot be the start of
/// a secret is never held, and what is held goes out once a later piece shows it is not a secret,
/// or when the item or the run ends.
fn scrub_piece(held: &str, piece: &str, secrets: &[(String, String)]) -> (String, String) {
    let mut text = clean(&format!("{held}{piece}"), secrets);
    let keep = secrets
        .iter()
        .filter_map(|(secret, _)| {
            (1..secret.len())
                .rev()
                .find(|&n| secret.is_char_boundary(n) && text.ends_with(&secret[..n]))
        })
        .max()
        .unwrap_or(0);
    let held = text.split_off(text.len() - keep);
    (text, held)
}

/// Replace every occurrence of each secret value in every string of `value`, keys included.
fn scrub(value: &mut Value, secrets: &[(String, String)]) {
    match value {
        Value::String(text) => *text = clean(text, secrets),
        Value::Array(items) => items.iter_mut().for_each(|item| scrub(item, secrets)),
        Value::Object(map) => {
            *map = std::mem::take(map)
                .into_iter()
                .map(|(key, mut item)| {
                    scrub(&mut item, secrets);
                    (clean(&key, secrets), item)
                })
                .collect();
        }
        _ => {}
    }
}

/// The key of the MCP server the worker creates for a run's injected toolset, reserved for it.
pub(crate) const TOOLSET_SERVER: &str = "gremlet";

/// Remember across restarts whether the platform said the worker is shared.
fn remember_shared(root: &std::path::Path, shared: bool) -> std::io::Result<()> {
    let path = root.join(SHARED_FILE);
    if shared {
        return std::fs::write(path, b"");
    }
    match std::fs::remove_file(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Attempt {
    fn key_of(run_id: &str, attempt: u32) -> Key {
        (run_id.to_owned(), attempt)
    }

    fn save_record(&self) {
        let record = lock(&self.record).clone();
        let path = self.dir.join("attempt.json");
        let temporary = self.dir.join("attempt.json.tmp");
        let written = serde_json::to_vec_pretty(&record)
            .map_err(std::io::Error::other)
            .and_then(|bytes| std::fs::write(&temporary, bytes))
            .and_then(|()| std::fs::rename(&temporary, &path));
        if let Err(error) = written {
            tracing::warn!(%error, path = %path.display(), "could not save the attempt");
        }
    }

    fn set_phase(&self, phase: v1::RunPhase, end: Option<&v1::EndReport>) {
        {
            let mut record = lock(&self.record);
            if record.ended() {
                return;
            }
            record.phase = phase.into();
            if let Some(end) = end {
                record.end =
                    Some(base64::engine::general_purpose::STANDARD.encode(end.encode_to_vec()));
            }
        }
        self.save_record();
        self.wake.notify_one();
    }

    /// `value` with the attempt's secret values replaced, for what reaches the platform without
    /// passing the spool.
    fn scrubbed(&self, value: &Value) -> Value {
        let mut value = value.clone();
        scrub(&mut value, &lock(&self.secrets));
        value
    }

    /// The part of a streaming piece that may go out now, scrubbed; see [`scrub_piece`].
    fn scrub_delta(&self, mut delta: Delta) -> Option<Delta> {
        let secrets = lock(&self.secrets);
        let key = (
            convert::agent_id(&delta.agent),
            delta.item_id.clone().unwrap_or_default(),
        );
        let mut held = lock(&self.held);
        let before = held.remove(&key).map(|held| held.text).unwrap_or_default();
        if secrets.is_empty() && before.is_empty() {
            return Some(delta);
        }
        let (now, hold) = scrub_piece(&before, &delta.text, &secrets);
        if !hold.is_empty() {
            held.insert(
                key,
                Delta {
                    text: hold,
                    ..delta.clone()
                },
            );
        }
        delta.text = now;
        (!delta.text.is_empty()).then_some(delta)
    }

    /// What an item held back, once the item is complete.
    fn release(&self, agent: &str, item: &str) -> Option<Delta> {
        lock(&self.held).remove(&(agent.to_owned(), item.to_owned()))
    }

    /// Everything still held back, when the run ends.
    fn release_all(&self) -> Vec<Delta> {
        lock(&self.held).drain().map(|(_, delta)| delta).collect()
    }

    /// Keep a secret value out of the attempt's events from now on: each occurrence becomes
    /// `[secret NAME]`. A value shorter than [`SCRUB_MIN_BYTES`] would rewrite ordinary text, so
    /// it is not scrubbed.
    fn keep_secret(&self, name: &str, value: &str) {
        if value.len() < SCRUB_MIN_BYTES {
            return;
        }
        let mut secrets = lock(&self.secrets);
        if secrets.iter().any(|(known, _)| known == value) {
            return;
        }
        secrets.push((value.to_owned(), format!("[secret {name}]")));
        secrets.sort_by_key(|(value, _)| std::cmp::Reverse(value.len()));
    }

    /// Number and spool one event. Waits while the spool is at its cap, which stops the reading of
    /// the harness's output and so, through the pipe, the harness (section 4.5).
    async fn push(
        &self,
        kind: &str,
        agent_id: &str,
        item_id: &str,
        backfilled: bool,
        payload: &Value,
    ) -> bool {
        loop {
            let space = self.space.notified();
            if lock(&self.spool).bytes() < self.spool_cap || self.gone.is_cancelled() {
                break;
            }
            tokio::select! {
                () = space => {}
                () = self.gone.cancelled() => {}
            }
        }
        let payload_json = {
            let secrets = lock(&self.secrets);
            if secrets.is_empty() {
                serde_json::to_vec(payload)
            } else {
                let mut payload = payload.clone();
                scrub(&mut payload, &secrets);
                serde_json::to_vec(&payload)
            }
        }
        .unwrap_or_default();
        let event = {
            let mut spool = lock(&self.spool);
            let event = v1::Event {
                seq: spool.last_seq() + 1,
                agent_id: agent_id.to_owned(),
                kind: kind.to_owned(),
                item_id: item_id.to_owned(),
                occurred_at: Some(SystemTime::now().into()),
                payload_json,
                backfilled,
            };
            if let Err(error) = spool.append(std::slice::from_ref(&event)) {
                tracing::error!(%error, "could not write to the spool");
                return false;
            }
            event
        };
        drop(event);
        self.wake.notify_one();
        true
    }

    async fn notice(&self, code: &str, text: &str) {
        let payload = json!({"level": "info", "code": code, "text": text});
        self.push("notice", "lead", "", false, &payload).await;
    }

    fn send_control(&self, control: Control) -> bool {
        lock(&self.control)
            .as_ref()
            .is_some_and(|tx| tx.send(control).is_ok())
    }
}

/// The ids of commands already applied, so that a command delivered twice is applied once
/// (section 4.5). Persisted, the last [`APPLIED_KEPT`] of them.
struct Applied {
    path: PathBuf,
    order: VecDeque<String>,
    set: HashSet<String>,
}

impl Applied {
    fn load(path: PathBuf) -> Self {
        let order: VecDeque<String> = std::fs::read_to_string(&path)
            .unwrap_or_default()
            .lines()
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect();
        let set = order.iter().cloned().collect();
        Self { path, order, set }
    }

    fn contains(&self, id: &str) -> bool {
        self.set.contains(id)
    }

    fn insert(&mut self, id: &str) {
        if !self.set.insert(id.to_owned()) {
            return;
        }
        self.order.push_back(id.to_owned());
        while self.order.len() > APPLIED_KEPT {
            if let Some(old) = self.order.pop_front() {
                self.set.remove(&old);
            }
        }
        let mut text = self.order.iter().cloned().collect::<Vec<_>>().join("\n");
        text.push('\n');
        if let Err(error) = std::fs::write(&self.path, text) {
            tracing::warn!(%error, "could not record an applied command");
        }
    }
}

impl Supervisor {
    /// Start the supervisor and recover what an earlier process left: attempts whose events are
    /// still in the spool are reported again, ended, once the platform says where to resume, and
    /// background commands that were running are reported lost (section 5.8). Call it inside a
    /// Tokio runtime: the supervisor's tasks run on it.
    pub fn new(config: SupervisorConfig) -> Result<Self, SupervisorError> {
        let root = config.root.clone();
        for dir in ["spool", "meta", "accounts", "t"] {
            std::fs::create_dir_all(root.join(dir))
                .map_err(io_context(format!("create {}", root.join(dir).display())))?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(root.join("t"), std::fs::Permissions::from_mode(0o700))
                .map_err(io_context("protect the toolset socket directory"))?;
        }
        let signals_path = root.join("signals.json");
        let mut signals: Vec<v1::Signal> = std::fs::read(&signals_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Vec<String>>(&bytes).ok())
            .unwrap_or_default()
            .iter()
            .filter_map(|text| base64::engine::general_purpose::STANDARD.decode(text).ok())
            .filter_map(|bytes| v1::Signal::decode(bytes.as_slice()).ok())
            .collect();
        let (commands, lost) = Commands::load(root.join("commands.json"));
        signals.extend(lost);
        let mut attempts = HashMap::new();
        let entries =
            std::fs::read_dir(root.join("spool")).map_err(io_context("read the spool"))?;
        for entry in entries.filter_map(Result::ok) {
            let dir = entry.path();
            let Some(record) = std::fs::read(dir.join("attempt.json"))
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Record>(&bytes).ok())
            else {
                continue;
            };
            // A restart asks what the last process left while that process, or another one on
            // the same root, may still be cleaning up: an attempt whose directory is gone by the
            // time it is opened has nothing left to recover, and must not stop the worker from
            // starting.
            let spool = match Spool::open(&dir) {
                Ok(spool) => spool,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => {
                    return Err(io_context(format!("open the spool in {}", dir.display()))(
                        error,
                    ));
                }
            };
            let attempt = Arc::new(Attempt {
                key: Attempt::key_of(&record.run_id, record.attempt),
                dir,
                spool: Mutex::new(spool),
                record: Mutex::new(record),
                flow: Mutex::new(Flow::default()),
                wake: Notify::new(),
                space: Notify::new(),
                spool_cap: DEFAULT_SPOOL_CAP,
                control: Mutex::new(None),
                cancelled: CancellationToken::new(),
                discarded: Mutex::new(false),
                gone: CancellationToken::new(),
                toolset: Vec::new(),
                tool_definitions: Vec::new(),
                tool_calls: Mutex::new(HashMap::new()),
                permissions: Mutex::new(HashMap::new()),
                delivered: Mutex::new(VecDeque::new()),
                context: None,
                process_env: Mutex::new(BTreeMap::new()),
                secrets: Mutex::new(Vec::new()),
                held: Mutex::new(HashMap::new()),
                web_fetch: false,
                readable: Vec::new(),
            });
            attempt.set_phase(
                v1::RunPhase::Ended,
                Some(&convert::worker_error(
                    "worker_restarted",
                    "the worker restarted during the run, and the harness process went with it",
                    true,
                )),
            );
            attempts.insert(attempt.key.clone(), attempt);
        }
        let inner = Arc::new(Inner {
            state: Mutex::new(State {
                attempts,
                workspaces: HashMap::new(),
                git_credentials: HashMap::new(),
                applied: Applied::load(root.join("applied-commands")),
                signals,
                epoch: 0,
                accepting: true,
                shared: root.join(SHARED_FILE).exists(),
                confined: HashMap::new(),
                prefetching: HashSet::new(),
            }),
            link: watch::Sender::new(None),
            commands,
            idle: Notify::new(),
            config,
        });
        inner.save_signals();
        let recovered: Vec<Arc<Attempt>> = lock(&inner.state).attempts.values().cloned().collect();
        for attempt in recovered {
            tokio::spawn(sender(inner.clone(), attempt));
        }
        Ok(Self { inner })
    }

    /// Every attempt this worker still has, for `Hello.runs`: running ones and ended ones whose
    /// events or end the platform has not yet acknowledged.
    pub fn resumes(&self) -> Vec<v1::RunResume> {
        let state = lock(&self.inner.state);
        let mut runs: Vec<v1::RunResume> = state
            .attempts
            .values()
            .map(|attempt| v1::RunResume {
                run_id: attempt.key.0.clone(),
                attempt: attempt.key.1,
                last_seq: lock(&attempt.spool).last_seq(),
            })
            .collect();
        runs.sort_by(|a, b| (&a.run_id, a.attempt).cmp(&(&b.run_id, b.attempt)));
        runs
    }

    /// The command of a person's shell in an issue's workspace (section 7.8): in the workspace's
    /// directory, through the runtime, with none of a run's secrets and no harness login. An
    /// error says why there is none.
    pub async fn workspace_shell(&self, workspace_id: &str) -> Result<ProcessSpec, String> {
        let config = &self.inner.config;
        let dir = config
            .preparer
            .directory(config.runtime.as_ref(), workspace_id)
            .await
            .ok_or_else(|| {
                "the issue's workspace is not on this worker now: it is parked, or another issue \
                 holds the checkout; it is back at the issue's next run"
                    .to_owned()
            })?;
        let handle = WorkspaceHandle {
            key: workspace_id.to_owned(),
        };
        config
            .runtime
            .shell(&handle, &dir)
            .ok_or_else(|| "this worker's runtime opens no shell".to_owned())
    }

    /// Whether processes run in containers rather than on the host (section 7.3).
    pub fn runs_in_containers(&self) -> bool {
        self.inner.config.runtime.isolation() == IsolationLevel::Container
    }

    /// Whether the last Welcome, on this connection or an earlier one, said the worker is shared.
    pub fn shared(&self) -> bool {
        lock(&self.inner.state).shared
    }

    /// Attempts whose harness has not ended yet.
    pub fn active(&self) -> usize {
        lock(&self.inner.state)
            .attempts
            .values()
            .filter(|a| !lock(&a.record).ended())
            .count()
    }

    /// The repositories held and the disk each project uses, for the heartbeat (section 7.7).
    pub async fn report(&self) -> WorkspaceReport {
        self.inner.settle().await;
        let in_use = self.inner.in_use();
        self.inner.config.preparer.report(&in_use).await
    }

    /// Wait until no attempt is running.
    pub async fn idle(&self) {
        loop {
            let notified = self.inner.idle.notified();
            if self.active() == 0 {
                return;
            }
            notified.await;
        }
    }

    /// Whether new attempts are taken. A paused or draining worker rejects them (section 12.5).
    pub fn set_accepting(&self, accepting: bool) {
        lock(&self.inner.state).accepting = accepting;
    }

    /// A connection was welcomed: reconcile the attempts this worker has with `welcome.runs`
    /// (section 4.6) and start sending on it. The frames to send come out of the returned channel
    /// until [`Supervisor::disconnected`] or the next call.
    pub fn connected(&self, welcome: &v1::Welcome) -> mpsc::Receiver<worker_frame::Frame> {
        let (tx, rx) = mpsc::channel(LINK_CAPACITY);
        let limits = welcome.limits.unwrap_or_default();
        let window_events = usize::try_from(limits.event_window_events)
            .ok()
            .filter(|n| *n > 0)
            .unwrap_or(DEFAULT_WINDOW_EVENTS);
        let window_bytes = usize::try_from(limits.event_window_bytes)
            .ok()
            .filter(|n| *n > 0)
            .unwrap_or(DEFAULT_WINDOW_BYTES);
        let (epoch, attempts, signals) = {
            let mut state = lock(&self.inner.state);
            state.epoch += 1;
            if state.shared != welcome.shared {
                state.shared = welcome.shared;
                if let Err(error) = remember_shared(&self.inner.config.root, welcome.shared) {
                    tracing::warn!(%error, "could not remember whether this worker is shared");
                }
            }
            (
                state.epoch,
                state.attempts.values().cloned().collect::<Vec<_>>(),
                state.signals.clone(),
            )
        };
        let reconcile: HashMap<Key, &v1::RunReconcile> = welcome
            .runs
            .iter()
            .map(|r| (Attempt::key_of(&r.run_id, r.attempt), r))
            .collect();
        for attempt in &attempts {
            let mut flow = lock(&attempt.flow);
            *flow = Flow {
                epoch,
                ..Flow::default()
            };
            let Some(answer) = reconcile.get(&attempt.key) else {
                continue;
            };
            match answer.action() {
                v1::RunReconcileAction::Continue => {
                    let stored = answer.resume_from_seq.saturating_sub(1);
                    if let Err(error) = lock(&attempt.spool).ack(stored) {
                        tracing::warn!(%error, "could not record the platform's resume point");
                    }
                    flow.resumed = true;
                    flow.sent = stored;
                }
                v1::RunReconcileAction::Fenced | v1::RunReconcileAction::Unknown => {
                    drop(flow);
                    tracing::info!(run_id = %attempt.key.0, attempt = attempt.key.1, action = ?answer.action(), "the platform moved on without this attempt");
                    if answer.action() == v1::RunReconcileAction::Fenced {
                        let usage = unsent_usage(attempt);
                        if !usage.is_empty() {
                            let _ = tx.try_send(worker_frame::Frame::EventBatch(v1::EventBatch {
                                run_id: attempt.key.0.clone(),
                                attempt: attempt.key.1,
                                events: usage,
                            }));
                        }
                    }
                    self.inner.discard(attempt);
                    if answer.action() == v1::RunReconcileAction::Fenced {
                        let record = lock(&attempt.record).clone();
                        let inner = self.inner.clone();
                        tokio::spawn(async move {
                            inner
                                .store_leftover(
                                    &record.workspace_id,
                                    &record.run_id,
                                    record.attempt,
                                )
                                .await;
                        });
                    }
                }
                v1::RunReconcileAction::Unspecified => {}
            }
        }
        self.inner.link.send_replace(Some(Link {
            epoch,
            tx: tx.clone(),
            window_events,
            window_bytes,
        }));
        for signal in signals {
            let _ = tx.try_send(worker_frame::Frame::Signal(signal));
        }
        for attempt in attempts {
            for (call, _) in lock(&attempt.tool_calls).values() {
                let _ = tx.try_send(worker_frame::Frame::ToolCall(call.clone()));
            }
            for PendingPermission { request, .. } in lock(&attempt.permissions).values() {
                let _ = tx.try_send(worker_frame::Frame::PermissionRequest(request.clone()));
            }
            attempt.wake.notify_one();
        }
        rx
    }

    /// The connection is gone. Runs go on and their events wait in the spool.
    pub fn disconnected(&self) {
        self.inner.link.send_replace(None);
    }

    /// Apply one frame from the platform. Returns false for a frame that is not about runs or
    /// workspaces, which the caller handles. A command (a frame with a `command_id`) is
    /// acknowledged with `CommandAck` once applied, and applied only once.
    pub async fn handle(&self, command_id: &str, frame: platform_frame::Frame) -> bool {
        if !is_run_frame(&frame) {
            return false;
        }
        if !command_id.is_empty() && lock(&self.inner.state).applied.contains(command_id) {
            self.inner.ack_command(command_id).await;
            return true;
        }
        let applied = match frame {
            platform_frame::Frame::Assign(assign) => {
                self.inner.clone().assign(assign).await;
                true
            }
            platform_frame::Frame::Deliver(deliver) => {
                self.inner.deliver(deliver).await;
                true
            }
            platform_frame::Frame::Cancel(cancel) => {
                self.inner.cancel(&cancel);
                true
            }
            platform_frame::Frame::PermissionDecision(decision) => {
                self.inner.permission(decision).await;
                true
            }
            platform_frame::Frame::ToolResult(result) => {
                self.inner.tool_result(result);
                true
            }
            platform_frame::Frame::GitCredential(credential) => {
                self.inner.git_credential_answer(credential);
                true
            }
            platform_frame::Frame::WorkspaceCommand(command)
                if command.action() == v1::WorkspaceAction::Prefetch =>
            {
                self.inner.clone().prefetch(command_id, command);
                false
            }
            platform_frame::Frame::WorkspaceCommand(command) => {
                self.inner.workspace_command(command).await
            }
            platform_frame::Frame::Ack(ack) => {
                self.inner.ack(&ack);
                true
            }
            _ => false,
        };
        if applied && !command_id.is_empty() {
            lock(&self.inner.state).applied.insert(command_id);
            self.inner.ack_command(command_id).await;
        }
        true
    }
}

/// Frames the supervisor applies: runs, their messages and answers, workspaces, and
/// acknowledgements.
pub(crate) fn is_run_frame(frame: &platform_frame::Frame) -> bool {
    matches!(
        frame,
        platform_frame::Frame::Assign(_)
            | platform_frame::Frame::Deliver(_)
            | platform_frame::Frame::Cancel(_)
            | platform_frame::Frame::PermissionDecision(_)
            | platform_frame::Frame::ToolResult(_)
            | platform_frame::Frame::GitCredential(_)
            | platform_frame::Frame::WorkspaceCommand(_)
            | platform_frame::Frame::Ack(_)
    )
}

impl Inner {
    fn link(&self) -> Option<Link> {
        self.link.borrow().clone()
    }

    async fn send(&self, frame: worker_frame::Frame) -> bool {
        match self.link() {
            Some(link) => link.tx.send(frame).await.is_ok(),
            None => false,
        }
    }

    async fn ack_command(&self, command_id: &str) {
        let ack = v1::CommandAck {
            command_ids: vec![command_id.to_owned()],
        };
        self.send(worker_frame::Frame::CommandAck(ack)).await;
    }

    fn save_signals(&self) {
        let encoded: Vec<String> = lock(&self.state)
            .signals
            .iter()
            .map(|s| base64::engine::general_purpose::STANDARD.encode(s.encode_to_vec()))
            .collect();
        let path = self.config.root.join("signals.json");
        if let Err(error) = serde_json::to_vec(&encoded)
            .map_err(std::io::Error::other)
            .and_then(|bytes| std::fs::write(&path, bytes))
        {
            tracing::warn!(%error, "could not save the signals");
        }
    }

    /// A local event that is a trigger (section 5.8). Kept and sent again on every connection
    /// until the platform acknowledges it in `Ack.signal_ids`.
    async fn signal(&self, signal: v1::Signal) {
        lock(&self.state).signals.push(signal.clone());
        self.save_signals();
        self.send(worker_frame::Frame::Signal(signal)).await;
    }

    async fn reject(&self, assign: &v1::Assign, reason: &str) {
        self.refuse(assign, reason, v1::BlockedReason::Unspecified, Vec::new())
            .await;
    }

    /// Refuse an assignment. With a blocked reason, the run can run here once the cause is gone.
    async fn refuse(
        &self,
        assign: &v1::Assign,
        reason: &str,
        blocked: v1::BlockedReason,
        disk: Vec<v1::DiskPart>,
    ) {
        tracing::info!(run_id = %assign.run_id, attempt = assign.attempt, reason, "rejected an assignment");
        let status = v1::RunStatus {
            run_id: assign.run_id.clone(),
            attempt: assign.attempt,
            phase: v1::RunPhase::Rejected.into(),
            at: Some(SystemTime::now().into()),
            end: None,
            reason: reason.to_owned(),
            blocked_reason: blocked.into(),
            disk,
        };
        self.send(worker_frame::Frame::RunStatus(status)).await;
    }

    async fn assign(self: Arc<Self>, assign: v1::Assign) {
        let key = Attempt::key_of(&assign.run_id, assign.attempt);
        let workspace_id = assign
            .workspace
            .as_ref()
            .map(|w| w.workspace_id.clone())
            .unwrap_or_default();
        let harness = assign
            .team
            .as_ref()
            .map(|t| t.harness.clone())
            .unwrap_or_default();
        let refusal = {
            let state = lock(&self.state);
            if state.attempts.contains_key(&key) {
                return;
            }
            let busy = state.attempts.values().any(|a| {
                let record = lock(&a.record);
                record.workspace_id == workspace_id && !record.ended()
            });
            if !state.accepting {
                Some("the worker is not taking new runs".to_owned())
            } else if workspace_id.is_empty()
                || workspace_id.contains(['/', '\\'])
                || workspace_id.starts_with('.')
            {
                Some(format!("workspace id {workspace_id:?} is not usable"))
            } else if busy {
                Some(format!(
                    "workspace {workspace_id} already has a running attempt"
                ))
            } else if !self.config.adapters.contains_key(&harness) {
                Some(format!(
                    "this worker has no adapter for harness {harness:?}"
                ))
            } else if !(assign.adapter_contract.is_empty()
                || assign.adapter_contract.split('.').next() == Some(ADAPTER_CONTRACT))
            {
                Some(format!(
                    "adapter contract {} is not supported; this worker implements {ADAPTER_CONTRACT}",
                    assign.adapter_contract
                ))
            } else {
                None
            }
        };
        if let Some(reason) = refusal {
            self.reject(&assign, &reason).await;
            return;
        }
        let on_host = self.config.runtime.isolation() != IsolationLevel::Container;
        if on_host && lock(&self.state).shared {
            self.refuse(
                &assign,
                "host_runtime_shared: this worker is shared, so it runs attempts only in containers; start it with --runtime container",
                v1::BlockedReason::HostRuntimeShared,
                Vec::new(),
            )
            .await;
            return;
        }
        let login_refused = !on_host
            && self
                .config
                .adapters
                .get(&harness)
                .is_some_and(|adapter| !adapter.login_in_container())
            && matches!(
                credential(&assign, &harness),
                Credential::Subscription { .. }
            );
        if login_refused {
            self.refuse(
                &assign,
                &format!(
                    "container_login_unsupported: the worker runs attempts in containers, where {harness}'s login cannot serve a run; add an organization key for {harness}, or run the team on a personal worker without a container"
                ),
                v1::BlockedReason::ContainerLoginUnsupported,
                Vec::new(),
            )
            .await;
            return;
        }
        let context = match assign.context.as_ref().map(convert::context).transpose() {
            Ok(context) => context.map(Arc::new),
            Err(reason) => {
                self.reject(&assign, &reason).await;
                return;
            }
        };
        let spec = assign.workspace.clone().unwrap_or_default();
        let in_use = self.in_use();
        if let Err(error) = self
            .config
            .preparer
            .admit(self.config.runtime.as_ref(), &spec, &in_use)
            .await
        {
            self.refuse(
                &assign,
                &error.to_string(),
                error.blocked_reason(),
                error.disk_parts(),
            )
            .await;
            return;
        }
        let dir = self
            .config
            .root
            .join("spool")
            .join(format!("{}.{}", assign.run_id, assign.attempt));
        let spool = match Spool::open(&dir) {
            Ok(spool) => spool,
            Err(error) => {
                self.reject(&assign, &format!("the spool could not be opened: {error}"))
                    .await;
                return;
            }
        };
        let caps = assign.caps.unwrap_or_default();
        let (tx, rx) = mpsc::unbounded_channel();
        let attempt = Arc::new(Attempt {
            key: key.clone(),
            dir,
            spool: Mutex::new(spool),
            record: Mutex::new(Record {
                run_id: assign.run_id.clone(),
                attempt: assign.attempt,
                issue_id: assign.issue_id.clone(),
                workspace_id,
                phase: v1::RunPhase::Preparing.into(),
                end: None,
            }),
            flow: Mutex::new(Flow::default()),
            wake: Notify::new(),
            space: Notify::new(),
            spool_cap: if caps.max_spool_bytes > 0 {
                caps.max_spool_bytes
            } else {
                DEFAULT_SPOOL_CAP
            },
            control: Mutex::new(Some(tx)),
            cancelled: CancellationToken::new(),
            discarded: Mutex::new(false),
            gone: CancellationToken::new(),
            toolset: assign
                .toolset
                .as_ref()
                .map(|t| t.tools.clone())
                .unwrap_or_default(),
            tool_definitions: assign
                .toolset
                .as_ref()
                .map(|t| t.definitions.clone())
                .unwrap_or_default(),
            tool_calls: Mutex::new(HashMap::new()),
            permissions: Mutex::new(HashMap::new()),
            delivered: Mutex::new(VecDeque::new()),
            context,
            process_env: Mutex::new(BTreeMap::new()),
            secrets: Mutex::new(Vec::new()),
            held: Mutex::new(HashMap::new()),
            web_fetch: self
                .config
                .adapters
                .get(&harness)
                .is_some_and(|adapter| !adapter.descriptor().capabilities.native_fetch),
            readable: assign.readable_repositories.clone(),
        });
        for (name, value) in &assign.environment {
            attempt.keep_secret(name, value);
        }
        for account in &assign.accounts {
            attempt.keep_secret("api-key", &account.api_key);
        }
        attempt.save_record();
        {
            let mut state = lock(&self.state);
            let epoch = state.epoch;
            *lock(&attempt.flow) = Flow {
                epoch,
                resumed: true,
                ..Flow::default()
            };
            state.attempts.insert(key, attempt.clone());
        }
        tokio::spawn(sender(self.clone(), attempt.clone()));
        tokio::spawn(drive(self, attempt, assign, rx));
    }

    /// Workspaces with an attempt that has not ended or a live background command: never
    /// parked or removed to make room.
    /// Let the preparer give back what nothing uses any more (section 7.7).
    async fn settle(&self) {
        let in_use = self.in_use();
        self.config
            .preparer
            .settle(self.config.runtime.as_ref(), &in_use)
            .await;
    }

    fn in_use(&self) -> BTreeSet<String> {
        let mut in_use: BTreeSet<String> = lock(&self.state)
            .attempts
            .values()
            .filter_map(|a| {
                let record = lock(&a.record);
                (!record.ended()).then(|| record.workspace_id.clone())
            })
            .collect();
        in_use.extend(self.commands.live_workspaces());
        in_use
    }

    fn attempt(&self, run_id: &str, attempt: u32) -> Option<Arc<Attempt>> {
        lock(&self.state)
            .attempts
            .get(&Attempt::key_of(run_id, attempt))
            .cloned()
    }

    async fn deliver(&self, deliver: v1::Deliver) {
        let Some(attempt) = self.attempt(&deliver.run_id, deliver.attempt) else {
            return;
        };
        let mode = match deliver.mode() {
            v1::DeliverMode::Interrupt => DeliverMode::Interrupt,
            _ => DeliverMode::Steer,
        };
        let control = Control::Deliver {
            text: deliver.text,
            mode,
            comment_id: deliver.comment_id.clone(),
        };
        if !attempt.send_control(control) && !lock(&attempt.record).ended() {
            attempt
                .notice("deliver_not_running", &deliver.comment_id)
                .await;
        }
    }

    fn cancel(&self, cancel: &v1::Cancel) {
        let Some(attempt) = self.attempt(&cancel.run_id, cancel.attempt) else {
            return;
        };
        let grace = cancel
            .grace
            .and_then(|g| Duration::try_from(g).ok())
            .unwrap_or(SHUTDOWN_GRACE);
        tracing::info!(run_id = %cancel.run_id, attempt = cancel.attempt, reason = ?cancel.reason(), "cancelling an attempt");
        if cancel.reason() == v1::CancelReason::Fenced {
            self.discard(&attempt);
            return;
        }
        attempt.cancelled.cancel();
        attempt.send_control(Control::Shutdown { grace });
    }

    /// Stop an attempt the platform no longer wants, drop its events, and report nothing more.
    /// The workspace and the session files stay (section 5.6).
    fn discard(&self, attempt: &Arc<Attempt>) {
        *lock(&attempt.discarded) = true;
        attempt.cancelled.cancel();
        attempt.send_control(Control::Shutdown {
            grace: Duration::ZERO,
        });
        if lock(&attempt.record).ended() {
            self.finish(attempt);
        }
    }

    /// Forget an attempt: its events are stored by the platform, or no longer wanted.
    fn finish(&self, attempt: &Arc<Attempt>) {
        lock(&self.state).attempts.remove(&attempt.key);
        attempt.gone.cancel();
        attempt.space.notify_waiters();
        if let Err(error) = std::fs::remove_dir_all(&attempt.dir) {
            tracing::warn!(%error, "could not delete the attempt's spool");
        }
        self.idle.notify_waiters();
    }

    /// Answers a prompt the platform decided, recording the decision on the run the way a rule's
    /// is recorded, with who decided and the approval behind it.
    async fn permission(&self, decision: v1::PermissionDecision) {
        let Some(attempt) = self.attempt(&decision.run_id, decision.attempt) else {
            return;
        };
        let request = lock(&attempt.permissions).remove(&decision.request_id);
        let answer = if decision.allow {
            PermissionDecision::Allow
        } else {
            PermissionDecision::Deny {
                message: decision.message,
            }
        };
        if let Some(PendingPermission { request, asked }) = request {
            let (kind, mut payload) = convert::kind_and_payload(&EventKind::PermissionDecided {
                id: PermissionId(decision.request_id.clone()),
                decision: answer.clone(),
            });
            if let Some(object) = payload.as_object_mut() {
                object.extend(asked);
                for (field, value) in [
                    ("decided_by", &decision.decided_by),
                    ("rule", &decision.rule),
                    ("approval_id", &decision.approval_id),
                ] {
                    if !value.is_empty() {
                        object.insert(field.into(), json!(value));
                    }
                }
            }
            attempt
                .push(&kind, &request.agent_id, "", false, &payload)
                .await;
        }
        attempt.send_control(Control::Permission {
            id: decision.request_id,
            decision: answer,
        });
    }

    fn tool_result(&self, result: v1::ToolResult) {
        let Some(attempt) = self.attempt(&result.run_id, result.attempt) else {
            return;
        };
        if let Some((_, reply)) = lock(&attempt.tool_calls).remove(&result.call_id) {
            let _ = reply.send(result);
        }
    }

    fn ack(&self, ack: &v1::Ack) {
        if !ack.signal_ids.is_empty() {
            let acked: HashSet<&str> = ack.signal_ids.iter().map(String::as_str).collect();
            lock(&self.state)
                .signals
                .retain(|s| !acked.contains(s.signal_id.as_str()));
            self.save_signals();
        }
        for run in &ack.runs {
            let Some(attempt) = self.attempt(&run.run_id, run.attempt) else {
                continue;
            };
            if let Err(error) = lock(&attempt.spool).ack(run.acked_seq) {
                tracing::warn!(%error, "could not record an acknowledgement");
            }
            attempt.space.notify_waiters();
            attempt.wake.notify_one();
        }
    }

    async fn workspace_command(&self, command: v1::WorkspaceCommand) -> bool {
        match command.action() {
            v1::WorkspaceAction::Prepare => {
                let Some(spec) = command.spec else {
                    return true;
                };
                let runtime = self.config.runtime.as_ref();
                let in_use = self.in_use();
                let prepared = match self.config.preparer.admit(runtime, &spec, &in_use).await {
                    Ok(()) => self.config.preparer.prepare(runtime, &spec).await.map(drop),
                    Err(error) => Err(error),
                };
                if let Err(error) = prepared {
                    tracing::warn!(%error, workspace_id = %spec.workspace_id, "could not prepare a workspace");
                }
                true
            }
            v1::WorkspaceAction::Destroy => {
                let id = command.workspace_id;
                let busy = lock(&self.state).attempts.values().any(|a| {
                    let record = lock(&a.record);
                    record.workspace_id == id && !record.ended()
                });
                if busy {
                    tracing::warn!(workspace_id = %id, "not destroying a workspace with a running attempt");
                    return false;
                }
                self.commands.stop_workspace(&id).await;
                if let Some(workspace) = lock(&self.state).workspaces.remove(&id) {
                    workspace.close();
                }
                let handle = WorkspaceHandle { key: id.clone() };
                if let Err(error) = self
                    .config
                    .preparer
                    .release(self.config.runtime.as_ref(), &handle)
                    .await
                {
                    tracing::warn!(%error, workspace_id = %id, "could not release a workspace");
                }
                let _ = std::fs::remove_dir_all(self.config.root.join("meta").join(&id));
                true
            }
            v1::WorkspaceAction::Checkpoint => {
                self.checkpoint_workspace(&command.workspace_id).await
            }
            v1::WorkspaceAction::Restore => self.restore_workspace(command).await,
            other => {
                tracing::warn!(action = ?other, "this worker does not handle the workspace action yet");
                false
            }
        }
    }

    /// `WorkspaceCommand` prefetch: fetch a project's repositories ahead of a move (section 7.7),
    /// in the background so that runs and other commands go on meanwhile. The command is
    /// acknowledged once they are fetched; one that fails is not, so the platform sends it again.
    /// A command already being fetched is not started twice.
    fn prefetch(self: Arc<Self>, command_id: &str, command: v1::WorkspaceCommand) {
        let Some(spec) = command.spec else {
            tracing::warn!("a prefetch without repositories");
            return;
        };
        let command_id = command_id.to_owned();
        if !lock(&self.state).prefetching.insert(command_id.clone()) {
            return;
        }
        tokio::spawn(async move {
            let fetched = self.config.preparer.prefetch(&spec).await;
            lock(&self.state).prefetching.remove(&command_id);
            match fetched {
                Ok(()) => {
                    tracing::info!(project_id = %spec.project_id, "fetched the project's repositories ahead of a move");
                    if !command_id.is_empty() {
                        lock(&self.state).applied.insert(&command_id);
                        self.ack_command(&command_id).await;
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, project_id = %spec.project_id, "could not fetch the project's repositories ahead of a move");
                }
            }
        });
    }

    /// What a fenced attempt left in its workspace, stored as a leftover checkpoint of that
    /// attempt (sections 5.6 and 5.9): the platform ended the run without this worker, and the
    /// work done after the last checkpoint may exist only here.
    async fn store_leftover(&self, workspace_id: &str, run_id: &str, attempt: u32) {
        let ready = v1::CheckpointReady {
            run_id: run_id.to_owned(),
            attempt,
            workspace_id: workspace_id.to_owned(),
            kind: v1::CheckpointKind::Leftover.into(),
            ..v1::CheckpointReady::default()
        };
        self.store_checkpoint(ready).await;
    }

    /// `WorkspaceCommand` checkpoint: store the workspace's uncommitted work now (section 6.5).
    /// Not acknowledged when it fails, so the platform sends it again.
    async fn checkpoint_workspace(&self, id: &str) -> bool {
        let ready = v1::CheckpointReady {
            workspace_id: id.to_owned(),
            kind: v1::CheckpointKind::Manual.into(),
            ..v1::CheckpointReady::default()
        };
        self.store_checkpoint(ready).await
    }

    /// Stores a checkpoint of `ready.workspace_id` as `ready` describes it. True when it is
    /// stored or nothing changed since the last one.
    async fn store_checkpoint(&self, ready: v1::CheckpointReady) -> bool {
        let id = ready.workspace_id.clone();
        let id = id.as_str();
        let Some(remote) = self.config.sessions.clone() else {
            tracing::warn!(workspace_id = %id, "no session storage: cannot checkpoint");
            return false;
        };
        let root = self
            .config
            .runtime
            .paths(&WorkspaceHandle { key: id.to_owned() })
            .outside;
        if !root.is_dir() {
            tracing::warn!(workspace_id = %id, "no such workspace to checkpoint");
            return false;
        }
        let checkpointer = Checkpointer::new(self.config.root.join("meta").join(id), root, id);
        match checkpointer.store(remote.as_ref(), ready).await {
            Ok(Some(receipt)) => {
                tracing::info!(workspace_id = %id, checkpoint_id = %receipt.checkpoint_id, "checkpointed a workspace");
                true
            }
            Ok(None) => {
                tracing::info!(workspace_id = %id, "the workspace has not changed since its last checkpoint");
                true
            }
            Err(error) => {
                tracing::warn!(%error, workspace_id = %id, "could not checkpoint a workspace");
                false
            }
        }
    }

    /// `WorkspaceCommand` restore: bring a workspace back from a checkpoint (section 6.5). The
    /// workspace is prepared first when the command carries its spec and it is not here.
    async fn restore_workspace(&self, command: v1::WorkspaceCommand) -> bool {
        let id = command.workspace_id.clone();
        let Some(remote) = self.config.sessions.clone() else {
            tracing::warn!(workspace_id = %id, "no session storage: cannot restore");
            return false;
        };
        let busy = lock(&self.state).attempts.values().any(|a| {
            let record = lock(&a.record);
            record.workspace_id == id && !record.ended()
        });
        if busy || command.checkpoint_id.is_empty() {
            tracing::warn!(workspace_id = %id, busy, "not restoring the workspace");
            return false;
        }
        let runtime = self.config.runtime.as_ref();
        let root = runtime.paths(&WorkspaceHandle { key: id.clone() }).outside;
        if !root.is_dir()
            && let Some(spec) = &command.spec
            && let Err(error) = self.config.preparer.prepare(runtime, spec).await
        {
            tracing::warn!(%error, workspace_id = %id, "could not prepare the workspace to restore");
            return false;
        }
        let checkpointer = Checkpointer::new(self.config.root.join("meta").join(&id), root, &id);
        if let Some(spec) = &command.spec
            && let Err(error) = checkpointer.remember_checkouts(spec)
        {
            tracing::warn!(%error, workspace_id = %id, "could not record the workspace's checkouts");
            return false;
        }
        match checkpointer
            .restore(remote.as_ref(), &command.checkpoint_id)
            .await
        {
            Ok(()) => {
                tracing::info!(workspace_id = %id, checkpoint_id = %command.checkpoint_id, "restored a workspace");
                true
            }
            Err(error) => {
                tracing::warn!(%error, workspace_id = %id, "could not restore a workspace");
                false
            }
        }
    }

    /// The toolset socket of a workspace, started on first use.
    fn workspace(
        self: &Arc<Self>,
        id: &str,
        handle: WorkspaceHandle,
    ) -> std::io::Result<Arc<toolset::Workspace>> {
        if let Some(workspace) = lock(&self.state).workspaces.get(id) {
            return Ok(workspace.clone());
        }
        let workspace = toolset::Workspace::serve(self.clone(), id, handle)?;
        lock(&self.state)
            .workspaces
            .insert(id.to_owned(), workspace.clone());
        Ok(workspace)
    }

    /// The harness's login on this worker (D70) and the credential the platform chose for it.
    fn account_home(
        &self,
        assign: &v1::Assign,
        harness: &str,
        adapter: &dyn HarnessAdapter,
    ) -> gremlet_harness::Result<AccountHome> {
        Ok(AccountHome {
            label: account_choice(assign, harness)
                .map_or_else(|| harness.to_owned(), |a| a.account_id.clone()),
            dir: adapter.login_home(&self.config.root)?,
            credential: credential(assign, harness),
        })
    }
}

fn account_choice<'a>(assign: &'a v1::Assign, harness: &str) -> Option<&'a v1::AccountChoice> {
    assign
        .accounts
        .iter()
        .find(|a| a.harness == harness || a.harness.is_empty())
}

/// The credential the platform chose for the attempt: the organization's key when it delivered
/// one, else the worker's own login.
fn credential(assign: &v1::Assign, harness: &str) -> Credential {
    let choice = account_choice(assign, harness);
    let provider = choice
        .map(|a| a.provider.as_str())
        .filter(|provider| !provider.is_empty())
        .unwrap_or(harness)
        .to_owned();
    match choice {
        Some(choice) if choice.kind == "api_key" && !choice.api_key.is_empty() => {
            Credential::ApiKey {
                provider,
                key: Secret::new(choice.api_key.clone()),
            }
        }
        _ => Credential::Subscription { provider },
    }
}

/// Sends an attempt's phase changes and spooled events on the current connection, within the
/// event window, until the attempt is forgotten (section 4.5). Events not acknowledged in time are
/// sent again. The end is reported only once the platform acknowledged the last event, so that it
/// has every event of an attempt when it learns the attempt ended; the attempt is then forgotten.
async fn sender(inner: Arc<Inner>, attempt: Arc<Attempt>) {
    let mut links = inner.link.subscribe();
    loop {
        let woken = attempt.wake.notified();
        tokio::pin!(woken);
        woken.as_mut().enable();
        if attempt.gone.is_cancelled() {
            return;
        }
        let link = links.borrow_and_update().clone();
        let mut sent = Sent::Nothing;
        if let Some(link) = link
            && !*lock(&attempt.discarded)
        {
            sent = step(&attempt, &link).await;
        }
        if sent == Sent::End {
            inner.finish(&attempt);
            return;
        }
        let resend = async {
            if sent == Sent::Unacknowledged {
                tokio::time::sleep(RESEND_AFTER).await;
            } else {
                std::future::pending::<()>().await;
            }
        };
        tokio::select! {
            () = &mut woken => {}
            () = resend => {}
            changed = links.changed() => {
                if changed.is_err() {
                    return;
                }
            }
            () = attempt.gone.cancelled() => return,
        }
    }
}

/// What one step left on the connection.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sent {
    /// Nothing waits for the platform.
    Nothing,
    /// Events wait for an acknowledgement.
    Unacknowledged,
    /// The end was reported after every event was acknowledged.
    End,
}

/// The usage events of an attempt the platform fenced that it has not acknowledged: the one
/// kind of event it still takes from such an attempt, because the spending happened (section
/// 5.9, AGT-19). At most one batch's worth.
fn unsent_usage(attempt: &Attempt) -> Vec<v1::Event> {
    let spool = lock(&attempt.spool);
    match spool.read_after(spool.acked(), usize::MAX, usize::MAX) {
        Ok(events) => events
            .into_iter()
            .filter(|event| event.kind == "usage")
            .take(BATCH_EVENTS)
            .collect(),
        Err(error) => {
            tracing::warn!(%error, "could not read the spool for a fenced attempt's usage");
            Vec::new()
        }
    }
}

async fn step(attempt: &Attempt, link: &Link) -> Sent {
    let (resumed, sent, reported) = {
        let flow = lock(&attempt.flow);
        if flow.epoch != link.epoch {
            return Sent::Nothing;
        }
        (flow.resumed, flow.sent, flow.reported)
    };
    if !resumed {
        return Sent::Nothing;
    }
    let (phase, end) = {
        let record = lock(&attempt.record);
        (record.phase(), record.end_report())
    };
    let status = |phase: v1::RunPhase, end: Option<v1::EndReport>| {
        worker_frame::Frame::RunStatus(v1::RunStatus {
            run_id: attempt.key.0.clone(),
            attempt: attempt.key.1,
            phase: phase.into(),
            at: Some(SystemTime::now().into()),
            end,
            ..v1::RunStatus::default()
        })
    };
    if phase != v1::RunPhase::Ended && reported != Some(phase.into()) {
        if link.tx.send(status(phase, None)).await.is_err() {
            return Sent::Nothing;
        }
        lock(&attempt.flow).reported = Some(phase.into());
    }
    let (acked, last) = {
        let spool = lock(&attempt.spool);
        (spool.acked(), spool.last_seq())
    };
    let mut sent = sent.max(acked);
    {
        let mut flow = lock(&attempt.flow);
        match flow.waiting {
            Some((mark, since)) if mark == acked && sent > acked => {
                if since.elapsed() >= RESEND_AFTER {
                    tracing::warn!(run_id = %attempt.key.0, attempt = attempt.key.1, acked, sent, "events were not acknowledged: sending them again");
                    sent = acked;
                    flow.sent = acked;
                    flow.waiting = Some((acked, Instant::now()));
                }
            }
            _ => flow.waiting = Some((acked, Instant::now())),
        }
    }
    while sent < last {
        let in_flight = usize::try_from(sent - acked).unwrap_or(usize::MAX);
        if in_flight >= link.window_events {
            return Sent::Unacknowledged;
        }
        let room = (link.window_events - in_flight).min(BATCH_EVENTS);
        let events =
            match lock(&attempt.spool).read_after(sent, room, BATCH_BYTES.min(link.window_bytes)) {
                Ok(events) => events,
                Err(error) => {
                    tracing::error!(%error, "could not read the spool");
                    return if sent > acked {
                        Sent::Unacknowledged
                    } else {
                        Sent::Nothing
                    };
                }
            };
        let Some(next) = events.last().map(|e| e.seq) else {
            break;
        };
        let batch = v1::EventBatch {
            run_id: attempt.key.0.clone(),
            attempt: attempt.key.1,
            events,
        };
        if link
            .tx
            .send(worker_frame::Frame::EventBatch(batch))
            .await
            .is_err()
        {
            return Sent::Nothing;
        }
        sent = next;
        let mut flow = lock(&attempt.flow);
        if flow.epoch != link.epoch {
            return Sent::Nothing;
        }
        flow.sent = sent;
    }
    let (acked, last) = {
        let spool = lock(&attempt.spool);
        (spool.acked(), spool.last_seq())
    };
    if phase == v1::RunPhase::Ended && reported != Some(phase.into()) && acked >= last {
        lock(&attempt.flow).reported = Some(phase.into());
        if link.tx.send(status(phase, end)).await.is_err() {
            lock(&attempt.flow).reported = reported;
            return Sent::Nothing;
        }
        return Sent::End;
    }
    if sent > acked {
        Sent::Unacknowledged
    } else {
        Sent::Nothing
    }
}

/// One attempt from preparation to its end report.
async fn drive(
    inner: Arc<Inner>,
    attempt: Arc<Attempt>,
    assign: v1::Assign,
    control: mpsc::UnboundedReceiver<Control>,
) {
    let end = run(&inner, &attempt, &assign, control).await;
    *lock(&attempt.control) = None;
    let workspace_id = lock(&attempt.record).workspace_id.clone();
    if let Some(workspace) = lock(&inner.state).workspaces.get(&workspace_id) {
        workspace.release(&attempt.key);
    }
    for (_, (_, reply)) in lock(&attempt.tool_calls).drain() {
        drop(reply);
    }
    lock(&attempt.permissions).clear();
    attempt.set_phase(v1::RunPhase::Ended, Some(&end));
    tracing::info!(run_id = %attempt.key.0, attempt = attempt.key.1, reason = %end.reason, "attempt ended");
    inner.settle().await;
    inner.idle.notify_waiters();
    if *lock(&attempt.discarded) {
        inner.finish(&attempt);
    }
}

/// What the run says when it starts from the seed because no harness session reached this
/// worker: the worker that ran the session went away before it reported one.
const NOTHING_TO_RESUME: &str = "the platform has no harness session to resume: the worker that \
     ran this issue's session did not report one before it went away";

/// Remembers that the harness did not start when asked to resume a session this worker does
/// not hold, so that the next attempt here starts from the seed.
fn note_unresumed(session: &SessionCx, session_ref: &v1::SessionRef, error: &str) {
    let Some(id) = session.harness_session_id.as_deref() else {
        return;
    };
    let reason = format!("the harness did not start when asked to resume the session: {error}");
    if let Err(error) =
        sync::note_unresumed(&session.meta_dir, &session_ref.session_id, id, &reason)
    {
        tracing::warn!(%error, "could not record that the harness did not resume the session");
    }
}

/// Gives up the session the harness refused to resume and starts a new one from the seed the
/// platform sent (section 6.7). Once the new session is up the run says so, with the harness's
/// reason. None when the attempt was cancelled meanwhile.
async fn start_seeded(
    adapter: &dyn HarnessAdapter,
    attempt: &Attempt,
    assign: &v1::Assign,
    session_ref: &v1::SessionRef,
    cx: &mut RunCx,
    reason: &str,
) -> Option<gremlet_harness::Result<Box<dyn HarnessSession>>> {
    cx.session.harness_session_id = None;
    let input = Input::Prompt(convert::input(
        Some(session_ref.seed.as_str()),
        assign.input.as_ref(),
        attempt.context.as_deref(),
    ));
    let started = tokio::select! {
        started = adapter.start(cx, input) => started,
        () = attempt.cancelled.cancelled() => return None,
    };
    if started.is_ok() {
        tracing::warn!(run_id = %assign.run_id, %reason, "the harness refused to resume the session; the issue continues in a new session seeded from the platform's record");
        if let Err(error) = sync::give_up_copy(
            &cx.session.meta_dir,
            &session_ref.session_id,
            session_ref.manifest_version,
        ) {
            tracing::warn!(%error, "could not record that the session's copy was given up");
        }
        attempt.notice("session_reseeded", reason).await;
    }
    Some(started)
}

async fn run(
    inner: &Arc<Inner>,
    attempt: &Arc<Attempt>,
    assign: &v1::Assign,
    mut control: mpsc::UnboundedReceiver<Control>,
) -> v1::EndReport {
    let cancelled = || {
        convert::worker_error(
            "cancelled",
            "the platform cancelled the attempt before the harness started",
            false,
        )
    };
    let spec = assign.workspace.clone().unwrap_or_default();
    let team = assign.team.clone().unwrap_or_default();
    let Some(adapter) = inner.config.adapters.get(&team.harness).cloned() else {
        return convert::worker_error(
            "no_adapter",
            "this worker has no adapter for the harness",
            false,
        );
    };
    let runtime = inner.config.runtime.clone();
    let was_here = runtime
        .paths(&WorkspaceHandle {
            key: spec.workspace_id.clone(),
        })
        .outside
        .is_dir();
    let workspace = match inner.workspace(
        &spec.workspace_id,
        WorkspaceHandle {
            key: spec.workspace_id.clone(),
        },
    ) {
        Ok(workspace) => workspace,
        Err(error) => {
            return convert::worker_error(
                "toolset",
                &format!("the toolset socket could not be opened: {error}"),
                true,
            );
        }
    };
    workspace.attach(attempt.clone());
    let lead_spec = team.lead.clone().unwrap_or_default();
    let prepare_env = git::prepare_env(
        Some(&spec),
        &team,
        &lead_spec,
        &inner.config.shim_program,
        workspace.socket(),
    );
    let reader = workspace::readers_only(&spec, &team, &lead_spec);
    let sandbox =
        reader && runtime.isolation() != IsolationLevel::Container && Seatbelt::available();
    let prepared = tokio::select! {
        prepared = git::PREPARE_ENV.scope(prepare_env, async {
            if reader {
                inner.config.preparer.prepare_reader(runtime.as_ref(), &spec, sandbox).await
                    .map(|r| (r.handle.clone(), Some(r)))
            } else {
                inner.config.preparer.prepare(runtime.as_ref(), &spec).await.map(|h| (h, None))
            }
        }) => prepared,
        () = attempt.cancelled.cancelled() => return cancelled(),
    };
    let (handle, readers) = match prepared {
        Ok(prepared) => prepared,
        Err(error) => return convert::worker_error("workspace", &error.to_string(), true),
    };
    let meta_dir = inner.config.root.join("meta").join(&spec.workspace_id);
    let scratch = meta_dir.join(READER_SCRATCH);
    if readers.is_some()
        && let Err(error) = std::fs::create_dir_all(&scratch)
    {
        return convert::worker_error(
            "workspace",
            &format!("the scratch path could not be made: {error}"),
            true,
        );
    }
    let confinement: Option<Arc<dyn Confinement>> = match &readers {
        Some(readers) if !readers.linked.is_empty() => {
            let outside = runtime.paths(&handle).outside;
            let mut guarded: Vec<PathBuf> = [
                inner.config.root.join("repos"),
                inner.config.root.join("readers"),
            ]
            .into_iter()
            .chain(outside.parent().map(Path::to_path_buf))
            .collect();
            guarded.extend(
                registered_checkouts(&inner.config.root)
                    .into_iter()
                    .map(|c| c.path),
            );
            Some(Arc::new(Seatbelt::new(
                readers.linked.clone(),
                guarded,
                vec![outside],
                scratch.clone(),
            )))
        }
        _ => inner.config.confinements.get(&team.harness).cloned(),
    };
    {
        let mut state = lock(&inner.state);
        match confinement
            .clone()
            .filter(|_| readers.as_ref().is_some_and(|r| !r.linked.is_empty()))
        {
            Some(confinement) => state
                .confined
                .insert(spec.workspace_id.clone(), confinement),
            None => state.confined.remove(&spec.workspace_id),
        };
    }
    let checkpointer = Checkpointer::new(
        meta_dir.clone(),
        runtime.paths(&handle).outside,
        &spec.workspace_id,
    );
    let checkouts = if readers.is_some() {
        v1::WorkspaceSpec {
            repositories: Vec::new(),
            ..spec.clone()
        }
    } else {
        spec.clone()
    };
    if let Err(error) = checkpointer.remember_checkouts(&checkouts) {
        tracing::warn!(%error, workspace_id = %spec.workspace_id, "could not record the workspace's checkouts");
    }
    let remote = inner
        .config
        .sessions
        .clone()
        .filter(|_| !spec.checkpoint_id.is_empty());
    let restore = match &remote {
        None => false,
        Some(_) if !was_here => {
            checkpointer.latest().as_deref() != Some(spec.checkpoint_id.as_str())
        }
        Some(remote) => {
            let checked = tokio::select! {
                checked = checkpointer.must_restore(remote.as_ref(), &spec.checkpoint_id) => checked,
                () = attempt.cancelled.cancelled() => return cancelled(),
            };
            checked.unwrap_or_else(|error| {
                tracing::warn!(%error, workspace_id = %spec.workspace_id, "could not tell whether the workspace is behind its checkpoint; keeping it");
                false
            })
        }
    };
    if restore && let Some(remote) = remote {
        let restored = tokio::select! {
            restored = checkpointer.restore(remote.as_ref(), &spec.checkpoint_id) => restored,
            () = attempt.cancelled.cancelled() => return cancelled(),
        };
        if let Err(error) = restored {
            return convert::worker_error(
                "workspace_restore",
                &format!("the workspace could not be restored: {error}"),
                true,
            );
        }
        tracing::info!(workspace_id = %spec.workspace_id, checkpoint_id = %spec.checkpoint_id, "restored the workspace from its checkpoint");
    }
    let outside = runtime.paths(&handle).outside;
    let drives = match inner.config.sessions.clone() {
        Some(remote) => tokio::select! {
            drives = drive::materialize(remote.as_ref(), &outside, &spec.repositories, &assign.drives) => drives,
            () = attempt.cancelled.cancelled() => return cancelled(),
        },
        None => None,
    };
    attempt.set_phase(v1::RunPhase::Launching, None);

    let session_ref = assign.session.clone().unwrap_or_default();
    let account_home = match inner.account_home(assign, &team.harness, adapter.as_ref()) {
        Ok(home) => home,
        Err(error) => return convert::worker_error("account_home", &error.to_string(), true),
    };
    let run_dir = meta_dir
        .join("runs")
        .join(format!("{}.{}", assign.run_id, assign.attempt));
    let git_env = match git::attempt_env(
        assign,
        &team,
        &lead_spec,
        &inner.config.shim_program,
        workspace.socket(),
        &run_dir.join("git-hooks"),
    ) {
        Ok(env) => env,
        Err(error) => {
            return convert::worker_error(
                "git",
                &format!("the git hooks could not be written: {error}"),
                true,
            );
        }
    };
    let mut process_env = git_env;
    for (name, value) in &assign.environment {
        if gremlet_core::secret_name::reserved(name).is_some() {
            tracing::warn!(
                name,
                "a secret with a name the worker sets was not given to the run"
            );
            continue;
        }
        process_env.insert(name.clone(), value.clone());
    }
    (*lock(&attempt.process_env)).clone_from(&process_env);
    let harness_runtime = runtime
        .clone()
        .for_attempt(&account_home, adapter.login_files())
        .unwrap_or_else(|| runtime.clone());
    let harness_runtime: Arc<dyn WorkspaceRuntime> = if process_env.is_empty() {
        harness_runtime
    } else {
        Arc::new(git::WithEnv {
            inner: harness_runtime,
            env: process_env,
        })
    };
    let mut session = SessionCx {
        runtime: harness_runtime,
        workspace: handle.clone(),
        workspace_root: runtime.paths(&handle).inside,
        account_home,
        meta_dir: meta_dir.clone(),
        session_key: if session_ref.session_id.is_empty() {
            assign.issue_id.clone()
        } else {
            session_ref.session_id.clone()
        },
        harness_session_id: Some(session_ref.harness_session_id.clone())
            .filter(|id| !id.is_empty()),
    };
    let existing = session.harness_session_id.is_some()
        || (!session_ref.session_id.is_empty()
            && sync::load_state(&meta_dir, &session_ref.session_id)
                .is_some_and(|state| !state.harness_session_id.is_empty()));
    let single = match &readers {
        Some(readers) => match readers.pinned.as_slice() {
            [(path, _)] => Some(path.clone()),
            _ => None,
        },
        None => workspace::single_checkout(&spec, &runtime.paths(&handle).outside),
    };
    if let Err(error) = sync::session_start(&mut session, existing, single) {
        return convert::worker_error(
            "session_start",
            &format!("the session's start could not be kept: {error}"),
            true,
        );
    }
    workspace.starts_in(session.workspace_root.clone());
    let remote = inner
        .config
        .sessions
        .clone()
        .filter(|_| !session_ref.session_id.is_empty());
    let target = Target {
        session_id: session_ref.session_id.clone(),
        run_id: assign.run_id.clone(),
        attempt: assign.attempt,
    };
    let mut reseeded = false;
    if let Some(remote) = &remote {
        attempt.set_phase(v1::RunPhase::RestoringSession, None);
        let prepared = sync::prepare_session(
            remote.as_ref(),
            adapter.as_ref(),
            &mut session,
            &target,
            session_ref.manifest_version,
            &meta_dir.join("scratch"),
            !session_ref.seed.is_empty(),
        )
        .await;
        match prepared {
            Ok(sync::Prepared::Restored {
                version, diverged, ..
            }) => {
                tracing::info!(run_id = %assign.run_id, version, diverged, "restored the session from the platform");
            }
            Ok(sync::Prepared::Local) => {}
            Ok(sync::Prepared::Reseeded { reason }) => {
                tracing::warn!(run_id = %assign.run_id, %reason, "the session could not be resumed here; the issue continues in a new session seeded from the platform's record");
                attempt.notice("session_reseeded", &reason).await;
                reseeded = true;
            }
            Err(error) => {
                return convert::worker_error(
                    "session_restore",
                    &format!("the session could not be restored: {error}"),
                    true,
                );
            }
        }
        attempt.set_phase(v1::RunPhase::Launching, None);
    }
    // With a seed, this worker does not hold the session. It starts a new one from the seed
    // without asking the harness when there is nothing to ask for: no harness session was
    // handed to it and it has none of its own, or its harness already failed to start when
    // asked to resume this one (section 6.7).
    if !reseeded && !session_ref.seed.is_empty() {
        let reason = match session.harness_session_id.as_deref() {
            None => Some(NOTHING_TO_RESUME.to_owned()),
            Some(id) => sync::unresumed(&meta_dir, &session_ref.session_id, id),
        };
        if let Some(reason) = reason {
            tracing::warn!(run_id = %assign.run_id, %reason, "there is no session to resume here; the issue continues in a new session seeded from the platform's record");
            session.harness_session_id = None;
            if let Err(error) = sync::give_up_copy(
                &meta_dir,
                &session_ref.session_id,
                session_ref.manifest_version,
            ) {
                tracing::warn!(%error, "could not record that the session's copy was given up");
            }
            attempt.notice("session_reseeded", &reason).await;
            reseeded = true;
        }
    }
    let mut live = remote.as_ref().map(|remote| {
        LiveSync::start(
            remote.clone(),
            adapter.clone(),
            session.clone(),
            target.clone(),
        )
    });
    let auto = remote.as_ref().map(|remote| {
        AutoCheckpoint::start(
            checkpointer.clone(),
            remote.clone(),
            v1::CheckpointReady {
                run_id: assign.run_id.clone(),
                attempt: assign.attempt,
                workspace_id: spec.workspace_id.clone(),
                kind: v1::CheckpointKind::Auto.into(),
                ..v1::CheckpointReady::default()
            },
            inner.config.checkpoint_interval,
        )
    });
    let mut team_cx = convert::team(&team, attempt.context.as_deref());
    let start = session
        .workspace_root
        .strip_prefix(runtime.paths(&handle).inside)
        .unwrap_or(Path::new(""))
        .to_path_buf();
    let text = match &readers {
        Some(readers) => workspace::readers_text(&spec, &readers.pinned, &start, &scratch),
        None => workspace::checkouts_text(
            &spec,
            &runtime.paths(&handle).outside,
            &start,
            &team,
            &lead_spec,
        ),
    };
    let text = match (text, drives.as_ref().map(|drives| drives.text(&start))) {
        (Some(text), Some(drives)) => Some(format!(
            "{text}

{drives}"
        )),
        (text, drives) => text.or(drives),
    };
    if let Some(text) = text {
        for instructions in std::iter::once(&mut team_cx.lead.instructions).chain(
            team_cx
                .roster
                .iter_mut()
                .map(|agent| &mut agent.instructions),
        ) {
            if !instructions.is_empty() {
                instructions.push_str("\n\n");
            }
            instructions.push_str(&text);
        }
    }
    let mut cx = RunCx {
        session: session.clone(),
        run_dir,
        team: team_cx,
        mcp_servers: vec![McpServer {
            key: TOOLSET_SERVER.into(),
            command: inner.config.shim_program.clone(),
            args: vec![
                "mcp-shim".into(),
                workspace.socket().display().to_string(),
                "--server".into(),
                TOOLSET_SERVER.into(),
            ],
        }],
        context: convert::context_spec(assign, attempt.context.as_deref()),
        confinement,
    };
    if let Err(reason) = permissions::check_server_keys(&cx.mcp_servers, TOOLSET_SERVER) {
        return convert::worker_error("mcp_servers", &reason, false);
    }
    let rules = permissions::Rules::new(
        &team.harness,
        &runtime.paths(&handle),
        runtime.isolation(),
        TOOLSET_SERVER,
    )
    .starting_in(session.workspace_root.clone());
    let mut emitted = EmittedIndex::default();
    if session.harness_session_id.is_some() {
        match adapter.backfill(&session, &EmittedIndex::default()).await {
            Ok(earlier) => {
                for event in &earlier {
                    if let Some(item) = &event.item_id {
                        emitted.insert(&event.agent, item);
                    }
                }
            }
            Err(error) => {
                tracing::warn!(%error, "could not read the items of the session's earlier runs")
            }
        }
    }
    let seed = reseeded.then_some(session_ref.seed.as_str());
    let started = tokio::select! {
        started = adapter.start(&cx, Input::Prompt(convert::input(seed, assign.input.as_ref(), attempt.context.as_deref()))) => started,
        () = attempt.cancelled.cancelled() => return cancelled(),
    };
    // A harness that refuses to resume a session another worker stored is the moved session
    // that cannot be resumed (D32, section 6.7): the issue continues here in a new session
    // seeded from the platform's record, as when the copy itself could not be restored. The
    // seed is there only when this worker does not hold the session.
    let mut may_reseed =
        !reseeded && !session_ref.seed.is_empty() && cx.session.harness_session_id.is_some();
    // Whether the harness failed, before any output, to resume a session this worker does not
    // hold. The attempt then leaves the session as it found it: it stores no copy and reports
    // no harness session, either of which would make this worker the one that holds it.
    let mut unresumed = false;
    let started = match started {
        Err(gremlet_harness::Error::ResumeRefused(reason)) if may_reseed => {
            may_reseed = false;
            match start_seeded(
                adapter.as_ref(),
                attempt,
                assign,
                &session_ref,
                &mut cx,
                &reason,
            )
            .await
            {
                Some(Ok(harness)) => {
                    session.harness_session_id = None;
                    if let Some(live) = live.take() {
                        live.stop().await;
                    }
                    Ok(harness)
                }
                Some(Err(error)) => Err(error),
                None => return cancelled(),
            }
        }
        // A start that fails without naming a refusal may be one all the same: not every
        // harness's refusal is known. The attempt ends as a launch failure that may pass, and
        // the next one on this worker starts from the seed instead of asking again.
        Err(error) if may_reseed => {
            note_unresumed(&cx.session, &session_ref, &error.to_string());
            Err(error)
        }
        started => started,
    };
    let mut harness: Box<dyn HarnessSession> = match started {
        Ok(session) => session,
        Err(error) => return convert::worker_error("launch", &error.to_string(), true),
    };
    attempt.set_phase(v1::RunPhase::Running, None);
    let mut outputs = harness.events();
    let max_duration = assign
        .caps
        .and_then(|c| c.max_duration)
        .and_then(|d| Duration::try_from(d).ok())
        .filter(|d| !d.is_zero());
    let deadline =
        tokio::time::sleep(max_duration.unwrap_or(Duration::from_secs(u64::from(u32::MAX))));
    tokio::pin!(deadline);
    let allowance = assign.allowance.unwrap_or_default();
    let limited = allowance.tokens.is_some() || allowance.run_seconds.is_some();
    let begun = Instant::now();
    let mut tokens_used: u64 = 0;
    let mut over_budget = false;
    let mut budget_tick = tokio::time::interval(Duration::from_secs(1));
    let mut report: Option<EndReport> = None;
    let mut control_open = true;
    loop {
        tokio::select! {
            output = outputs.next() => {
                let Some(output) = output else { break };
                // The same refusal from a harness that only says so once its process is up:
                // its first and only word is that it will not resume the session.
                if may_reseed
                    && let AdapterOutput::Ended(end) = &output
                    && let EndReason::HarnessError { code, message, .. } = &end.reason
                    && code == RESUME_REFUSED
                {
                    may_reseed = false;
                    let _ = harness.shutdown(SHUTDOWN_GRACE).await;
                    match start_seeded(adapter.as_ref(), attempt, assign, &session_ref, &mut cx, message).await {
                        Some(Ok(next)) => {
                            harness = next;
                            outputs = harness.events();
                            session.harness_session_id = None;
                            if let Some(live) = live.take() {
                                live.stop().await;
                            }
                            continue;
                        }
                        Some(Err(error)) => {
                            tracing::warn!(run_id = %attempt.key.0, %error, "a new session could not be started after the harness refused to resume");
                        }
                        None => {}
                    }
                }
                // The same failure from a harness that is up before it says so: its first and
                // only word is an error that names no refusal.
                if may_reseed
                    && let AdapterOutput::Ended(end) = &output
                    && let EndReason::HarnessError { message, .. } = &end.reason
                {
                    note_unresumed(&cx.session, &session_ref, message);
                    unresumed = true;
                    if let Some(live) = live.take() {
                        live.stop().await;
                    }
                }
                may_reseed = false;
                if let AdapterOutput::Event(event) = &output
                    && let EventKind::Usage(usage) = &event.kind
                {
                    let requested = team
                        .lead
                        .as_ref()
                        .map(|lead| lead.model.as_str())
                        .unwrap_or("");
                    // A subagent reports the model its roster entry names, which is its own to
                    // choose; only the lead is held to the model the team set.
                    if event.agent.is_lead()
                        && !requested.is_empty()
                        && let Some(reported) = &usage.model
                        && reported != requested
                    {
                        let notice = format!(
                            "the harness ran {reported} instead of {requested}, so the run was stopped"
                        );
                        attempt.notice("model_unavailable", &notice).await;
                        let _ = harness.shutdown(SHUTDOWN_GRACE).await;
                        report = Some(EndReport {
                            reason: EndReason::HarnessError {
                                code: "model_unavailable".into(),
                                message: format!(
                                    "the harness reported {reported}, not {requested}; Gremlet does not \
                                     fall back to another model"
                                ),
                                retryable: false,
                            },
                            harness_session_id: String::new(),
                            usage: Default::default(),
                        });
                        break;
                    }
                    tokens_used = tokens_used
                        .saturating_add(usage.input_tokens)
                        .saturating_add(usage.cached_input_tokens)
                        .saturating_add(usage.output_tokens);
                }
                if matches!(output, AdapterOutput::Event(_)) {
                    if let Some(live) = &live {
                        live.touch();
                    }
                    if let Some(auto) = &auto {
                        auto.touch();
                    }
                }
                if let Some(ended) = output_to_spool(inner, attempt, &rules, output, &mut emitted).await {
                    report = Some(ended);
                    break;
                }
            }
            command = control.recv(), if control_open => {
                match command {
                    Some(command) => apply(attempt, harness.as_mut(), command).await,
                    None => control_open = false,
                }
            }
            () = &mut deadline, if max_duration.is_some() => {
                tracing::info!(run_id = %attempt.key.0, "the attempt reached its maximum duration");
                attempt.notice("max_duration", "the run reached its maximum duration and was stopped").await;
                let _ = harness.shutdown(SHUTDOWN_GRACE).await;
            }
            _ = budget_tick.tick(), if limited && !over_budget => {}
        }
        if limited && !over_budget && inner.link().is_none() {
            let spent = allowance.tokens.is_some_and(|tokens| tokens_used >= tokens)
                || allowance
                    .run_seconds
                    .is_some_and(|seconds| begun.elapsed().as_secs() >= seconds);
            if spent {
                over_budget = true;
                tracing::info!(run_id = %attempt.key.0, "the attempt used its budget allowance while disconnected");
                attempt.notice("budget_allowance", "the run used what its budget allowed while the worker was disconnected and was stopped").await;
                let _ = harness.shutdown(SHUTDOWN_GRACE).await;
            }
        }
    }
    attempt.set_phase(v1::RunPhase::Ending, None);
    let mut report = report.unwrap_or_else(|| EndReport {
        reason: EndReason::HarnessError {
            code: "process_exited".into(),
            message: "the harness's stream ended without an end report".into(),
            retryable: true,
        },
        harness_session_id: String::new(),
        usage: Default::default(),
    });
    if may_reseed && let EndReason::HarnessError { message, .. } = &report.reason {
        note_unresumed(&cx.session, &session_ref, message);
        unresumed = true;
    }
    if unresumed {
        report.harness_session_id.clear();
    }
    let mut backfill_cx = session.clone();
    if !report.harness_session_id.is_empty() {
        backfill_cx.harness_session_id = Some(report.harness_session_id.clone());
    }
    if !*lock(&attempt.discarded) {
        match adapter.backfill(&backfill_cx, &emitted).await {
            Ok(events) => {
                for event in events {
                    let (kind, payload) = convert::kind_and_payload(&event.kind);
                    let item = event.item_id.clone().unwrap_or_default();
                    attempt
                        .push(
                            &kind,
                            &convert::agent_id(&event.agent),
                            &item,
                            true,
                            &payload,
                        )
                        .await;
                }
            }
            Err(error) => tracing::warn!(%error, "could not backfill from the session files"),
        }
    }
    if let Err(error) = harness.shutdown(SHUTDOWN_GRACE).await {
        tracing::warn!(%error, "could not shut the harness down");
    }
    if let Some(live) = live {
        live.stop().await;
    }
    if let Some(auto) = auto {
        auto.stop().await;
    }
    sync::with_one_busy_deadline(async {
        if let Some(remote) = &remote
            && !*lock(&attempt.discarded)
        {
            final_sync(
                remote.as_ref(),
                adapter.as_ref(),
                (!unresumed).then_some(&backfill_cx),
                &target,
                &checkpointer,
                &spec.workspace_id,
            )
            .await;
        }
        if readers.is_none()
            && !*lock(&attempt.discarded)
            && let Some(sessions) = inner.config.sessions.clone()
        {
            changes::report(
                sessions.as_ref(),
                &runtime.paths(&handle).outside,
                &spec,
                &assign.run_id,
                assign.attempt,
            )
            .await;
        }
        if let (Some(drives), Some(sessions)) = (&drives, inner.config.sessions.clone())
            && !*lock(&attempt.discarded)
        {
            drive::write_back(
                sessions.as_ref(),
                &runtime.paths(&handle).outside,
                drives,
                &assign.run_id,
                assign.attempt,
            )
            .await;
        }
    })
    .await;
    convert::end_report(&report)
}

/// The sync a run ends with, before the worker reports it ended (section 6.2), and the run-end
/// checkpoint of its workspace (section 6.5). Without `session` only the checkpoint is taken:
/// the harness did not run the session, and this worker has nothing of it to store.
async fn final_sync(
    remote: &dyn SessionRemote,
    adapter: &dyn HarnessAdapter,
    session: Option<&SessionCx>,
    target: &Target,
    checkpointer: &Checkpointer,
    workspace_id: &str,
) {
    if let Some(cx) = session {
        match sync::sync_session(remote, adapter, cx, target).await {
            Ok(_) => {
                if let Err(error) = sync::mark_synced(&cx.meta_dir, &target.session_id) {
                    tracing::warn!(%error, "could not record the final session sync");
                }
            }
            Err(error) => {
                tracing::warn!(%error, run_id = %target.run_id, "the final session sync failed")
            }
        }
    }
    let ready = v1::CheckpointReady {
        run_id: target.run_id.clone(),
        attempt: target.attempt,
        workspace_id: workspace_id.to_owned(),
        kind: v1::CheckpointKind::RunEnd.into(),
        ..v1::CheckpointReady::default()
    };
    if let Err(error) = checkpointer.store(remote, ready).await {
        tracing::warn!(%error, run_id = %target.run_id, "the run-end checkpoint failed");
    }
}

/// Spool one output of the harness, or return its end report.
async fn output_to_spool(
    inner: &Inner,
    attempt: &Attempt,
    rules: &permissions::Rules,
    output: AdapterOutput,
    emitted: &mut EmittedIndex,
) -> Option<EndReport> {
    match output {
        AdapterOutput::Event(event) => {
            if let Some(item) = &event.item_id {
                emitted.insert(&event.agent, item);
            }
            let (kind, mut payload) = convert::kind_and_payload(&event.kind);
            if let Some(comment_id) = comment_for(attempt, &event.kind)
                && let Some(object) = payload.as_object_mut()
            {
                object.insert("comment_id".into(), Value::String(comment_id));
            }
            let item = event.item_id.clone().unwrap_or_default();
            if let Some(held) = attempt.release(&convert::agent_id(&event.agent), &item) {
                send_delta(inner, attempt, &held);
            }
            attempt
                .push(
                    &kind,
                    &convert::agent_id(&event.agent),
                    &item,
                    event.backfilled,
                    &payload,
                )
                .await;
            None
        }
        AdapterOutput::Delta(delta) => {
            if let Some(delta) = attempt.scrub_delta(delta) {
                send_delta(inner, attempt, &delta);
            }
            None
        }
        AdapterOutput::Permission(request) => {
            let mut asked = Map::new();
            asked.insert("tool".into(), json!(request.tool));
            asked.insert(
                "agent".into(),
                json!(match &request.agent {
                    AgentRef::Subagent {
                        handle: Some(handle),
                        ..
                    } => handle.clone(),
                    agent => convert::agent_id(agent),
                }),
            );
            if let Some(target) = rules.target(&request.tool, &request.input) {
                asked.insert("target".into(), target);
            }
            if let Some(ruling) = rules.decide(&request.tool, &request.input) {
                let (kind, mut payload) =
                    convert::kind_and_payload(&EventKind::PermissionDecided {
                        id: request.id.clone(),
                        decision: ruling.decision.clone(),
                    });
                if let Some(object) = payload.as_object_mut() {
                    object.extend(asked);
                    object.insert("decided_by".into(), json!("rule"));
                    object.insert("rule".into(), json!(ruling.rule));
                }
                attempt
                    .push(
                        &kind,
                        &convert::agent_id(&request.agent),
                        "",
                        false,
                        &payload,
                    )
                    .await;
                attempt.send_control(Control::Permission {
                    id: request.id.0,
                    decision: ruling.decision,
                });
                return None;
            }
            let frame = v1::PermissionRequest {
                run_id: attempt.key.0.clone(),
                attempt: attempt.key.1,
                request_id: request.id.0.clone(),
                agent_id: convert::agent_id(&request.agent),
                tool: request.tool.clone(),
                input_json: serde_json::to_vec(&attempt.scrubbed(&request.input))
                    .unwrap_or_default(),
            };
            lock(&attempt.permissions).insert(
                request.id.0,
                PendingPermission {
                    request: frame.clone(),
                    asked,
                },
            );
            inner
                .send(worker_frame::Frame::PermissionRequest(frame))
                .await;
            None
        }
        AdapterOutput::Ended(report) => {
            for held in attempt.release_all() {
                send_delta(inner, attempt, &held);
            }
            Some(report)
        }
    }
}

/// Send a streaming piece to the platform while connected. Pieces are never stored, so one
/// produced while disconnected is dropped; the item's complete event carries all of it.
fn send_delta(inner: &Inner, attempt: &Attempt, delta: &Delta) {
    if let Some(link) = inner.link() {
        let batch = v1::DeltaBatch {
            run_id: attempt.key.0.clone(),
            attempt: attempt.key.1,
            deltas: vec![convert::delta(delta)],
        };
        let _ = link.tx.try_send(worker_frame::Frame::DeltaBatch(batch));
    }
}

/// The comment a steer or interrupt came from, for its `input` and `steer.accepted` events.
fn comment_for(attempt: &Attempt, kind: &EventKind) -> Option<String> {
    let mut delivered = lock(&attempt.delivered);
    let (text, consume) = match kind {
        EventKind::SteerAccepted { text } => (text, true),
        EventKind::Input {
            source: InputSource::Steer,
            text,
        } => (text, false),
        EventKind::Input {
            source: InputSource::Interrupt,
            text,
        } => (text, true),
        _ => return None,
    };
    let index = delivered.iter().position(|(t, _, _)| t == text)?;
    let comment = delivered[index].1.clone();
    if consume {
        delivered.remove(index);
    }
    Some(comment).filter(|c| !c.is_empty())
}

async fn apply(attempt: &Attempt, harness: &mut dyn HarnessSession, command: Control) {
    match command {
        Control::Deliver {
            text,
            mode,
            comment_id,
        } => {
            lock(&attempt.delivered).push_back((text.clone(), comment_id.clone(), mode));
            match harness.deliver(Message { text: text.clone() }, mode).await {
                Ok(Delivery::Accepted) => {}
                Ok(Delivery::NotRunning) => {
                    lock(&attempt.delivered).retain(|(t, c, _)| !(t == &text && c == &comment_id));
                    attempt.notice("deliver_not_running", &comment_id).await;
                }
                Err(error) => {
                    tracing::warn!(%error, "could not deliver a message");
                    lock(&attempt.delivered).retain(|(t, c, _)| !(t == &text && c == &comment_id));
                    attempt.notice("deliver_failed", &comment_id).await;
                }
            }
        }
        Control::Permission { id, decision } => {
            if let Err(error) = harness.answer_permission(PermissionId(id), decision).await {
                tracing::warn!(%error, "could not answer a permission request");
            }
        }
        Control::Shutdown { grace } => {
            if let Err(error) = harness.shutdown(grace).await {
                tracing::warn!(%error, "could not stop the harness");
            }
        }
    }
}
#[cfg(test)]
mod scrub_tests {
    use super::{SCRUB_MIN_BYTES, scrub, scrub_piece};
    use serde_json::json;

    fn secrets() -> Vec<(String, String)> {
        vec![(
            "ask-marker-0123456789".to_owned(),
            "[secret CACHE_PASSWORD]".to_owned(),
        )]
    }

    /// Streams `pieces` through the scrubber as one item: what goes out after each piece, and
    /// what the item's end releases.
    fn stream(pieces: &[&str]) -> (Vec<String>, String) {
        let mut held = String::new();
        let sent = pieces
            .iter()
            .map(|piece| {
                let (now, hold) = scrub_piece(&held, piece, &secrets());
                held = hold;
                now
            })
            .collect();
        (sent, held)
    }

    #[test]
    fn us_17_2_a_secret_split_across_streaming_pieces_never_goes_out() {
        let (sent, held) = stream(&["the password is ask-mar", "ker-0123456789, keep it"]);
        assert_eq!(
            sent,
            ["the password is ", "[secret CACHE_PASSWORD], keep it"]
        );
        assert_eq!(held, "");
        let (sent, held) = stream(&["ask-", "marker-01234", "56789"]);
        assert_eq!(sent, ["", "", "[secret CACHE_PASSWORD]"]);
        assert_eq!(held, "");
    }

    #[test]
    fn us_17_2_text_held_as_the_start_of_a_secret_all_goes_out_when_it_is_not_one() {
        let pieces = [
            "call ask-ma",
            "rk",
            "et if you can; then ask-",
            "",
            "x and a",
        ];
        let (sent, held) = stream(&pieces);
        assert_eq!(
            sent,
            [
                "call ",
                "",
                "ask-market if you can; then ",
                "",
                "ask-x and "
            ]
        );
        assert_eq!(held, "a", "only the start of a secret is held");
        assert_eq!(sent.concat() + &held, pieces.concat(), "no text is lost");
        let (sent, held) = stream(&["ordinary text, nothing held"]);
        assert_eq!(sent, ["ordinary text, nothing held"]);
        assert_eq!(held, "");
    }

    #[test]
    fn us_17_2_a_piece_cut_inside_a_character_is_held_on_a_character_boundary() {
        let secrets = vec![("pässwörd-value".to_owned(), "[secret P]".to_owned())];
        let (now, held) = scrub_piece("", "x pä", &secrets);
        assert_eq!((now.as_str(), held.as_str()), ("x ", "pä"));
        let (now, held) = scrub_piece(&held, "sswörd-value!", &secrets);
        assert_eq!((now.as_str(), held.as_str()), ("[secret P]!", ""));
    }

    #[test]
    fn tmw_147_every_occurrence_of_a_secret_in_an_event_is_replaced_by_its_name() {
        let secrets = vec![
            (
                "issue-value-0000000002".to_owned(),
                "[secret DEPLOY_TOKEN]".to_owned(),
            ),
            (
                "ghs_brokered1234".to_owned(),
                "[secret git-credential]".to_owned(),
            ),
        ];
        let mut event = json!({
            "output": "token=issue-value-0000000002\npassword=ghs_brokered1234\n",
            "input": {"command": "curl -H 'x: issue-value-0000000002'", "issue-value-0000000002": 1},
            "lines": ["a ghs_brokered1234 b", 7, null],
        });
        scrub(&mut event, &secrets);
        assert_eq!(
            event,
            json!({
                "output": "token=[secret DEPLOY_TOKEN]\npassword=[secret git-credential]\n",
                "input": {"command": "curl -H 'x: [secret DEPLOY_TOKEN]'", "[secret DEPLOY_TOKEN]": 1},
                "lines": ["a [secret git-credential] b", 7, null],
            })
        );
        assert_eq!(SCRUB_MIN_BYTES, 8);
    }
}
