//! The `shared` and `existing` modes (section 7.7, WRK-26): one checkout of a project's
//! repositories on this worker, which the project's writing teams take in turns. An issue's
//! workspace is its branch plus its parked state, not a directory.
//!
//! The platform gives the checkout to one run at a time (its lease); this side keeps every issue
//! apart. When another issue takes the checkout, the holder's tracked and untracked files are
//! saved as a commit under `refs/gremlet/parked/` (the same parking as the worktree mode), and
//! the next issue's branch is switched to and its own parked work restored.
//!
//! Nothing is taken out of a checkout without a copy first. Before Gremlet puts an issue's work
//! away or discards a closed issue's work, it saves the tracked and untracked files as a commit
//! under `refs/gremlet/recovery/<workspace>/<milliseconds>-<repository>`, kept for at least
//! [`RECOVERY_KEPT_MS`], and then takes out of the tree exactly the paths in that commit, each
//! only while it is still as saved. There is no `git reset --hard` and no blanket `git clean`
//! of non-ignored files: a file that appears or changes after the save stays where it is. The
//! worker's log names the ref. A holder with a running attempt or a live background command keeps the checkout,
//! and the assignment is refused as `CHECKOUT_BUSY`.
//!
//! In the `existing` mode the checkout is one a member already has, registered on this machine
//! by its owner ([`register_checkout`]); there is no mirror and nothing is fetched. Gremlet
//! takes it only when it is safe, and gives it back as it found it:
//!
//! - a merge, rebase, cherry-pick, revert, or bisect in progress refuses the assignment as
//!   `CHECKOUT_UNFINISHED`, before anything is touched;
//! - uncommitted changes or untracked files that belong to no issue refuse it as
//!   `CHECKOUT_DIRTY`, so the member's own work is never reset, cleaned, or stashed over;
//! - a clean tree on any branch is taken: the branch (or detached commit) is recorded, the issue's
//!   branch is switched to, and once no attempt or command of the issue lives, the issue's work
//!   is parked, exactly what was just saved is taken out of the tree (ignored files are never
//!   touched), and the member's branch switched back to;
//! - when the member moved the checkout off the issue's branch meanwhile, Gremlet leaves it as it
//!   is and the issue continues from its branch's last commit.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use gremlet_harness::{WorkspaceHandle, WorkspaceRuntime, WorkspaceSpec};
use gremlet_proto::v1;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::{
    Checkout, Kept, Limits, Mode, PARKED_REFS, PlainWorktrees, PrepareError, Shape, State,
    Workspace, checkouts_of, dir_size, git, git_output, now_ms, ref_exists, resolve_base, restore,
    run_git, snapshot,
};

const REGISTRY_FILE: &str = "checkouts.json";
/// How many changed paths a `CHECKOUT_DIRTY` refusal names.
const DIRTY_PATHS_SHOWN: usize = 10;
/// Where a copy of everything Gremlet takes out of a shared or existing checkout is kept.
const RECOVERY_REFS: &str = "refs/gremlet/recovery";
/// How long a recovery ref is kept at least: 30 days. An older one is removed the next time work
/// is saved in the same repository.
const RECOVERY_KEPT_MS: u64 = 30 * 24 * 60 * 60 * 1000;

/// A member's checkout that the machine's owner registered for Gremlet to use as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisteredCheckout {
    /// The repository's URL, as the project's repository names it.
    pub url: String,
    /// The checkout's absolute path.
    pub path: PathBuf,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Registry {
    checkouts: Vec<RegisteredCheckout>,
}

