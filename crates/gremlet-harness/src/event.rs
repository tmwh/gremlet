use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::account::LimitWindow;

/// What a running session yields (section 3.3): durable events, ephemeral deltas, permission
/// requests to answer, and finally exactly one `Ended`.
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

/// One durable event, before the worker numbers it (section 11.1).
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

/// The kinds of section 11.1 that an adapter emits. `run.started` and `run.ended` are the
/// platform's.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", content = "payload")]
pub enum EventKind {
    #[serde(rename = "input")]
    Input { source: InputSource, text: String },
    #[serde(rename = "message")]
    Message {
        text: String,
        #[serde(rename = "final")]
        is_final: bool,
    },
    #[serde(rename = "reasoning")]
    Reasoning { text: String },
    #[serde(rename = "tool.call")]
    ToolCall {
        name: String,
        origin: ToolOrigin,
        input: Value,
    },
    #[serde(rename = "tool.result")]
    ToolResult {
        status: ToolStatus,
        output: String,
        duration_ms: Option<u64>,
        /// The files the tool changed, as the harness reported them after the change, when its
        /// result says more than the call's input did (section 11.1). Empty otherwise.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        changes: Vec<FileChange>,
    },
    /// Emitted on the parent; the subagent's own events carry its `agent`.
    #[serde(rename = "subagent.started")]
    SubagentStarted {
        handle: Option<String>,
        native_ref: String,
        brief: Brief,
    },
    #[serde(rename = "subagent.ended")]
    SubagentEnded {
        native_ref: String,
        result: Option<String>,
        usage: Option<UsageTotals>,
    },
    #[serde(rename = "permission.requested")]
    PermissionRequested {
        id: PermissionId,
        tool: String,
        input: Value,
    },
    #[serde(rename = "permission.decided")]
    PermissionDecided {
        id: PermissionId,
        decision: PermissionDecision,
    },
    #[serde(rename = "steer.accepted")]
    SteerAccepted { text: String },
    #[serde(rename = "usage")]
    Usage(Usage),
    #[serde(rename = "limit")]
    Limit(LimitWindow),
    /// Codes adapters use: `relocated` when the harness reports a moved session, and
    /// `rule_delivered` (text: the rule key) when the harness delivered a path-triggered rule
    /// natively (section 20.6).
    #[serde(rename = "notice")]
    Notice {
        level: NoticeLevel,
        code: String,
        text: String,
    },
    /// The harness compacted the session's conversation (D69, AGT-22): what it reported about
    /// the context before and after, and its summary where it exposes one.
    #[serde(rename = "compaction")]
    Compaction {
        trigger: CompactionTrigger,
        tokens_before: Option<u64>,
        tokens_after: Option<u64>,
        summary: Option<String>,
    },
    /// After a compaction: whether the compiled bundle's always text was still in force, and how
    /// the adapter delivered the standing context again (D69, AGT-22).
    #[serde(rename = "context.restored")]
    ContextRestored {
        /// The compiled bundle's hash, in hex.
        hash: String,
        outcome: RestoreOutcome,
        via: RestoreVia,
    },
    /// Anything the adapter does not map, kept so that a harness update loses nothing.
    #[serde(rename = "raw")]
    Raw { native_type: String, native: Value },
}

/// Who started a compaction: the harness at its threshold, or a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompactionTrigger {
    Auto,
    Manual,
}

/// What became of the always text in a compaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RestoreOutcome {
    /// The harness still holds it, so only the pointer to the plan and the memory went again.
    InForce,
    /// It was gone or could not be confirmed, so the adapter delivered it again.
    Redelivered,
}

/// The mechanism that delivered the standing context again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RestoreVia {
    /// A hook of the harness that adds context right after the compaction.
    Hook,
    /// A steer into the running session.
    Steer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputSource {
    Trigger,
    Steer,
    Interrupt,
    System,
}

/// One file a tool changed, in the shape of a Codex file change so that a client reads every
/// harness's the same way: `kind` is `add`, `delete` or `update`; for `add` and `delete`,
/// `diff` is the file's whole text, and for `update` it is unified diff hunks (`@@ -a,b +c,d @@`
/// headers, then lines marked ` `, `-` or `+`), with `move_path` when the file was also moved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChange {
    pub path: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub move_path: Option<String>,
    pub diff: String,
}

/// The most diff text one tool result carries; changes past it are left out, and a client falls
/// back to the call's input for them.
pub const MAX_CHANGES_BYTES: usize = 256 * 1024;

