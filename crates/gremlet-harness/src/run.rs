use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::confine::Confinement;
use crate::session::SessionCx;

/// One run attempt (section 3.3): the session, a per-attempt directory, the team, the MCP
/// servers to attach, the compiled context, and the write confinement of a reader's run.
#[derive(Clone)]
pub struct RunCx {
    pub session: SessionCx,
    /// Per-attempt directory outside the workspace, under the meta directory: roster files, MCP
    /// configuration, appended instructions, native logs. Adapters write nothing else.
    pub run_dir: PathBuf,
    pub team: TeamSnapshot,
    /// Stdio MCP servers for this session only, the Gremlet toolset (`gremlet`) first
    /// (sections 3.7 and 21.7).
    pub mcp_servers: Vec<McpServer>,
    pub context: ContextSpec,
    /// Set for a run that must not write to its checkout (section 7.7); the adapter applies it to
    /// the harness launch with [`confine`](crate::confine::confine).
    pub confinement: Option<Arc<dyn Confinement>>,
}

/// The team as it was when the run started (section 8.4).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamSnapshot {
    pub lead: LeadAgent,
    pub roster: Vec<RosterAgent>,
    /// The team's disciplines, which every agent of the team shares.
    #[serde(default)]
    pub disciplines: Vec<String>,
}

/// The team's disciplines as one clause, which every native agent definition carries: an
/// agent's disciplines are its team's, so they are written where the harness shows them to the
/// lead and to the agent itself.
#[must_use]
pub fn disciplines_clause(disciplines: &[String]) -> Option<String> {
    (!disciplines.is_empty()).then(|| format!("Disciplines: {}.", disciplines.join(", ")))
}

/// `description` with the team's disciplines appended, for a native agent definition.
#[must_use]
pub fn described_with_disciplines(description: &str, disciplines: &[String]) -> String {
    match disciplines_clause(disciplines) {
        Some(clause) => format!("{description} {clause}"),
        None => description.to_owned(),
    }
}

/// `instructions` with the team's disciplines as their first line.
#[must_use]
pub fn instructed_with_disciplines(instructions: &str, disciplines: &[String]) -> String {
    match disciplines_clause(disciplines) {
        Some(clause) => format!("{clause}\n\n{instructions}"),
        None => instructions.to_owned(),
    }
}

/// The session's main agent. Its instructions are the compiled always text of section 20.5 and
/// go into the session's appended system prompt.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeadAgent {
    pub instructions: String,
    pub model: String,
    pub effort: Option<String>,
}

/// One entry of the common roster schema, which the adapter turns into a native subagent
/// definition at every launch (section 3.5).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RosterAgent {
    pub handle: String,
    pub description: String,
    pub instructions: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// Allow-list of tools in the harness's own names; None means the harness default.
    pub tools: Option<Vec<String>>,
}

/// A stdio MCP server entry (section 3.7). The Gremlet toolset is always the `gremlet` key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServer {
    pub key: String,
    pub command: PathBuf,
    pub args: Vec<String>,
}

/// The parts of a compiled context bundle (section 20.5) that the adapter delivers itself.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextSpec {
    /// Path triggers to deliver through the harness's native mechanism (section 20.6).
    pub triggers: Vec<PathTrigger>,
    /// Whether native instruction files of a checkout reach the session (section 20.8).
    pub native_files: NativeFiles,
    /// Roster handles whose native instruction files are hidden with the per-subagent switch.
    pub hide_native_for: Vec<String>,
    /// What the adapter does about a compaction (D69).
    pub compaction: CompactionSpec,
}

/// A session's compaction settings and what goes to the lead again after a compaction (D69).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompactionSpec {
    /// The team's threshold: compact when the context reaches about this many tokens. None
    /// keeps the harness's own.
    pub threshold_tokens: Option<u32>,
    /// Delivered to the lead after each compaction. None without a compiled bundle.
    pub restore: Option<ContextRestore>,
}

/// The standing context delivered again after a compaction (AGT-22, RUN-18).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextRestore {
    /// The compiled bundle's hash, in hex.
    pub hash: String,
    /// Says the conversation was compacted and points the lead to the issue's plan and the
    /// team's memory, then repeats the trigger rules the run opened with.
    pub text: String,
}

impl ContextRestore {
    /// What goes to the lead: the restore text, after the always text when the harness no longer
    /// holds it or may not (`lost`).
    pub fn delivery(&self, lost: Option<&str>) -> (String, crate::event::RestoreOutcome) {
        match lost {
            None => (self.text.clone(), crate::event::RestoreOutcome::InForce),
            Some(always_text) => (
                format!("{always_text}\n\n{}", self.text),
                crate::event::RestoreOutcome::Redelivered,
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeFiles {
    #[default]
    Admit,
    Hide,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathTrigger {
    pub key: String,
    /// Globs relative to the workspace root.
    pub globs: Vec<String>,
    pub text: String,
}

/// The first input of a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    Prompt(String),
}

/// A message handed to a running session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliverMode {
    /// Read after the current step; the turn continues.
    Steer,
    /// Stop the current step, then read.
    Interrupt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    Accepted,
    /// No turn is active; the platform turns the message into a trigger (section 5.7).
    NotRunning,
}