/// The checkouts registered on the worker whose root is `root`.
pub fn registered_checkouts(root: &Path) -> Vec<RegisteredCheckout> {
    std::fs::read(root.join(REGISTRY_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Registry>(&bytes).ok())
        .map(|registry| registry.checkouts)
        .unwrap_or_default()
}

fn save_registry(root: &Path, checkouts: Vec<RegisteredCheckout>) -> Result<(), PrepareError> {
    let failed = |e: std::io::Error| PrepareError::Invalid(format!("save {REGISTRY_FILE}: {e}"));
    std::fs::create_dir_all(root).map_err(failed)?;
    let bytes = serde_json::to_vec_pretty(&Registry { checkouts })
        .map_err(|e| PrepareError::Invalid(e.to_string()))?;
    let temporary = root.join(format!("{REGISTRY_FILE}.tmp"));
    std::fs::write(&temporary, bytes).map_err(failed)?;
    std::fs::rename(&temporary, root.join(REGISTRY_FILE)).map_err(failed)
}

/// Let the worker whose root is `root` use the checkout at `path` as it is, for teams whose
/// project's workspace mode here is `existing`. `url` is the repository's URL as the project
/// names it; without it, the checkout's `origin` remote. The path must be the top of a git
/// working tree. A checkout registered again replaces its entry.
pub async fn register_checkout(
    root: &Path,
    path: &Path,
    url: Option<&str>,
) -> Result<RegisteredCheckout, PrepareError> {
    let path = std::fs::canonicalize(path)
        .map_err(|e| PrepareError::Invalid(format!("{}: {e}", path.display())))?;
    let top = git_output(&path, &["rev-parse", "--show-toplevel"])
        .await
        .map_err(|_| PrepareError::Invalid(format!("{} is not a git checkout", path.display())))?;
    let top = std::fs::canonicalize(top.trim()).unwrap_or_else(|_| PathBuf::from(top.trim()));
    if top != path {
        return Err(PrepareError::Invalid(format!(
            "{} is inside the checkout at {}; register its top",
            path.display(),
            top.display()
        )));
    }
    let url = match url {
        Some(url) if !url.trim().is_empty() => url.trim().to_owned(),
        _ => git_output(&path, &["remote", "get-url", "origin"])
            .await
            .map_err(|_| {
                PrepareError::Invalid(format!(
                    "{} has no origin remote; pass the repository's URL",
                    path.display()
                ))
            })?
            .trim()
            .to_owned(),
    };
    let registered = RegisteredCheckout { url, path };
    let mut checkouts = registered_checkouts(root);
    checkouts.retain(|c| c.path != registered.path && !same_repository(&c.url, &registered.url));
    checkouts.push(registered.clone());
    save_registry(root, checkouts)?;
    Ok(registered)
}

/// Stop using the checkout at `path`. Returns whether it was registered. Nothing in the
/// checkout is touched.
pub fn unregister_checkout(root: &Path, path: &Path) -> Result<bool, PrepareError> {
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut checkouts = registered_checkouts(root);
    let before = checkouts.len();
    checkouts.retain(|c| c.path != path);
    if checkouts.len() == before {
        return Ok(false);
    }
    save_registry(root, checkouts)?;
    Ok(true)
}

/// Whether two remote URLs name the same repository: scheme, user, and a trailing `.git` aside,
/// so `git@host:o/r.git`, `ssh://git@host/o/r` and `https://host/o/r` match.
fn same_repository(a: &str, b: &str) -> bool {
    fn normalized(url: &str) -> String {
        let url = url.trim();
        let (host, path) = match url.split_once("://") {
            Some((_, rest)) => rest.split_once('/').unwrap_or((rest, "")),
            None => match url.split_once(':') {
                Some((host, path)) if !host.contains('/') => (host, path),
                _ => ("", url),
            },
        };
        let host = host.rsplit('@').next().unwrap_or(host).to_lowercase();
        let path = path.trim_matches('/');
        let path = path.strip_suffix(".git").unwrap_or(path);
        format!("{host}/{path}")
    }
    normalized(a) == normalized(b)
}

/// The project's one checkout on this worker.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct SharedCheckout {
    /// The runtime workspace that holds it: its repositories, or links to the member's.
    pub(super) key: String,
    /// A member's existing checkout.
    pub(super) existing: bool,
    /// The workspace of the issue whose tree is in it.
    pub(super) holder: Option<String>,
    /// In the existing mode, per repository URL: the member's checkout.
    #[serde(default)]
    pub(super) dirs: BTreeMap<String, PathBuf>,
    /// In the existing mode, per repository URL: the branch (`refs/heads/...`) or the commit
    /// the member's checkout was at when the holder took it.
    #[serde(default)]
    pub(super) return_to: BTreeMap<String, String>,
    pub(super) bytes: u64,
    pub(super) last_used_ms: u64,
}

fn handle(key: &str) -> WorkspaceHandle {
    WorkspaceHandle {
        key: key.to_owned(),
    }
}

fn checkout_key(project_id: &str, mode: Mode) -> String {
    let digest = Sha256::digest(project_id.as_bytes());
    let name: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
    let prefix = if mode == Mode::Existing {
        "existing"
    } else {
        "shared"
    };
    format!("{prefix}-{name}")
}

/// The operation a checkout is in the middle of, if any.
pub(crate) async fn unfinished(dir: &Path) -> Option<&'static str> {
    for (name, operation) in [
        ("MERGE_HEAD", "merge"),
        ("rebase-merge", "rebase"),
        ("rebase-apply", "rebase"),
        ("CHERRY_PICK_HEAD", "cherry-pick"),
        ("REVERT_HEAD", "revert"),
        ("BISECT_LOG", "bisect"),
    ] {
        let Ok(path) = git_output(dir, &["rev-parse", "--git-path", name]).await else {
            continue;
        };
        if dir.join(path.trim()).exists() {
            return Some(operation);
        }
    }
    None
}

/// Changed tracked paths and untracked paths that are not ignored.
async fn dirty_paths(dir: &Path) -> Result<Vec<String>, PrepareError> {
    let status = git_output(
        dir,
        &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
    )
    .await?;
    let mut paths = Vec::new();
    let mut entries = status.split('\0').filter(|e| !e.is_empty());
    while let Some(entry) = entries.next() {
        if entry.len() > 3 {
            paths.push(entry[3..].to_owned());
        }
        if entry.starts_with('R') || entry.starts_with('C') {
            entries.next();
        }
    }
    Ok(paths)
}