impl FileChange {
    /// The changes, in order, while their diffs fit in [`MAX_CHANGES_BYTES`].
    pub fn within_limit(changes: Vec<FileChange>) -> Vec<FileChange> {
        let mut left = MAX_CHANGES_BYTES;
        changes
            .into_iter()
            .take_while(|change| {
                let fits = change.diff.len() <= left;
                left = left.saturating_sub(change.diff.len());
                fits
            })
            .collect()
    }

    /// Unified diff hunks from each hunk's first old and new line numbers and its marked lines.
    /// A side with no lines names the line before it, as `diff -u` does.
    pub fn unified(hunks: &[(u64, u64, Vec<String>)]) -> String {
        let mut out = String::new();
        for (old_start, new_start, lines) in hunks {
            let old = lines.iter().filter(|l| !l.starts_with(['+', '\\'])).count();
            let new = lines.iter().filter(|l| !l.starts_with(['-', '\\'])).count();
            let start = |start: &u64, count| {
                if count == 0 {
                    start.saturating_sub(1)
                } else {
                    *start
                }
            };
            out.push_str(&format!(
                "@@ -{},{old} +{},{new} @@\n",
                start(old_start, old),
                start(new_start, new)
            ));
            for line in lines {
                out.push_str(line);
                out.push('\n');
            }
        }
        out
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolStatus {
    Ok,
    Error,
    Denied,
    Interrupted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoticeLevel {
    Info,
    Warning,
    Error,
}

/// Where a tool comes from: `builtin`, `gremlet` (the toolset), or `mcp:<server>`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(into = "String", from = "String")]
pub enum ToolOrigin {
    Builtin,
    Gremlet,
    Mcp(String),
}

impl fmt::Display for ToolOrigin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ToolOrigin::Builtin => f.write_str("builtin"),
            ToolOrigin::Gremlet => f.write_str("gremlet"),
            ToolOrigin::Mcp(server) => write!(f, "mcp:{server}"),
        }
    }
}

impl From<ToolOrigin> for String {
    fn from(origin: ToolOrigin) -> Self {
        origin.to_string()
    }
}

impl From<String> for ToolOrigin {
    fn from(s: String) -> Self {
        match s.as_str() {
            "builtin" => ToolOrigin::Builtin,
            "gremlet" => ToolOrigin::Gremlet,
            _ => ToolOrigin::Mcp(s.strip_prefix("mcp:").unwrap_or(&s).to_string()),
        }
    }
}

/// The task a lead gave a subagent. Codex CLI stores it only encrypted (section 3.10, G-1), so
/// the event says so instead of carrying an empty field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Brief {
    Text(String),
    Unavailable,
}

/// One model request's usage (section 13).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    pub model: Option<String>,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_input_tokens: u64,
    pub cost_usd: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UsageTotals {
    pub model_requests: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_input_tokens: u64,
    pub cost_usd: Option<f64>,
}

impl UsageTotals {
    pub fn add(&mut self, usage: &Usage) {
        self.model_requests += 1;
        self.input_tokens += usage.input_tokens;
        self.output_tokens += usage.output_tokens;
        self.cached_input_tokens += usage.cached_input_tokens;
        if let Some(cost) = usage.cost_usd {
            self.cost_usd = Some(self.cost_usd.unwrap_or(0.0) + cost);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeltaKind {
    Text,
    Reasoning,
}

/// An increment of an item still being produced. Never stored; the completing event has it all.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Delta {
    pub agent: AgentRef,
    pub item_id: Option<String>,
    pub kind: DeltaKind,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PermissionId(pub String);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "decision")]
pub enum PermissionDecision {
    Allow,
    Deny { message: String },
}

/// A harness asks whether a tool may run (section 3.8). The worker answers it with
/// [`HarnessSession::answer_permission`](crate::HarnessSession::answer_permission).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PermissionRequest {
    pub id: PermissionId,
    pub agent: AgentRef,
    pub tool: String,
    pub input: Value,
}

/// The code of the `EndReason::HarnessError` a run ends with when its harness, once started,
/// refused to resume the session it was given, before doing anything else.
pub const RESUME_REFUSED: &str = "resume_refused";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "reason")]
pub enum EndReason {
    Completed,
    Interrupted,
    Limit {
        resets_at: Option<String>,
    },
    AuthRequired,
    ContextOverflow,
    /// A killed or crashed process is `HarnessError { code: "process_exited", retryable: true }`.
    HarnessError {
        code: String,
        message: String,
        retryable: bool,
    },
}

/// Why and how a run ended. Emitted once, when the harness is quiescent (section 3.5).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EndReport {
    pub reason: EndReason,
    pub harness_session_id: String,
    pub usage: UsageTotals,
}
