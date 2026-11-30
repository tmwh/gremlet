use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::account::AccountHome;
use crate::event::AgentRef;
use crate::runtime::{WorkspaceHandle, WorkspaceRuntime};

/// Everything that identifies one session (one issue of one team) on one worker.
#[derive(Clone)]
pub struct SessionCx {
    /// The runtime the workspace lives in, through which the harness is started.
    pub runtime: Arc<dyn WorkspaceRuntime>,
    pub workspace: WorkspaceHandle,
    /// The workspace root as the harness sees it.
    pub workspace_root: PathBuf,
    pub account_home: AccountHome,
    /// Gremlet-owned directory for this session, outside the workspace and the account home.
    pub meta_dir: PathBuf,
    /// Gremlet's stable key for the session. Adapters use it wherever the harness would otherwise
    /// derive a key from the working directory.
    pub session_key: String,
    /// None for a new session; the id to resume otherwise.
    pub harness_session_id: Option<String>,
}

/// Which directory a bundle file is relative to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BundleRoot {
    AccountHome,
    Meta,
}

/// One file of a session bundle (section 6.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BundleFile {
    pub root: BundleRoot,
    /// Path relative to the root.
    pub rel: PathBuf,
    /// Line-delimited: the sync cuts it at the last newline (section 6.2).
    pub line_delimited: bool,
    /// The harness only ever appends to it. An efficiency claim: correctness never depends on it.
    pub append_only: bool,
}

/// The session bundle of section 6.1, resolved to concrete files.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionLayout {
    pub files: Vec<BundleFile>,
    /// Stores the harness keeps for this session that are deliberately not in the bundle.
    pub left_out: Vec<String>,
}

/// Where a bundle was written; part of its manifest.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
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

/// A restored bundle, extracted: `<dir>/files/<root>/<rel>` plus the manifest's contents.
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

/// What [`HarnessAdapter::import_session`](crate::HarnessAdapter::import_session) did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportReport {
    pub harness_session_id: String,
    /// Everything rewritten to make the session resumable here, and by whom (the harness's own
    /// facility, or the adapter).
    pub rewritten: Vec<String>,
    pub not_carried: Vec<String>,
    pub notes: Vec<String>,
}

/// What the live stream already carried: item ids per agent, so that backfill returns only the
/// rest (section 11.1).
#[derive(Debug, Clone, Default)]
pub struct EmittedIndex {
    items: BTreeSet<(String, String)>,
}

impl EmittedIndex {
    fn key(agent: &AgentRef) -> String {
        match agent {
            AgentRef::Lead => "lead".to_string(),
            AgentRef::Subagent { native_ref, .. } => native_ref.clone(),
        }
    }

    pub fn insert(&mut self, agent: &AgentRef, item_id: &str) {
        self.items.insert((Self::key(agent), item_id.to_string()));
    }

    pub fn contains(&self, agent: &AgentRef, item_id: &str) -> bool {
        self.items
            .contains(&(Self::key(agent), item_id.to_string()))
    }
}
