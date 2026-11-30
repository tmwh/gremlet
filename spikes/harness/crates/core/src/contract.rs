//! First draft of the adapter contract of docs/architecture.md section 3.3.
//!
//! Differences from the document's text are marked `SPIKE:` and are collected in
//! docs/research/spike-results.md.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::Result;
use async_trait::async_trait;
use futures::stream::BoxStream;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One implementation per harness. Stateless; all state is in the arguments.
#[async_trait]
pub trait HarnessAdapter: Send + Sync {
    /// Name, the version this adapter is tested against, and capability flags (section 3.4).
    fn descriptor(&self) -> HarnessDescriptor;

    /// Find the harness binary and report its version.
    async fn probe(&self, host: &Host) -> Result<Installation>;

    /// Is this account home signed in, as whom, on what plan, with what limit state?
    /// Must not read or return credential material, and must not spend a model turn.
    async fn account_status(&self, host: &Host, account: &Account) -> Result<AccountStatus>;

    /// The command a member runs in the sign-in terminal for this account home.
    fn login_command(&self, host: &Host, account: &Account) -> Result<ProcessSpec>;

    /// Which files under the account home and the session's meta directory make up this session.
    /// SPIKE: fallible and resolved to concrete files, because two harnesses need a directory scan.
    fn session_layout(&self, cx: &SessionCx) -> Result<SessionLayout>;

    /// Place a restored bundle so that the harness can resume it at cx.workspace_root, using the
    /// harness's own relocation facility. Returns the session id to resume and what was rewritten.
    async fn import_session(&self, cx: &SessionCx, bundle: &Bundle) -> Result<ImportReport>;

    /// Start the harness for one run attempt: a new session if cx.session.harness_session_id is
    /// None, otherwise a resume. Writes roster, MCP, instruction, and permission configuration first.
    async fn start(&self, cx: &RunCx, input: Input) -> Result<Box<dyn HarnessSession>>;

    /// Read the session files and return events for records not yet emitted (section 11.1).
    async fn backfill(&self, cx: &SessionCx, emitted: &EmittedIndex) -> Result<Vec<Event>>;
}

/// One running harness process.
#[async_trait]
pub trait HarnessSession: Send {
    /// Normalized events and deltas, permission requests, and finally exactly one Ended.
    /// SPIKE: an owned stream that is taken once. The document's `BoxStream<'_, _>` borrows the
    /// session mutably, which makes it impossible to deliver or interrupt while reading events.
    fn events(&mut self) -> BoxStream<'static, AdapterOutput>;

    /// Hand a message to the running session.
    /// Steer: read after the current step, turn continues. Interrupt: stop the step, then read.
    async fn deliver(&mut self, message: Message, mode: DeliverMode) -> Result<Delivery>;

    /// Stop the current step without a new message.
    async fn interrupt(&mut self) -> Result<()>;

    async fn answer_permission(&mut self, request: PermissionId, decision: PermissionDecision) -> Result<()>;

    /// Ask the process to exit cleanly; kill the process group after the grace period.
    async fn shutdown(&mut self, grace: Duration) -> Result<()>;

    /// SPIKE: the process id, so that a test can kill the harness the way a crash would.
    fn pid(&self) -> Option<u32>;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HarnessDescriptor {
    pub name: String,
    /// The exact version the spike pins.
    pub tested_version: String,
    pub capabilities: Capabilities,
    /// Providers this harness is the official client of (section 10.4, rule 8).
    pub official_client_of: Vec<String>,
}

/// Section 3.4. Free-text values where the document's table has a qualifier.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Capabilities {
    pub text_deltas: bool,
    pub reasoning: String,
    pub steer: String,
    pub interrupt: bool,
    pub subagent_events: String,
    pub subagent_model: bool,
    pub subagent_tools: String,
    pub permission_prompts: String,
    pub sandbox: String,
    pub cost_reported: bool,
    pub limit_report: String,
    pub relocation: String,
}