/// The branch `HEAD` names, as `refs/heads/...`, or the commit of a detached `HEAD`.
async fn current_head(dir: &Path) -> Result<String, PrepareError> {
    if let Ok(name) = git_output(dir, &["symbolic-ref", "--quiet", "HEAD"]).await {
        return Ok(name.trim().to_owned());
    }
    Ok(git_output(dir, &["rev-parse", "HEAD"])
        .await?
        .trim()
        .to_owned())
}

/// Switch a clean checkout to an issue's branch, making it when it does not exist: from the
/// remote's branch of that name, else from the base.
async fn switch_to(dir: &Path, branch: &str, base_ref: &str) -> Result<(), PrepareError> {
    if ref_exists(dir, &format!("refs/heads/{branch}")).await {
        return git(dir, &["switch", "--quiet", branch]).await;
    }
    let remote = format!("refs/remotes/origin/{branch}");
    let base = if ref_exists(dir, &remote).await {
        remote
    } else {
        resolve_base(dir, base_ref).await
    };
    git(
        dir,
        &["switch", "--quiet", "--no-track", "-c", branch, &base],
    )
    .await
}

/// Switch a checkout back to where it was: a branch, or a detached commit.
async fn switch_back(dir: &Path, to: &str) -> Result<(), PrepareError> {
    match to.strip_prefix("refs/heads/") {
        Some(branch) => git(dir, &["switch", "--quiet", branch]).await,
        None => git(dir, &["switch", "--quiet", "--detach", to]).await,
    }
}

/// Make the shared checkout's sparse paths the issue's.
async fn set_sparse(dir: &Path, paths: &[String]) -> Result<(), PrepareError> {
    if paths.is_empty() {
        let sparse = git_output(dir, &["config", "--get", "core.sparseCheckout"])
            .await
            .is_ok_and(|v| v.trim() == "true");
        if sparse {
            git(dir, &["sparse-checkout", "disable"]).await?;
        }
        return Ok(());
    }
    let mut args = vec!["sparse-checkout", "set", "--cone", "--"];
    args.extend(paths.iter().map(String::as_str));
    git(dir, &args).await
}

impl PlainWorktrees {
    /// The member's checkout of every repository of the workspace.
    fn member_dirs(
        &self,
        checkouts: &[Checkout],
    ) -> Result<BTreeMap<String, PathBuf>, PrepareError> {
        let registered = registered_checkouts(&self.root);
        checkouts
            .iter()
            .map(|checkout| {
                registered
                    .iter()
                    .find(|r| same_repository(&r.url, &checkout.url))
                    .map(|r| (checkout.url.clone(), r.path.clone()))
                    .ok_or_else(|| {
                        PrepareError::Invalid(format!(
                            "no checkout of {} is registered on this worker for the existing mode",
                            checkout.url
                        ))
                    })
            })
            .collect()
    }

    /// Where one repository of the project's checkout is.
    fn checkout_dir(
        runtime: &dyn WorkspaceRuntime,
        shared: &SharedCheckout,
        checkout: &Checkout,
    ) -> Option<PathBuf> {
        if shared.existing {
            return shared.dirs.get(&checkout.url).cloned();
        }
        Some(
            runtime
                .paths(&handle(&shared.key))
                .outside
                .join(&checkout.path),
        )
    }

    /// Park the holder of a project's checkout: save its work, take exactly what was saved out
    /// of the tree, and in the existing mode switch back to the member's branch.
    async fn put_away(
        &self,
        state: &mut State,
        runtime: &dyn WorkspaceRuntime,
        project_id: &str,
    ) -> Result<(), PrepareError> {
        let Some(mut shared) = state.checkouts.get(project_id).cloned() else {
            return Ok(());
        };
        let Some(holder) = shared.holder.clone() else {
            return Ok(());
        };
        if let Some(mut workspace) = state.workspaces.get(&holder).cloned() {
            for (index, checkout) in workspace.checkouts.iter_mut().enumerate() {
                let Some(dir) = Self::checkout_dir(runtime, &shared, checkout) else {
                    continue;
                };
                if !dir.join(".git").exists() {
                    continue;
                }
                let branch = format!("refs/heads/{}", checkout.branch);
                if current_head(&dir).await? != branch {
                    tracing::warn!(workspace_id = %holder, dir = %dir.display(), "the checkout was moved off the issue's branch; leaving it as it is");
                    checkout.parked = None;
                    continue;
                }
                let scratch = self.root.join(format!("park-{holder}.idx"));
                let saved = save_and_clear(&dir, &scratch, &holder, index).await?;
                let name = format!("{PARKED_REFS}/{holder}/{index}");
                git(&dir, &["update-ref", &name, &saved.commit]).await?;
                checkout.parked = Some(saved.commit.clone());
                if !shared.existing && workspace.limits.clean_ignored {
                    git(&dir, &["clean", "--quiet", "-fdX"]).await?;
                }
                saved.log(&holder, &dir, "put the issue's work away");
                if let Some(to) = shared.return_to.get(&checkout.url) {
                    give_back(&dir, to).await;
                }
            }
            workspace.kept = Kept::Parked;
            workspace.parked_ms = Some(now_ms());
            state.workspaces.insert(holder.clone(), workspace);
        }
        shared.holder = None;
        shared.return_to.clear();
        state.checkouts.insert(project_id.to_owned(), shared);
        self.save(state).await;
        tracing::info!(workspace_id = %holder, %project_id, "put an issue's work away and gave the checkout back");
        Ok(())
    }

