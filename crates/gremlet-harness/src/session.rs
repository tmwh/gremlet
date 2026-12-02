use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use gremlet_core::session_shape::{self as shape, SessionRoot};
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
    /// Refuses the whole bundle unless every file belongs to the session store of `harness`
    /// (an adapter's name), so that a worker never writes where another worker chose (TMW-141).
    pub fn check_shape(&self, harness: &str) -> crate::Result<()> {
        let mut files = Vec::with_capacity(self.files.len());
        for file in &self.files {
            let root = match file.root {
                BundleRoot::AccountHome => SessionRoot::AccountHome,
                BundleRoot::Meta => SessionRoot::Meta,
            };
            let path = file.rel.to_str().ok_or_else(|| {
                crate::Error::Invalid(format!("{} is not a UTF-8 path", file.rel.display()))
            })?;
            files.push((root, path));
        }
        shape::check_manifest(harness, files, &self.origin.harness_session_id).map_err(|reason| {
            crate::Error::Invalid(format!("the session was not restored: {reason}"))
        })
    }

    pub fn path_of(&self, file: &BundleFile) -> PathBuf {
        let root = match file.root {
            BundleRoot::AccountHome => "account_home",
            BundleRoot::Meta => "meta",
        };
        self.dir.join("files").join(root).join(&file.rel)
    }
}

/// The SHA-256 of `bytes` as 64 lowercase hexadecimal digits, for a store named by content.
pub fn sha256_hex(bytes: &[u8]) -> String {
    gremlet_core::blob::BlobHash::digest(bytes).to_string()
}

/// Copies each `(root, rel, from)` to `root`/`rel`, creating the directories between. Refuses
/// all of them, before copying any, when a target or a directory between its root and it is a
/// symbolic link, so that a restored file never lands outside the store it was checked against
/// and a refused bundle leaves nothing behind (TMW-141). A root itself may be a link.
pub fn place(items: &[(PathBuf, PathBuf, PathBuf)]) -> crate::Result<()> {
    let io = |context: String| move |source| crate::Error::Io { context, source };
    for (root, rel, _) in items {
        let mut at = root.clone();
        for part in rel.components() {
            let std::path::Component::Normal(name) = part else {
                return Err(crate::Error::Invalid(format!(
                    "the session was not restored: {} is not a plain relative path",
                    rel.display()
                )));
            };
            at.push(name);
            match std::fs::symlink_metadata(&at) {
                Ok(meta) if meta.file_type().is_symlink() => {
                    return Err(crate::Error::Invalid(format!(
                        "the session was not restored: {} is a symbolic link",
                        at.display()
                    )));
                }
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
                Err(error) => return Err(io(format!("inspect {}", at.display()))(error)),
            }
        }
    }
    for (root, rel, from) in items {
        let target = root.join(rel);
        if let Some(dir) = target.parent() {
            std::fs::create_dir_all(dir).map_err(io(format!("create {}", dir.display())))?;
        }
        std::fs::copy(from, &target).map_err(io(format!("place {}", target.display())))?;
    }
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tmw_141_place_refuses_every_file_when_one_target_passes_through_a_symbolic_link() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("from");
        std::fs::write(&from, "x").unwrap();
        let root = dir.path().join("home");
        let elsewhere = dir.path().join("elsewhere");
        std::fs::create_dir_all(root.join("a")).unwrap();
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, root.join("linked")).unwrap();
        std::os::unix::fs::symlink(elsewhere.join("f"), root.join("a/file-link")).unwrap();
        for bad in ["linked/f", "a/file-link"] {
            let refused = place(&[
                (root.clone(), "a/first".into(), from.clone()),
                (root.clone(), bad.into(), from.clone()),
            ]);
            assert!(
                matches!(refused, Err(crate::Error::Invalid(_))),
                "{bad}: {refused:?}"
            );
            assert!(
                !root.join("a/first").exists(),
                "nothing is placed when one target is refused"
            );
            assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0);
        }
        let linked_root = dir.path().join("linked-root");
        std::os::unix::fs::symlink(&root, &linked_root).unwrap();
        place(&[(linked_root, "a/b/c".into(), from)]).unwrap();
        assert!(
            root.join("a/b/c").exists(),
            "a root that is itself a link is used"
        );
    }
}
