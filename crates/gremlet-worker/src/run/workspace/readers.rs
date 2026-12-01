//! Reader copies (section 7.7, WRK-27): a read-access team never works in a writer's checkout.
//! Each run pins every repository at a commit, and readers of one commit on this worker share
//! one copy of it under `<root>/readers`, materialized from the mirror and sparse to the
//! workspace's paths. A copy is a repository of its own whose objects come from the mirror
//! through `objects/info/alternates`: it has no branches, no other refs of the mirror, and no
//! state outside its own directory, so nothing a reader is kept from writing is anywhere else.
//!
//! A copy is shared only where nothing can write it. In a container the runtime binds it
//! read-only at the checkout's path, with the mirror's objects read-only beside it. On a
//! personal computer it is linked at the checkout's path, and the run is confined by the OS
//! sandbox (`crate::sandbox`). Where neither exists, each reader gets a private copy in its
//! own workspace. A copy is removed when no workspace uses it any more.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use gremlet_harness::{WorkspaceRuntime, WorkspaceSpec};
use gremlet_proto::v1;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::{
    Kept, Limits, Mode, PlainWorktrees, PrepareError, ReaderWorkspace, Shape, State, Workspace,
    check_spec, checkouts_of, git, git_output, now_ms, ref_exists, repository_name, resolve_base,
};

/// One reader copy: a repository at one commit, sparse to some paths.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct ReaderCopy {
    url: String,
    commit: String,
    sparse_paths: Vec<String>,
    /// The workspaces it is linked or bound into.
    workspaces: BTreeSet<String>,
    last_used_ms: u64,
}

impl PlainWorktrees {
    fn readers_dir(&self) -> PathBuf {
        self.root.join("readers")
    }

    pub(super) async fn prepare_readers(
        &self,
        runtime: &dyn WorkspaceRuntime,
        spec: &v1::WorkspaceSpec,
        confined: bool,
    ) -> Result<ReaderWorkspace, PrepareError> {
        check_spec(spec)?;
        let wanted = checkouts_of(spec)?;
        let mut state = self.state().await;
        let id = spec.workspace_id.clone();
        let handle = runtime.ensure(&WorkspaceSpec { key: id.clone() }).await?;
        let root = runtime.paths(&handle).outside;
        let mut workspace = state.workspaces.get(&id).cloned().unwrap_or(Workspace {
            mode: Mode::Worktree,
            project_id: spec.project_id.clone(),
            kept: Kept::Ready,
            limits: Limits::of(spec.policy.as_ref()),
            checkouts: Vec::new(),
            bytes: 0,
            last_used_ms: now_ms(),
            parked_ms: None,
            closed_ms: None,
            reader: true,
        });
        if !workspace.reader && workspace.mode.own_directory() {
            self.save_checkouts(&root, &id, &mut workspace).await?;
            workspace.reader = true;
            state.workspaces.insert(id.clone(), workspace.clone());
            self.save(&state).await;
            self.remove_worktrees(&root, &workspace).await?;
            tracing::info!(workspace_id = %id, "parked a writer's checkouts for a read-access team");
        }
        let bound = runtime.bind_read_only(&handle, &[]);
        let shared = bound || confined;
        let mut binds: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut linked = Vec::new();
        let mut pinned = Vec::new();
        let mut keys = Vec::new();
        for checkout in &wanted {
            let repository = spec
                .repositories
                .iter()
                .find(|r| r.url == checkout.url)
                .cloned()
                .unwrap_or_default();
            let mirror = self
                .sync_mirror(
                    &mut state,
                    &checkout.url,
                    Shape::of(&repository),
                    repository.depth,
                )
                .await?;
            let commit = pin(&mirror, &repository.branch, &repository.base_ref).await?;
            let target = root.join(&checkout.path);
            pinned.push((checkout.path.clone(), commit.clone()));
            if !shared {
                let own = tokio::fs::symlink_metadata(&target)
                    .await
                    .is_ok_and(|m| m.is_dir())
                    && target.join(".git").is_dir();
                let current = git_output(&target, &["rev-parse", "HEAD"]).await;
                if own && current.is_ok_and(|head| head.trim() == commit) {
                    continue;
                }
                clear(&target).await?;
                make_copy(
                    &mirror,
                    &checkout.url,
                    &commit,
                    &checkout.sparse_paths,
                    &target,
                )
                .await?;
                continue;
            }
            let key = copy_key(&mirror, &commit, &checkout.sparse_paths);
            let dir = self.readers_dir().join(&key);
            if !state.reader_copies.contains_key(&key) || !dir.join(".git").is_dir() {
                let building = self.readers_dir().join(format!("{key}.tmp"));
                clear(&building).await?;
                clear(&dir).await?;
                make_copy(
                    &mirror,
                    &checkout.url,
                    &commit,
                    &checkout.sparse_paths,
                    &building,
                )
                .await?;
                tokio::fs::rename(&building, &dir)
                    .await
                    .map_err(|e| PrepareError::Invalid(format!("move {}: {e}", dir.display())))?;
                tracing::info!(url = %checkout.url, %commit, "made a reader copy");
            }
            let copy = state
                .reader_copies
                .entry(key.clone())
                .or_insert_with(|| ReaderCopy {
                    url: checkout.url.clone(),
                    commit: commit.clone(),
                    sparse_paths: checkout.sparse_paths.clone(),
                    workspaces: BTreeSet::new(),
                    last_used_ms: 0,
                });
            copy.workspaces.insert(id.clone());
            copy.last_used_ms = now_ms();
            keys.push(key);
            if bound {
                if !is_empty_dir(&target).await {
                    clear(&target).await?;
                }
                tokio::fs::create_dir_all(&target).await.map_err(|e| {
                    PrepareError::Invalid(format!("create {}: {e}", target.display()))
                })?;
                binds.push((dir, checkout.path.clone()));
                let objects = std::fs::canonicalize(mirror.join("objects"))
                    .map_err(|e| PrepareError::Invalid(format!("{}: {e}", mirror.display())))?;
                if !binds.iter().any(|(source, _)| *source == objects) {
                    binds.push((objects.clone(), objects));
                }
            } else {
                if tokio::fs::read_link(&target).await.ok().as_deref() != Some(dir.as_path()) {
                    clear(&target).await?;
                    if let Some(parent) = target.parent() {
                        tokio::fs::create_dir_all(parent).await.map_err(|e| {
                            PrepareError::Invalid(format!("create {}: {e}", parent.display()))
                        })?;
                    }
                    link(&dir, &target)?;
                }
                linked.push(dir);
            }
        }
        if bound {
            runtime.bind_read_only(&handle, &binds);
        }
        workspace.kept = Kept::Ready;
        workspace.parked_ms = None;
        workspace.closed_ms = None;
        workspace.last_used_ms = now_ms();
        if spec.policy.is_some() {
            workspace.limits = Limits::of(spec.policy.as_ref());
        }
        if !spec.project_id.is_empty() {
            workspace.project_id = spec.project_id.clone();
        }
        state.workspaces.insert(id.clone(), workspace);
        self.release_copies(&mut state, &id, &keys).await;
        self.measure(&mut state, runtime, &id).await;
        self.save(&state).await;
        Ok(ReaderWorkspace {
            handle,
            linked,
            pinned,
        })
    }