    pub(super) async fn admit_shared(
        &self,
        runtime: &dyn WorkspaceRuntime,
        spec: &v1::WorkspaceSpec,
        in_use: &BTreeSet<String>,
        mode: Mode,
    ) -> Result<(), PrepareError> {
        let project_id = spec.project_id.as_str();
        if project_id.is_empty() {
            return Err(PrepareError::Invalid(
                "a shared checkout needs the workspace's project".to_owned(),
            ));
        }
        let checkouts = checkouts_of(spec)?;
        let members = if mode == Mode::Existing {
            self.member_dirs(&checkouts)?
        } else {
            BTreeMap::new()
        };
        for dir in members.values() {
            if let Some(operation) = unfinished(dir).await {
                return Err(PrepareError::CheckoutUnfinished {
                    path: dir.clone(),
                    operation: operation.to_owned(),
                });
            }
        }
        let mut state = self.state().await;
        let limits = Limits::of(spec.policy.as_ref());
        state.projects.insert(project_id.to_owned(), limits);
        let id = spec.workspace_id.as_str();
        let holder = state
            .checkouts
            .get(project_id)
            .and_then(|c| c.holder.clone());
        if let Some(holder) = holder.filter(|h| h != id) {
            if in_use.contains(&holder) {
                return Err(PrepareError::CheckoutBusy {
                    project_id: project_id.to_owned(),
                    holder,
                });
            }
            self.put_away(&mut state, runtime, project_id).await?;
        }
        let holds = state
            .checkouts
            .get(project_id)
            .is_some_and(|c| c.holder.as_deref() == Some(id));
        if mode == Mode::Existing {
            if !holds {
                for dir in members.values() {
                    let paths = dirty_paths(dir).await?;
                    if !paths.is_empty() {
                        return Err(PrepareError::CheckoutDirty {
                            path: dir.clone(),
                            paths: paths.into_iter().take(DIRTY_PATHS_SHOWN).collect(),
                        });
                    }
                }
            }
            return Ok(());
        }
        let present = state
            .checkouts
            .get(project_id)
            .is_some_and(|c| !c.existing && runtime.paths(&handle(&c.key)).outside.exists());
        if present {
            self.save(&state).await;
            return Ok(());
        }
        let needed: u64 = checkouts
            .iter()
            .map(|c| state.mirrors.get(&c.url).map_or(0, |m| m.bytes))
            .sum();
        let result = self
            .make_room(&mut state, runtime, project_id, id, needed, limits, in_use)
            .await;
        self.save(&state).await;
        result
    }

