//! The stub harness's protocol: JSON lines on standard input (commands) and standard output
//! (frames), and the files the adapter writes for it. The session file under the config root is
//! the same frames, one per line, so the stream and the files share one mapping.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const VERSION: &str = "1.0.0";
/// The config root, like `CLAUDE_CONFIG_DIR`. Without it the stub uses `$HOME/.stub`, the
/// member's own configuration, which an adapter must never let it touch.
pub const CONFIG_DIR_ENV: &str = "STUB_CONFIG_DIR";
/// An API key; when set, the stub needs no login.
pub const API_KEY_ENV: &str = "STUB_API_KEY";
/// What the stub toolset's `rule_read` answers with, followed by the key: the contract suite's
/// proof that an index rule reached the agent on demand (S12).
pub const RULE_CANARY: &str = "CANARY-K-INDEX";

/// Written by the adapter to standard input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    Prompt {
        text: String,
    },
    Steer {
        text: String,
    },
    /// Stop the running step; with text, the text is read next and the turn continues.
    Interrupt {
        #[serde(default)]
        text: Option<String>,
    },
    Permission {
        id: String,
        allow: bool,
        #[serde(default)]
        message: Option<String>,
    },
    /// Compact the conversation at the next step boundary.
    Compact,
    Shutdown,
}

/// Written by the stub to standard output and to its session files. `sub` is the native
/// reference of the subagent that produced the frame, absent for the lead.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Frame {
    Session {
        id: String,
        cwd: String,
    },
    Relocated {
        from: String,
        to: String,
    },
    User {
        text: String,
        source: String,
    },
    TextDelta {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sub: Option<String>,
        item: String,
        text: String,
    },
    Message {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sub: Option<String>,
        item: String,
        text: String,
        last: bool,
    },
    ToolCall {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sub: Option<String>,
        item: String,
        name: String,
        server: Option<String>,
        input: Value,
    },
    ToolResult {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sub: Option<String>,
        item: String,
        status: String,
        output: String,
        /// The files the tool changed, as [`crate::FileChange`].
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        changes: Vec<crate::FileChange>,
    },
    SubagentStarted {
        native_ref: String,
        handle: String,
        task: String,
    },
    SubagentEnded {
        native_ref: String,
        result: String,
    },
    PermissionRequest {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sub: Option<String>,
        id: String,
        tool: String,
        input: Value,
    },
    PermissionDecided {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sub: Option<String>,
        id: String,
        allow: bool,
        message: Option<String>,
    },
    SteerAccepted {
        text: String,
    },
    RuleLoaded {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sub: Option<String>,
        item: String,
        key: String,
    },
    Usage {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sub: Option<String>,
        item: String,
        model: String,
        input_tokens: u64,
        output_tokens: u64,
        cost_usd: f64,
    },
    /// The conversation was compacted: what the stub held before and after, and the system text
    /// it still holds (none when the compaction dropped it).
    Compacted {
        trigger: String,
        tokens_before: u64,
        tokens_after: u64,
        summary: String,
        system: Option<String>,
    },
    TurnEnd {
        status: String,
        /// With status `limit`: when the limit window resets, if the provider said.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resets_at: Option<String>,
    },
    Error {
        code: String,
        message: String,
    },
}

/// The stub's model: what it does for each prompt (lead) or task (subagent). The first entry
/// whose `when` occurs in the text wins.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Script {
    pub lead: Vec<Entry>,
    pub subagents: Vec<Entry>,
    /// The model the stub reports in its usage, when it should report a different one than the
    /// model it was started with: a harness that quietly substituted a model of its own.
    #[serde(default)]
    pub report_model: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub when: String,
    pub steps: Vec<Step>,
}

/// One model step. Text is rendered with `{{first_prompt}}`, `{{steers}}`, `{{canaries}}`
/// (context lines containing CANARY, or NONE), `{{conversation}}` (lines of the conversation
/// since the last compaction containing CANARY, or NONE), `{{instructions}}`, `{{results}}`, and
/// `{{last_id}}` (the `id` of the agent's last tool result that was a JSON object with one).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Step {
    Say {
        text: String,
    },
    /// A built-in tool (`read`, `write`, `list`, `shell`), or a tool of an MCP server.
    Tool {
        name: String,
        #[serde(default)]
        server: Option<String>,
        #[serde(default)]
        input: Value,
        /// Ask for permission first.
        #[serde(default)]
        ask: bool,
    },
    /// A subscription's limit: the turn ends with reason `limit`, once per account home, as a
    /// limit window that then resets. An API key has no limit windows, so on one it does
    /// nothing.
    Limit {
        #[serde(default)]
        resets_at: Option<String>,
    },
    /// The context is full: compact the conversation, and with `drop_system` the system text too,
    /// as a harness that does not keep it would.
    Compact {
        #[serde(default)]
        drop_system: bool,
    },
    Subagent {
        handle: String,
        task: String,
        /// False: the subagent's frames go to its transcript file only, as a harness whose
        /// stream omits a subagent's work.
        #[serde(default = "yes")]
        stream: bool,
    },
}

fn yes() -> bool {
    true
}

/// One roster entry as the adapter writes it for `--agents`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StubAgent {
    pub handle: String,
    pub description: String,
    pub instructions: String,
    pub model: Option<String>,
    /// The per-subagent switch that keeps native instruction files out.
    pub omit_context_files: bool,
}

/// What `login` writes into the config root. Only the stub reads it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Login {
    pub provider: String,
    pub identity: String,
    pub plan: String,
    pub token: String,
}