    /// Workspace `id` no longer uses the reader copies outside `keep`; a copy no workspace
    /// uses is removed.
    pub(super) async fn release_copies(&self, state: &mut State, id: &str, keep: &[String]) {
        let mut unused = Vec::new();
        for (key, copy) in &mut state.reader_copies {
            if !keep.contains(key) {
                copy.workspaces.remove(id);
            }
            if copy.workspaces.is_empty() {
                unused.push(key.clone());
            }
        }
        for key in unused {
            state.reader_copies.remove(&key);
            if let Err(error) = clear(&self.readers_dir().join(&key)).await {
                tracing::warn!(%error, copy = %key, "could not remove an unused reader copy");
            }
        }
    }
}

/// The commit a reader's run pins: the head of its branch when the branch is here (a writer's
/// unpushed commits included), else its base.
async fn pin(mirror: &Path, branch: &str, base_ref: &str) -> Result<String, PrepareError> {
    let mut name = resolve_base(mirror, base_ref).await;
    if !branch.is_empty() {
        for candidate in [
            format!("refs/heads/{branch}"),
            format!("refs/remotes/origin/{branch}"),
        ] {
            if ref_exists(mirror, &candidate).await {
                name = candidate;
                break;
            }
        }
    }
    let commit = git_output(
        mirror,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{name}^{{commit}}"),
        ],
    )
    .await
    .map_err(|_| PrepareError::Invalid(format!("{name} is not a commit in the repository")))?;
    Ok(commit.trim().to_owned())
}

/// The name of the copy of `commit` with `sparse_paths` from `mirror`.
fn copy_key(mirror: &Path, commit: &str, sparse_paths: &[String]) -> String {
    let stem = mirror
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut digest = Sha256::new();
    digest.update(commit.as_bytes());
    for path in sparse_paths {
        digest.update(b"\n");
        digest.update(path.as_bytes());
    }
    let digest = digest.finalize();
    let suffix: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
    format!("{stem}-{suffix}")
}