    pub(super) async fn prepare_shared(
        &self,
        runtime: &dyn WorkspaceRuntime,
        spec: &v1::WorkspaceSpec,
        mode: Mode,
    ) -> Result<WorkspaceHandle, PrepareError> {
        let project_id = spec.project_id.clone();
        if project_id.is_empty() {
            return Err(PrepareError::Invalid(
                "a shared checkout needs the workspace's project".to_owned(),
            ));
        }
        let wanted = checkouts_of(spec)?;
        let existing = mode == Mode::Existing;
        let members = if existing {
            self.member_dirs(&wanted)?
        } else {
            BTreeMap::new()
        };
        let mut state = self.state().await;
        let id = spec.workspace_id.clone();
        let key = checkout_key(&project_id, mode);
        if state
            .checkouts
            .get(&project_id)
            .is_some_and(|c| c.holder.as_ref().is_some_and(|h| *h != id) || c.key != key)
        {
            self.put_away(&mut state, runtime, &project_id).await?;
        }
        let mut shared = match state.checkouts.get(&project_id) {
            Some(shared) if shared.key == key => shared.clone(),
            _ => SharedCheckout {
                key: key.clone(),
                existing,
                ..Default::default()
            },
        };
        let handle = runtime.ensure(&WorkspaceSpec { key: key.clone() }).await?;
        let root = runtime.paths(&handle).outside;
        let mut workspace = state.workspaces.get(&id).cloned().unwrap_or(Workspace {
            mode,
            project_id: project_id.clone(),
            kept: Kept::Parked,
            limits: Limits::of(spec.policy.as_ref()),
            checkouts: Vec::new(),
            bytes: 0,
            last_used_ms: now_ms(),
            parked_ms: None,
            closed_ms: None,
            reader: false,
        });
        workspace.mode = mode;
        if workspace.reader {
            runtime
                .destroy(&WorkspaceHandle { key: id.clone() })
                .await?;
            workspace.reader = false;
            self.release_copies(&mut state, &id, &[]).await;
        }
        for checkout in wanted {
            if !workspace.checkouts.iter().any(|c| c.path == checkout.path) {
                workspace.checkouts.push(checkout);
            }
        }
        let holds = shared.holder.as_deref() == Some(id.as_str());
        for (index, checkout) in workspace.checkouts.iter_mut().enumerate() {
            let target = root.join(&checkout.path);
            let repository = spec
                .repositories
                .iter()
                .find(|r| r.url == checkout.url)
                .cloned()
                .unwrap_or_else(|| v1::RepositorySpec {
                    url: checkout.url.clone(),
                    ..Default::default()
                });
            let dir = if existing {
                let Some(member) = members.get(&checkout.url).cloned() else {
                    continue;
                };
                link(&target, &member).await?;
                if !holds {
                    shared
                        .return_to
                        .insert(checkout.url.clone(), current_head(&member).await?);
                    switch_to(&member, &checkout.branch, &repository.base_ref).await?;
                }
                shared.dirs.insert(checkout.url.clone(), member.clone());
                member
            } else {
                if !holds || !target.join(".git").exists() {
                    let mirror = self
                        .sync_mirror(
                            &mut state,
                            &checkout.url,
                            Shape::of(&repository),
                            repository.depth,
                        )
                        .await?;
                    if target.join(".git").exists() {
                        switch_to(&target, &checkout.branch, &repository.base_ref).await?;
                        set_sparse(&target, &checkout.sparse_paths).await?;
                    } else {
                        Self::add_worktree(&mirror, &target, checkout, &repository.base_ref)
                            .await?;
                    }
                }
                target
            };
            if let Some(commit) = checkout.parked.take() {
                restore(&dir, &commit, &self.root.join(format!("restore-{id}.idx"))).await?;
                let name = format!("{PARKED_REFS}/{id}/{index}");
                let _ = git(&dir, &["update-ref", "-d", &name]).await;
            }
        }
        shared.holder = Some(id.clone());
        shared.last_used_ms = now_ms();
        if !existing {
            shared.bytes = dir_size(root).await;
            for checkout in &workspace.checkouts {
                let size = dir_size(self.mirror_dir(&checkout.url)).await;
                if let Some(mirror) = state.mirrors.get_mut(&checkout.url) {
                    mirror.bytes = size;
                }
            }
        }
        workspace.kept = Kept::Ready;
        workspace.parked_ms = None;
        workspace.last_used_ms = now_ms();
        workspace.bytes = 0;
        if spec.policy.is_some() {
            workspace.limits = Limits::of(spec.policy.as_ref());
        }
        workspace.project_id = project_id.clone();
        state.workspaces.insert(id, workspace);
        state.checkouts.insert(project_id, shared);
        self.save(&state).await;
        Ok(handle)
    }

    /// The issue closed: its uncommitted work leaves the checkout, as a closed worktree's does,
    /// but only after a copy is saved under a recovery ref; its parked state is removed. Its
    /// branch stays.
    pub(super) async fn release_shared(
        &self,
        state: &mut State,
        runtime: &dyn WorkspaceRuntime,
        id: &str,
    ) -> Result<(), PrepareError> {
        let Some(workspace) = state.workspaces.get(id).cloned() else {
            return Ok(());
        };
        let project_id = workspace.project_id.clone();
        let mut shared = state.checkouts.get(&project_id).cloned();
        for (index, checkout) in workspace.checkouts.iter().enumerate() {
            let dir = shared
                .as_ref()
                .and_then(|s| Self::checkout_dir(runtime, s, checkout));
            if let Some(shared) = shared.as_mut().filter(|s| s.holder.as_deref() == Some(id))
                && let Some(dir) = dir.as_ref().filter(|d| d.join(".git").exists())
                && current_head(dir).await? == format!("refs/heads/{}", checkout.branch)
            {
                let scratch = self.root.join(format!("release-{id}.idx"));
                let saved = save_and_clear(dir, &scratch, id, index).await?;
                saved.log(id, dir, "the issue closed; took its uncommitted work out");
                if let Some(to) = shared.return_to.get(&checkout.url) {
                    give_back(dir, to).await;
                }
            }
            if checkout.parked.is_some() {
                let name = format!("{PARKED_REFS}/{id}/{index}");
                let refs = if workspace.mode == Mode::Existing {
                    dir
                } else {
                    Some(self.mirror_dir(&checkout.url))
                };
                if let Some(refs) = refs {
                    let _ = git(&refs, &["update-ref", "-d", &name]).await;
                }
            }
        }
        if let Some(mut shared) = shared.filter(|s| s.holder.as_deref() == Some(id)) {
            shared.holder = None;
            shared.return_to.clear();
            state.checkouts.insert(project_id, shared);
        }
        state.workspaces.remove(id);
        Ok(())
    }

