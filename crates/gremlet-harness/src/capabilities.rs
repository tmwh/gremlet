use serde::{Deserialize, Serialize};

/// What an adapter returns from [`HarnessAdapter::descriptor`](crate::HarnessAdapter::descriptor).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessDescriptor {
    pub name: String,
    /// The harness versions this adapter is tested against, as a semver requirement (`=2.1.286`).
    pub tested_versions: String,
    pub capabilities: Capabilities,
}

/// The capability flags of section 3.4, and the context flags section 20.6 adds. The platform
/// and the clients adapt to these instead of assuming; the team page and the roster editor show
/// them (sections 3.10 and 20.6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    pub text_deltas: bool,
    pub reasoning: Reasoning,
    pub steer: Steer,
    pub interrupt: bool,
    pub subagent_events: SubagentEvents,
    pub subagent_model: bool,
    pub subagent_tools: SubagentTools,
    /// The task a lead gives a subagent is readable; when false, `subagent.started` carries
    /// `brief: unavailable` and the interface says so where the brief would be (D38).
    pub subagent_brief: bool,
    pub permission_prompts: PermissionPrompts,
    pub sandbox: Sandbox,
    pub cost_reported: bool,
    pub limit_report: LimitReport,
    pub relocation: Relocation,
    /// Index rules are delivered through the harness's own skill or rule listing.
    pub context_index_native: bool,
    pub context_path_trigger: PathTriggerDelivery,
    pub native_files_hide: NativeFilesHide,
    /// What the harness tells and allows about compacting a session (D69, spike S14).
    pub compaction: CompactionSupport,
    /// The harness fetches a web page with a tool of its own. Where it does not, the worker
    /// answers `web_fetch` in the toolset instead (section 9.9).
    pub native_fetch: bool,
    /// What the interface states plainly about this harness, beyond the flags above, in words a
    /// member reads on the team page (sections 3.10 and 20.6).
    pub stated_limits: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reasoning {
    None,
    /// Provider-written summaries only.
    Summaries,
    /// Readable thinking blocks, which the provider may summarize.
    Readable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Steer {
    None,
    /// Delivered after the running tool finishes, with its result.
    AfterRunningTool,
    /// Delivered inside the running turn at the next step boundary.
    InTurn,
    /// Delivered at once; a long running tool is moved to the background.
    BackgroundsRunningTool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubagentEvents {
    None,
    /// Live in the stream and attributed to the subagent instance.
    LiveAttributed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubagentTools {
    None,
    /// Built-in tools only; MCP tools are always available.
    BuiltinOnly,
    /// Whole tool groups switched off per subagent.
    FeatureGroups,
    /// Allow and deny lists, including per-subagent MCP servers.
    AllowAndDeny,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionPrompts {
    None,
    LeadOnly,
    LeadAndSubagents,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sandbox {
    None,
    NotExamined,
    /// An operating-system sandbox with read-only, workspace-write, and full-access modes.
    OperatingSystem,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LimitReport {
    None,
    /// Readable on demand without spending a model turn.
    OnDemand,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Relocation {
    /// The harness resumes a moved session itself.
    Native,
    /// A moved issue starts a seeded session (section 6.7).
    Seeded,
}

/// How a path-triggered rule reaches the model (section 20.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PathTriggerDelivery {
    /// Natively, before the touching call's result reaches the model.
    NativeBefore,
    /// Natively, with or after the touching call's result.
    NativeAfter,
    /// Only through the worker's watcher, as a steer.
    Steer,
    /// Only through the watcher, with the next prompt (no steer).
    NextPrompt,
}

/// How a harness compacts a session's conversation, as spike S14 found it for the tested version
/// (D69, AGT-22, AGT-23).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompactionSupport {
    /// The harness reports each compaction in its stream; when false the interface says that
    /// Gremlet cannot see one.
    pub reported: bool,
    /// A compaction can be asked for ([`HarnessSession::compact`](crate::HarnessSession::compact)).
    pub on_demand: bool,
    /// A team can set the context size at which the harness compacts.
    pub threshold: CompactionThreshold,
    /// What becomes of the always text, the session's appended system text, in a compaction.
    pub always_text: AlwaysTextAfterCompaction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompactionThreshold {
    None,
    /// A context size in tokens.
    Tokens,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlwaysTextAfterCompaction {
    /// The harness sends it again with every request after a compaction.
    Kept,
    /// Not verified to survive, so the adapter delivers it again.
    Unverified,
}

/// How native instruction files can be kept out of a session in a checkout (section 20.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeFilesHide {
    Session,
    PerSubagent,
    None,
}