/// A repository at `target` that borrows the mirror's objects, checked out detached at
/// `commit` and sparse to `sparse_paths`. Blobs the mirror lacks are fetched from the repository's
/// remote into the copy, as the mirror's own worktrees fetch them.
pub(super) async fn make_copy(
    mirror: &Path,
    url: &str,
    commit: &str,
    sparse_paths: &[String],
    target: &Path,
) -> Result<(), PrepareError> {
    let invalid = |e: std::io::Error| PrepareError::Invalid(format!("{}: {e}", target.display()));
    let parent = target.parent().unwrap_or(target);
    tokio::fs::create_dir_all(parent).await.map_err(invalid)?;
    let target_arg = target.display().to_string();
    git(parent, &["init", "--quiet", &target_arg]).await?;
    let objects = std::fs::canonicalize(mirror.join("objects")).map_err(invalid)?;
    let git_dir = target.join(".git");
    tokio::fs::write(
        git_dir.join("objects").join("info").join("alternates"),
        format!("{}\n", objects.display()),
    )
    .await
    .map_err(invalid)?;
    if mirror.join("shallow").is_file() {
        tokio::fs::copy(mirror.join("shallow"), git_dir.join("shallow"))
            .await
            .map_err(invalid)?;
    }
    git(target, &["config", "remote.origin.url", url]).await?;
    let promisor = git_output(mirror, &["config", "--get", "remote.origin.promisor"])
        .await
        .is_ok_and(|v| v.trim() == "true");
    if promisor {
        git(target, &["config", "remote.origin.promisor", "true"]).await?;
        git(
            target,
            &["config", "remote.origin.partialclonefilter", "blob:none"],
        )
        .await?;
    }
    if !sparse_paths.is_empty() {
        let mut sparse = vec!["sparse-checkout", "set", "--cone", "--"];
        sparse.extend(sparse_paths.iter().map(String::as_str));
        git(target, &sparse).await?;
    }
    git(
        target,
        &[
            "-c",
            "advice.detachedHead=false",
            "checkout",
            "--quiet",
            "--detach",
            commit,
        ],
    )
    .await
}

/// Remove whatever is at `path`, without following a link.
pub(super) async fn clear(path: &Path) -> Result<(), PrepareError> {
    let Ok(metadata) = tokio::fs::symlink_metadata(path).await else {
        return Ok(());
    };
    let removed = if metadata.is_dir() {
        tokio::fs::remove_dir_all(path).await
    } else {
        tokio::fs::remove_file(path).await
    };
    removed.map_err(|e| PrepareError::Invalid(format!("remove {}: {e}", path.display())))
}

async fn is_empty_dir(path: &Path) -> bool {
    let is_dir = tokio::fs::symlink_metadata(path)
        .await
        .is_ok_and(|m| m.is_dir());
    let Ok(mut entries) = tokio::fs::read_dir(path).await else {
        return false;
    };
    is_dir && entries.next_entry().await.ok().flatten().is_none()
}

#[cfg(unix)]
fn link(source: &Path, target: &Path) -> Result<(), PrepareError> {
    std::os::unix::fs::symlink(source, target)
        .map_err(|e| PrepareError::Invalid(format!("link {}: {e}", target.display())))
}

#[cfg(not(unix))]
fn link(_source: &Path, target: &Path) -> Result<(), PrepareError> {
    Err(PrepareError::Invalid(format!(
        "{} cannot be linked to a shared reader copy on this system",
        target.display()
    )))
}

/// What every agent of a read-access team's run is told about its workspace: each checkout
/// with the commit it holds, that the team cannot change them, the errors a write into them
/// gives, and the scratch path to write to instead.
pub(crate) fn readers_text(
    spec: &v1::WorkspaceSpec,
    pinned: &[(PathBuf, String)],
    start: &Path,
    scratch: &Path,
) -> Option<String> {
    let lines: Vec<String> = pinned
        .iter()
        .map(|(path, commit)| {
            let url = spec
                .repositories
                .iter()
                .find(|r| super::checkout_path(r).ok().as_deref() == Some(path.as_path()))
                .map_or("", |r| r.url.as_str());
            format!(
                "- `{}`: the repository {}, at the commit `{commit}`; this team may read it but cannot change it.",
                super::from_start(start, path),
                repository_name(url)
            )
        })
        .collect();
    if lines.is_empty() {
        return None;
    }
    Some(format!(
        "# Workspace\n\n{}\n\n{}\n\nThis team has read access: it cannot commit, push, or \
         change these checkouts. A write into them, including a commit or a build that writes \
         into the tree, fails with \"read-only file system\" or \"operation not permitted\". \
         Write files, build output, and temporary files under `{}` instead.",
        super::start_text(start),
        lines.join("\n"),
        scratch.display()
    ))
}