    /// In the existing mode, give the member's checkout back once nothing of its holder runs.
    pub(super) async fn settle_existing(
        &self,
        runtime: &dyn WorkspaceRuntime,
        in_use: &BTreeSet<String>,
    ) {
        let mut state = self.state().await;
        let projects: Vec<String> = state
            .checkouts
            .iter()
            .filter(|(_, c)| c.existing && c.holder.as_ref().is_some_and(|h| !in_use.contains(h)))
            .map(|(project, _)| project.clone())
            .collect();
        for project_id in projects {
            if let Err(error) = self.put_away(&mut state, runtime, &project_id).await {
                tracing::warn!(%error, %project_id, "could not give the member's checkout back");
            }
        }
    }
}

/// What [`save_and_clear`] did to one checkout.
struct Saved {
    /// The commit of the checkout's tracked and untracked files on top of its `HEAD`.
    commit: String,
    /// The recovery ref that keeps it, when anything differed from `HEAD`.
    recovery: Option<String>,
    /// How many paths were taken out of the tree.
    taken: usize,
    /// Paths that changed after the save, left as they are.
    left: Vec<String>,
}

impl Saved {
    fn log(&self, workspace_id: &str, dir: &Path, what: &str) {
        if let Some(recovery) = &self.recovery {
            tracing::info!(
                %workspace_id,
                dir = %dir.display(),
                recovery_ref = %recovery,
                paths = self.taken,
                "{what}; a copy is kept under {recovery} (git restore --source {recovery} -- <path> brings a file back)"
            );
        }
        if !self.left.is_empty() {
            tracing::warn!(
                %workspace_id,
                dir = %dir.display(),
                left = ?self.left,
                "paths that changed after the save were left in the checkout as they are"
            );
        }
    }
}

/// Save a checkout's tracked and untracked files under a recovery ref, then take out of the tree
/// exactly what was saved. Recovery refs older than [`RECOVERY_KEPT_MS`] go first.
async fn save_and_clear(
    dir: &Path,
    scratch: &Path,
    workspace_id: &str,
    index: usize,
) -> Result<Saved, PrepareError> {
    prune_recovery(dir).await;
    let commit = snapshot(dir, scratch).await?;
    let changed = git(dir, &["diff", "--quiet", "HEAD", &commit])
        .await
        .is_err();
    let recovery = if changed {
        let name = format!("{RECOVERY_REFS}/{workspace_id}/{}-{index}", now_ms());
        git(dir, &["update-ref", &name, &commit]).await?;
        Some(name)
    } else {
        None
    };
    let taken = clear_saved(dir, &commit).await?;
    let left = dirty_paths(dir).await?;
    Ok(Saved {
        commit,
        recovery,
        taken,
        left,
    })
}

/// Take a saved commit's changes out of the checkout: each path the commit changes from `HEAD`
/// goes back to `HEAD` (a new one is removed) only while the tree still has it exactly as the
/// commit saved it. Returns how many paths were taken out.
async fn clear_saved(dir: &Path, commit: &str) -> Result<usize, PrepareError> {
    let raw = git_output(
        dir,
        &[
            "diff",
            "-z",
            "--raw",
            "--no-renames",
            "--no-abbrev",
            "HEAD",
            commit,
        ],
    )
    .await?;
    let mut fields = raw.split('\0');
    let mut entries = Vec::new();
    while let Some(meta) = fields.next() {
        let Some(path) = fields.next() else {
            break;
        };
        let parts: Vec<&str> = meta.trim_start_matches(':').split(' ').collect();
        if let [_, mode, _, blob, status, ..] = parts.as_slice() {
            entries.push((
                status.starts_with('A'),
                status.starts_with('D'),
                (*mode).to_owned(),
                (*blob).to_owned(),
                path.to_owned(),
            ));
        }
    }
    let mut files = Vec::new();
    let mut as_saved = vec![false; entries.len()];
    for (at, (_, deleted, mode, _, path)) in entries.iter().enumerate() {
        let file = dir.join(path);
        let metadata = tokio::fs::symlink_metadata(&file).await.ok();
        as_saved[at] = match metadata {
            None => *deleted,
            Some(_) if *deleted => false,
            Some(metadata) if mode == "120000" => {
                metadata.file_type().is_symlink()
                    && link_blob(dir, &file).await.as_deref() == Some(entries[at].3.as_str())
            }
            Some(metadata) => {
                if metadata.is_file() && !path.contains('\n') {
                    files.push(at);
                }
                false
            }
        };
    }
    if !files.is_empty() {
        let input: String = files
            .iter()
            .map(|&at| format!("{}\n", entries[at].4))
            .collect();
        let ids = run_git(
            dir,
            &["hash-object", "--stdin-paths"],
            &[],
            Some(input.as_bytes()),
        )
        .await?;
        for (&at, id) in files.iter().zip(ids.lines()) {
            as_saved[at] = id.trim() == entries[at].3;
        }
    }
    let mut tracked = Vec::new();
    let mut added = Vec::new();
    for ((is_new, _, _, _, path), as_saved) in entries.into_iter().zip(as_saved) {
        if !as_saved {
            continue;
        }
        if is_new {
            added.push(path);
        } else {
            tracked.push(path);
        }
    }
    let list = |paths: &[String]| {
        paths
            .iter()
            .flat_map(|p| [p.as_bytes(), b"\0"])
            .flatten()
            .copied()
            .collect::<Vec<u8>>()
    };
    if !tracked.is_empty() {
        run_git(
            dir,
            &[
                "--literal-pathspecs",
                "checkout",
                "--quiet",
                "HEAD",
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
            ],
            &[],
            Some(&list(&tracked)),
        )
        .await?;
    }
    if !added.is_empty() {
        run_git(
            dir,
            &[
                "--literal-pathspecs",
                "rm",
                "--cached",
                "--quiet",
                "--ignore-unmatch",
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
            ],
            &[],
            Some(&list(&added)),
        )
        .await?;
        for path in &added {
            let file = dir.join(path);
            if tokio::fs::remove_file(&file).await.is_err() {
                continue;
            }
            let mut parent = file.parent();
            while let Some(next) = parent.filter(|p| *p != dir) {
                if tokio::fs::remove_dir(next).await.is_err() {
                    break;
                }
                parent = next.parent();
            }
        }
    }
    Ok(tracked.len() + added.len())
}