/// SPIKE: stands in for the workspace runtime of section 7.1. The base environment is the whole
/// environment a harness process gets, apart from what its adapter adds (section 7.6).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Host {
    pub os: String,
    pub user: String,
    pub home: PathBuf,
    pub base_env: BTreeMap<String, String>,
    /// Values that must never reach a log (API keys). Replaced in everything the spike writes.
    #[serde(skip)]
    pub secrets: Vec<Secret>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Installation {
    pub program: PathBuf,
    pub version: String,
}

#[derive(Clone, Default)]
pub struct Secret(pub String);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

#[derive(Debug, Clone)]
pub enum Credential {
    /// The login the member created in the account home with the harness's own sign-in.
    Subscription { provider: String },
    /// Delivered for one attempt and handed to the harness process; never written to the home.
    ApiKey { provider: String, key: Secret },
}

impl Credential {
    pub fn provider(&self) -> &str {
        match self {
            Credential::Subscription { provider } | Credential::ApiKey { provider, .. } => provider,
        }
    }
    pub fn is_api_key(&self) -> bool {
        matches!(self, Credential::ApiKey { .. })
    }
}

/// One account on one worker: the directory Gremlet passes as the harness's config root.
#[derive(Debug, Clone)]
pub struct Account {
    pub label: String,
    pub home: PathBuf,
    pub credential: Credential,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AccountStatus {
    pub signed_in: bool,
    /// Who, in a form safe to show (an email or account label). Never a token.
    pub identity_hint: Option<String>,
    pub plan: Option<String>,
    pub limits: Vec<LimitWindow>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LimitWindow {
    pub name: String,
    pub used_fraction: Option<f64>,
    pub resets_at: Option<String>,
    pub status: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProcessSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Added to the host's base environment.
    pub env: BTreeMap<String, String>,
    pub cwd: Option<PathBuf>,
}

impl ProcessSpec {
    /// A copy-and-paste shell line. Environment values are shown, so never put a secret in `env`
    /// of a spec that is displayed.
    pub fn shell_line(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        for (k, v) in &self.env {
            parts.push(format!("{k}={}", shell_quote(v)));
        }
        parts.push(shell_quote(&self.program.to_string_lossy()));
        parts.extend(self.args.iter().map(|a| shell_quote(a)));
        parts.join(" ")
    }
}

pub fn shell_quote(s: &str) -> String {
    if !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_./=:@%+,".contains(c)) {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

/// Everything that identifies one session (one issue of one team) on one worker.
#[derive(Debug, Clone)]
pub struct SessionCx {
    pub host: Host,
    pub workspace_root: PathBuf,
    pub account: Account,
    /// Gremlet-owned directory for this session, outside the workspace and the account home.
    pub meta_dir: PathBuf,
    /// Gremlet's stable key for the session. Adapters use it wherever the harness would otherwise
    /// derive a key from the working directory.
    pub session_key: String,
    pub harness_session_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BundleRoot {
    AccountHome,
    Meta,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BundleFile {
    pub root: BundleRoot,
    /// Path relative to the root.
    pub rel: PathBuf,
    /// Line-delimited: the sync cuts it at the last newline.
    pub line_delimited: bool,
    /// The harness only ever appends to it (an efficiency claim the spike checks, section 6.2).
    pub append_only: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SessionLayout {
    pub files: Vec<BundleFile>,
    /// Stores the harness keeps for this session that are deliberately not in the bundle.
    pub left_out: Vec<String>,
}

/// Where a bundle was written. Section 6.4's `Origin`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Origin {
    pub machine: String,
    pub os: String,
    pub user: String,
    pub home: PathBuf,
    pub workspace_root: PathBuf,
    pub account_home: PathBuf,
    pub meta_dir: PathBuf,
    pub harness: String,
    pub harness_version: String,
    pub harness_session_id: String,
    pub session_key: String,
}

/// An exported bundle, extracted: `<dir>/files/<root>/<rel>` and `<dir>/manifest.json`.
#[derive(Debug, Clone)]
pub struct Bundle {
    pub dir: PathBuf,
    pub origin: Origin,
    pub files: Vec<BundleFile>,
}

impl Bundle {
    pub fn path_of(&self, file: &BundleFile) -> PathBuf {
        let root = match file.root {
            BundleRoot::AccountHome => "account_home",
            BundleRoot::Meta => "meta",
        };
        self.dir.join("files").join(root).join(&file.rel)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ImportReport {
    pub harness_session_id: String,
    /// Everything that was rewritten to make the session resumable here, and by whom
    /// (the harness's own facility, or the adapter). Section 17.1, S6.
    pub rewritten: Vec<String>,
    pub not_carried: Vec<String>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RosterAgent {
    pub handle: String,
    pub description: String,
    pub instructions: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// Allow-list of tools in the harness's own names; None means the harness default.
    pub tools: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TeamSnapshot {
    pub lead_instructions: String,
    pub roster: Vec<RosterAgent>,
}

/// The stdio command of the injected MCP server (section 9.3). Always named `gremlet`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShimSpec {
    pub command: PathBuf,
    pub args: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    /// The harness asks and the worker answers (section 3.8). The design's only mode.
    Ask,
    /// SPIKE: the harness's own "never ask" mode, to tell a permission problem from another one.
    Bypass,
}

#[derive(Debug, Clone)]
pub struct RunCx {
    pub session: SessionCx,
    /// Per-attempt directory outside the workspace: roster files, MCP configuration, native logs.
    pub run_dir: PathBuf,
    pub team: TeamSnapshot,
    pub shim: Option<ShimSpec>,
    pub permission: PermissionMode,
    pub model: String,
    pub effort: Option<String>,
    /// SPIKE: section 20 context delivery, for S10 and S11. The default changes nothing.
    pub context: ContextSpec,
}

/// SPIKE: the part of a compiled context bundle (section 20.5) that S10 and S11 exercise.
#[derive(Debug, Clone, Default)]
pub struct ContextSpec {
    /// Path triggers to deliver through the harness's native mechanism (section 20.6).
    pub triggers: Vec<PathTrigger>,
    /// The command a tool hook runs to match a tool's paths against the triggers
    /// (`spike-shim context-hook`).
    pub hook_program: Option<PathBuf>,
    pub native_files: NativeFiles,
    /// Roster handles whose native instruction files are hidden with the per-subagent switch.
    pub hide_native_for: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeFiles {
    /// What S1 to S8 run with.
    #[default]
    AsBefore,
    /// The harness's switch that keeps native instruction files out of the session.
    Hide,
    /// Native instruction files explicitly admitted for the lead.
    Admit,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PathTrigger {
    pub key: String,
    /// Globs relative to the workspace root.
    pub globs: Vec<String>,
    pub text: String,
}

#[derive(Debug, Clone)]
pub enum Input {
    Prompt(String),
}

#[derive(Debug, Clone)]
pub struct Message {
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliverMode {
    Steer,
    Interrupt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    Accepted,
    NotRunning,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PermissionId(pub String);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "decision")]
pub enum PermissionDecision {
    Allow,
    Deny { message: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "output")]
pub enum AdapterOutput {
    Event(Event),
    Delta(Delta),
    Permission(PermissionRequest),
    Ended(EndReport),
}

/// Who produced an event: the lead, or one subagent instance.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "who")]
pub enum AgentRef {
    Lead,
    Subagent {
        /// The harness's own reference to this subagent instance.
        native_ref: String,
        /// The roster handle it was started from, when the harness says.
        handle: Option<String>,
    },
}

impl AgentRef {
    pub fn is_lead(&self) -> bool {
        matches!(self, AgentRef::Lead)
    }
    pub fn handle(&self) -> Option<&str> {
        match self {
            AgentRef::Lead => None,
            AgentRef::Subagent { handle, .. } => handle.as_deref(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Event {
    pub agent: AgentRef,
    /// Groups the events and deltas of one item; pairs a tool call with its result.
    pub item_id: Option<String>,
    /// True when the record came from the session files and not from the live stream.
    #[serde(default)]
    pub backfilled: bool,
    #[serde(flatten)]
    pub kind: EventKind,
}

/// Section 11.1, the kinds an adapter emits.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum EventKind {
    #[serde(rename = "input")]
    Input { source: String, text: String },
    #[serde(rename = "message")]
    Message {
        text: String,
        #[serde(rename = "final")]
        is_final: bool,
    },
    #[serde(rename = "reasoning")]
    Reasoning { text: String },
    #[serde(rename = "tool.call")]
    ToolCall { name: String, origin: String, input: Value },
    #[serde(rename = "tool.result")]
    ToolResult { status: String, output: String },
    #[serde(rename = "subagent.started")]
    SubagentStarted { handle: Option<String>, native_ref: String, task: Option<String> },
    #[serde(rename = "subagent.ended")]
    SubagentEnded { native_ref: String, result: Option<String> },
    #[serde(rename = "permission.requested")]
    PermissionRequested { id: PermissionId, tool: String, input: Value },
    #[serde(rename = "permission.decided")]
    PermissionDecided { id: PermissionId, decision: PermissionDecision },
    #[serde(rename = "steer.accepted")]
    SteerAccepted { text: String },
    #[serde(rename = "usage")]
    Usage(Usage),
    #[serde(rename = "limit")]
    Limit(LimitWindow),
    #[serde(rename = "notice")]
    Notice { level: String, code: String, text: String },
    #[serde(rename = "raw")]
    Raw { native_type: String, native: Value },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Usage {
    pub model: Option<String>,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_input_tokens: u64,
    pub cost_usd: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UsageTotals {
    pub model_requests: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_input_tokens: u64,
    pub cost_usd: Option<f64>,
}

impl UsageTotals {
    pub fn add(&mut self, u: &Usage) {
        self.model_requests += 1;
        self.input_tokens += u.input_tokens;
        self.output_tokens += u.output_tokens;
        self.cached_input_tokens += u.cached_input_tokens;
        if let Some(c) = u.cost_usd {
            self.cost_usd = Some(self.cost_usd.unwrap_or(0.0) + c);
        }
    }
    pub fn merge(&mut self, o: &UsageTotals) {
        self.model_requests += o.model_requests;
        self.input_tokens += o.input_tokens;
        self.output_tokens += o.output_tokens;
        self.cached_input_tokens += o.cached_input_tokens;
        if let Some(c) = o.cost_usd {
            self.cost_usd = Some(self.cost_usd.unwrap_or(0.0) + c);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeltaKind {
    Text,
    Reasoning,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Delta {
    pub agent: AgentRef,
    pub item_id: Option<String>,
    pub kind: DeltaKind,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PermissionRequest {
    pub id: PermissionId,
    pub agent: AgentRef,
    pub tool: String,
    pub input: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "reason")]
pub enum EndReason {
    Completed,
    Interrupted,
    Limit { resets_at: Option<String> },
    AuthRequired,
    ContextOverflow,
    HarnessError { code: String, message: String, retryable: bool },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EndReport {
    pub reason: EndReason,
    pub harness_session_id: String,
    pub usage: UsageTotals,
}

/// What the stream already carried: item ids per agent, so that backfill returns only the rest.
#[derive(Debug, Clone, Default)]
pub struct EmittedIndex {
    pub items: BTreeSet<(String, String)>,
}

impl EmittedIndex {
    pub fn key(agent: &AgentRef) -> String {
        match agent {
            AgentRef::Lead => "lead".to_string(),
            AgentRef::Subagent { native_ref, .. } => native_ref.clone(),
        }
    }
    pub fn insert(&mut self, agent: &AgentRef, item_id: &str) {
        self.items.insert((Self::key(agent), item_id.to_string()));
    }
    pub fn contains(&self, agent: &AgentRef, item_id: &str) -> bool {
        self.items.contains(&(Self::key(agent), item_id.to_string()))
    }
}