/// The blob id `git add` would store for a symbolic link as it is now.
async fn link_blob(dir: &Path, file: &Path) -> Option<String> {
    let target = tokio::fs::read_link(file).await.ok()?;
    let target = target.to_str()?.to_owned();
    run_git(
        dir,
        &["hash-object", "--stdin"],
        &[],
        Some(target.as_bytes()),
    )
    .await
    .ok()
    .map(|id| id.trim().to_owned())
}

/// Remove the recovery refs older than [`RECOVERY_KEPT_MS`].
async fn prune_recovery(dir: &Path) {
    let Ok(refs) = git_output(dir, &["for-each-ref", "--format=%(refname)", RECOVERY_REFS]).await
    else {
        return;
    };
    let cutoff = now_ms().saturating_sub(RECOVERY_KEPT_MS);
    for name in refs.lines() {
        let saved_ms = name
            .rsplit('/')
            .next()
            .and_then(|last| last.split('-').next())
            .and_then(|ms| ms.parse::<u64>().ok());
        if saved_ms.is_some_and(|ms| ms < cutoff) {
            let _ = git(dir, &["update-ref", "-d", name]).await;
        }
    }
}

/// Switch a member's checkout back to where it was. When something left in the tree is in the
/// way, the checkout stays on the issue's branch, and the next assignment is refused as
/// `CHECKOUT_DIRTY` until the member deals with it.
async fn give_back(dir: &Path, to: &str) {
    if let Err(error) = switch_back(dir, to).await {
        tracing::warn!(%error, dir = %dir.display(), "could not switch the member's checkout back; it stays on the issue's branch");
    }
}

/// The link in the existing mode's workspace that leads to the member's checkout.
async fn link(target: &Path, member: &Path) -> Result<(), PrepareError> {
    match tokio::fs::read_link(target).await {
        Ok(current) if current == member => return Ok(()),
        Ok(_) => {
            tokio::fs::remove_file(target)
                .await
                .map_err(|e| PrepareError::Invalid(format!("{}: {e}", target.display())))?;
        }
        Err(_) if target.exists() => {
            return Err(PrepareError::Invalid(format!(
                "{} exists and is not a link to the member's checkout",
                target.display()
            )));
        }
        Err(_) => {}
    }
    if let Some(parent) = target.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| PrepareError::Invalid(format!("{}: {e}", parent.display())))?;
    }
    #[cfg(unix)]
    let linked = tokio::fs::symlink(member, target).await;
    #[cfg(not(unix))]
    let linked: std::io::Result<()> = Err(std::io::Error::other("links need a Unix system"));
    linked.map_err(|e| PrepareError::Invalid(format!("link {}: {e}", target.display())))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::{clear_saved, same_repository, snapshot};

    fn git(dir: &std::path::Path, args: &[&str]) -> String {
        let output = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}");
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    /// What changes between the save and the clean stays: only paths still exactly as saved
    /// leave the tree.
    #[tokio::test]
    async fn only_what_was_saved_leaves_the_tree() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("repo");
        std::fs::create_dir_all(dir.join("src")).unwrap();
        git(&dir, &["init", "--quiet", "-b", "main"]);
        for (path, text) in [("a.txt", "a\n"), ("b.txt", "b\n"), ("gone.txt", "gone\n")] {
            std::fs::write(dir.join(path), text).unwrap();
        }
        git(&dir, &["add", "--all"]);
        git(&dir, &["commit", "--quiet", "-m", "first"]);

        std::fs::write(dir.join("a.txt"), "a changed\n").unwrap();
        std::fs::write(dir.join("b.txt"), "b changed\n").unwrap();
        std::fs::remove_file(dir.join("gone.txt")).unwrap();
        std::fs::write(dir.join("src/new.rs"), "new\n").unwrap();
        std::fs::write(dir.join("later.txt"), "will change\n").unwrap();
        let commit = snapshot(&dir, &temp.path().join("scratch.idx"))
            .await
            .unwrap();

        std::fs::write(dir.join("b.txt"), "b changed again\n").unwrap();
        std::fs::write(dir.join("later.txt"), "changed after the save\n").unwrap();
        std::fs::write(dir.join("created-after.txt"), "not saved\n").unwrap();

        let taken = clear_saved(&dir, &commit).await.unwrap();
        assert_eq!(taken, 3, "a.txt, gone.txt and src/new.rs");
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "a\n");
        assert_eq!(
            std::fs::read_to_string(dir.join("gone.txt")).unwrap(),
            "gone\n"
        );
        assert!(!dir.join("src").exists(), "an emptied directory goes");
        assert_eq!(
            std::fs::read_to_string(dir.join("b.txt")).unwrap(),
            "b changed again\n"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("later.txt")).unwrap(),
            "changed after the save\n"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("created-after.txt")).unwrap(),
            "not saved\n"
        );
        assert_eq!(
            git(&dir, &["show", &format!("{commit}:src/new.rs")]),
            "new",
            "the saved commit has everything"
        );
    }

    /// Whether the repository at `dir` lacks the object, without fetching it.
    fn absent(dir: &std::path::Path, object: &str) -> bool {
        !std::process::Command::new("git")
            .args(["cat-file", "-e", object])
            .current_dir(dir)
            .env("GIT_NO_LAZY_FETCH", "1")
            .output()
            .unwrap()
            .status
            .success()
    }

    /// In a blobless clone with a sparse checkout, the save takes only what the checkout changed
    /// and fetches nothing: the blobs the checkout leaves out stay promised, and their entries
    /// keep their object ids.
    #[tokio::test]
    async fn a_sparse_blobless_checkout_is_saved_without_fetching_what_it_left_out() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        std::fs::create_dir_all(source.join("in")).unwrap();
        std::fs::create_dir_all(source.join("out")).unwrap();
        for (path, text) in [
            ("in/a.txt", "a\n"),
            ("out/b.txt", "b\n"),
            ("out/c.txt", "c\n"),
        ] {
            std::fs::write(source.join(path), text).unwrap();
        }
        git(&source, &["init", "--quiet", "-b", "main"]);
        git(&source, &["config", "uploadpack.allowFilter", "true"]);
        git(
            &source,
            &["config", "uploadpack.allowAnySHA1InWant", "true"],
        );
        git(&source, &["add", "--all"]);
        git(&source, &["commit", "--quiet", "-m", "first"]);

        let url = format!("file://{}", source.display());
        git(
            temp.path(),
            &[
                "clone",
                "--quiet",
                "--filter=blob:none",
                "--no-checkout",
                &url,
                "repo",
            ],
        );
        let dir = temp.path().join("repo");
        git(&dir, &["sparse-checkout", "set", "--cone", "in"]);
        git(&dir, &["checkout", "--quiet", "main"]);
        let left_out = git(&dir, &["rev-parse", "HEAD:out/b.txt"]);
        assert!(absent(&dir, &left_out), "the clone promises out/b.txt");
        git(&dir, &["remote", "set-url", "origin", "file:///nowhere"]);

        std::fs::write(dir.join("in/a.txt"), "a changed\n").unwrap();
        std::fs::write(dir.join("in/new.txt"), "new\n").unwrap();
        let commit = snapshot(&dir, &temp.path().join("scratch.idx"))
            .await
            .unwrap();

        assert_eq!(
            git(
                &dir,
                &[
                    "diff-tree",
                    "-r",
                    "--name-only",
                    "--no-renames",
                    "HEAD",
                    &commit
                ]
            ),
            "in/a.txt\nin/new.txt"
        );
        assert_eq!(git(&dir, &["show", &format!("{commit}:in/new.txt")]), "new");
        assert_eq!(
            git(&dir, &["rev-parse", &format!("{commit}:out/b.txt")]),
            left_out,
            "an entry the checkout leaves out keeps its object id"
        );
        assert!(absent(&dir, &left_out), "and is not fetched");
    }

    #[test]
    fn remote_urls_of_one_repository_match() {
        assert!(same_repository(
            "git@github.com:Owner/repo.git",
            "https://github.com/Owner/repo"
        ));
        assert!(same_repository(
            "ssh://git@github.com/Owner/repo",
            "https://user@GitHub.com/Owner/repo.git/"
        ));
        assert!(same_repository("file:///tmp/x/repo.git", "/tmp/x/repo"));
        assert!(!same_repository(
            "https://github.com/Owner/repo",
            "https://github.com/Owner/other"
        ));
    }
}
