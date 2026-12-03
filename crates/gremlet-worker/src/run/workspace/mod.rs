//! Workspace preparation (sections 7.2 and 7.7): the directory an issue's runs work in, made
//! through the [`WorkspaceRuntime`] under the project's workspace policy.
//!
//! [`WorkspacePreparer`] is the seam the supervisor calls. [`PlainWorktrees`] implements the
//! `worktree` mode: one bare mirror per repository under `<root>/repos`, fetched in the most
//! complete shape any workspace needs (full, blobless, or shallow), and one git worktree per
//! repository in each workspace, sparse to the policy's paths. A workspace without repositories
//! is a plain folder (NCW-1). A workspace that exists is left as it is, so every run of an issue
//! works in the same tree (RUN-7).
//!
//! Limits and disk are accounted per project. When a new workspace would pass the project's
//! `max_workspaces`, its disk budget, or the worker's free-disk threshold, space is freed in this
//! order: closed issues' workspaces kept warm, then the least recently used waiting workspace is
//! parked. Parking saves the tracked and untracked files of every checkout as a commit under
//! `refs/gremlet/parked/` in the mirror, removes the directory, and the next run restores it on
//! its branch. A workspace in use is never touched. When nothing is left to free, the
//! assignment is refused with a named blocked reason.
//!
//! The `shared` and `existing` modes, where an issue's workspace is its branch and its parked
//! state in one checkout per project, are in [`shared`].

mod mirror_reads;
mod readers;
mod shared;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use gremlet_harness::{IsolationLevel, WorkspaceHandle, WorkspaceRuntime, WorkspaceSpec};
use gremlet_proto::v1;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use tokio::io::AsyncWriteExt as _;

pub(crate) use readers::readers_text;
pub(crate) use shared::unfinished;
pub use shared::{
    RegisteredCheckout, register_checkout, registered_checkouts, unregister_checkout,
};

const STATE_FILE: &str = "workspaces.json";
const PARKED_REFS: &str = "refs/gremlet/parked";

/// A size as a person reads it: megabytes below a gigabyte, gigabytes with one decimal above.
fn readable_size(bytes: u64) -> String {
    const MB: u64 = 1_000_000;
    const GB: u64 = 1_000_000_000;
    if bytes >= GB {
        let tenths = (bytes + GB / 20) / (GB / 10);
        format!("{}.{} GB", tenths / 10, tenths % 10)
    } else {
        format!("{} MB", ((bytes + MB / 2) / MB).max(1))
    }
}

/// Why there is no room for a workspace, and what to do, for the person who reads the refusal on
/// the issue. The workspace's size is an estimate from an earlier workspace of the same
/// repository, so it is left out when there is none.
fn disk_pressure_text(needed: u64, used: u64, budget: u64, free: u64, min_free: u64) -> String {
    let workspace = if needed > 0 {
        format!(
            ", and this run's workspace needs about {} more",
            readable_size(needed)
        )
    } else {
        String::new()
    };
    if budget > 0 && used.saturating_add(needed) > budget {
        return format!(
            "this project has used its disk budget on the worker: its workspaces there hold {} of {}{workspace}. Raise the project's disk budget, or wait until its other runs finish; the run starts again once there is room.",
            readable_size(used),
            readable_size(budget),
        );
    }
    let total = needed.saturating_add(min_free);
    let need = if needed > 0 {
        format!(
            "{} free before it starts this run: about {} for the run's workspace and {} kept free",
            readable_size(total),
            readable_size(needed),
            readable_size(min_free),
        )
    } else {
        format!(
            "at least {} free before it starts a run",
            readable_size(total)
        )
    };
    format!(
        "the computer running the worker is low on disk space: {} is free, and the worker needs {need}. Free up space on that computer; the run starts again once there is room.",
        readable_size(free),
    )
}

/// Why a workspace could not be prepared.
#[derive(Debug, thiserror::Error)]
pub enum PrepareError {
    /// The runtime refused or failed.
    #[error(transparent)]
    Runtime(#[from] gremlet_harness::Error),
    /// A git command failed.
    #[error("git {command}: {message}")]
    Git {
        /// The git sub-command.
        command: String,
        /// What git printed on standard error.
        message: String,
    },
    /// The specification cannot be honoured on this worker.
    #[error("{0}")]
    Invalid(String),
    /// The project's disk budget or the worker's free-disk threshold is reached and nothing
    /// safe to remove is left.
    #[error("{}", disk_pressure_text(*needed_bytes, *used_bytes, *budget_bytes, *free_bytes, *min_free_bytes))]
    DiskPressure {
        /// The project the workspace belongs to.
        project_id: String,
        /// What the new workspace is expected to take.
        needed_bytes: u64,
        /// What the project holds on this worker.
        used_bytes: u64,
        /// The project's budget; zero for none.
        budget_bytes: u64,
        /// Free space on the worker's disk; zero when no threshold is set.
        free_bytes: u64,
        /// The free space the worker keeps on its disk beside the new workspace; zero for none.
        min_free_bytes: u64,
        /// What holds the project's space.
        parts: Vec<v1::DiskPart>,
    },
    /// The project's most workspaces on this worker are reached and every one is in use.
    #[error(
        "workspace_limit: project {project_id} has {limit} workspaces on this worker and every one is in use"
    )]
    WorkspaceLimit {
        /// The project the workspace belongs to.
        project_id: String,
        /// The project's `max_workspaces`.
        limit: u32,
    },
    /// In the shared and existing modes: another issue holds the project's checkout with a
    /// running attempt or a live background command.
    #[error("checkout_busy: the checkout of project {project_id} is in use by workspace {holder}")]
    CheckoutBusy {
        /// The project the checkout belongs to.
        project_id: String,
        /// The workspace of the issue that holds it.
        holder: String,
    },
    /// In the existing mode: the member's checkout has uncommitted changes or untracked files
    /// that belong to no issue, so Gremlet leaves it as it is.
    #[error("checkout_dirty: {path} has changes of its own: {}", paths.join(", "))]
    CheckoutDirty {
        /// The member's checkout.
        path: PathBuf,
        /// The first of the changed paths.
        paths: Vec<String>,
    },
    /// In the existing mode: the member's checkout is in the middle of an operation.
    #[error("checkout_unfinished: {path} is in the middle of a {operation}")]
    CheckoutUnfinished {
        /// The member's checkout.
        path: PathBuf,
        /// `merge`, `rebase`, `cherry-pick`, `revert`, or `bisect`.
        operation: String,
    },
}

impl PrepareError {
    /// The blocked reason a refusal carries, when the run can run here once the cause is gone.
    pub fn blocked_reason(&self) -> v1::BlockedReason {
        match self {
            Self::DiskPressure { .. } => v1::BlockedReason::DiskPressure,
            Self::WorkspaceLimit { .. } => v1::BlockedReason::WorkspaceLimit,
            Self::CheckoutBusy { .. } => v1::BlockedReason::CheckoutBusy,
            Self::CheckoutDirty { .. } => v1::BlockedReason::CheckoutDirty,
            Self::CheckoutUnfinished { .. } => v1::BlockedReason::CheckoutUnfinished,
            _ => v1::BlockedReason::Unspecified,
        }
    }

    /// What holds the space, with [`PrepareError::DiskPressure`].
    pub fn disk_parts(&self) -> Vec<v1::DiskPart> {
        match self {
            Self::DiskPressure { parts, .. } => parts.clone(),
            _ => Vec::new(),
        }
    }
}

/// What a preparer reports in every heartbeat (section 7.7).
#[derive(Debug, Clone, Default)]
pub struct WorkspaceReport {
    /// Every repository held here.
    pub repositories: Vec<v1::RepositoryHolding>,
    /// Disk use per project.
    pub projects: Vec<v1::ProjectDisk>,
}

/// The workspace of a read-access team, as [`WorkspacePreparer::prepare_reader`] made it.
#[derive(Debug, Clone)]
pub struct ReaderWorkspace {
    pub handle: WorkspaceHandle,
    /// The reader copies linked into the workspace and shared with other readers, which the
    /// run's processes must be confined from writing. Empty when the runtime binds the copies
    /// read-only, or when they are the workspace's own.
    pub linked: Vec<PathBuf>,
    /// Each checkout's directory relative to the workspace root, and the commit it holds.
    pub pinned: Vec<(PathBuf, String)>,
}

/// Makes and removes the workspace of one issue.
#[async_trait]
pub trait WorkspacePreparer: Send + Sync {
    /// Make room for the workspace before an assignment is taken: park or remove what the
    /// project's policy allows. `in_use` names the workspaces with a running attempt or a live
    /// background command, which are never touched. Fails with
    /// [`PrepareError::DiskPressure`] or [`PrepareError::WorkspaceLimit`] when there is no room.
    async fn admit(
        &self,
        _runtime: &dyn WorkspaceRuntime,
        _spec: &v1::WorkspaceSpec,
        _in_use: &BTreeSet<String>,
    ) -> Result<(), PrepareError> {
        Ok(())
    }

    /// Create the workspace if it does not exist, restore it if it was parked, and bring its
    /// repositories in. Idempotent: a workspace that exists is returned as it is.
    async fn prepare(
        &self,
        runtime: &dyn WorkspaceRuntime,
        spec: &v1::WorkspaceSpec,
    ) -> Result<WorkspaceHandle, PrepareError>;

    /// The workspace of a read-access team (section 7.7): each repository at the commit the run
    /// pins (the head of its branch when the branch exists here, else its base), never a
    /// writer's checkout. Readers of one commit share one copy where nothing can write it: the
    /// runtime binds it read-only, or it is linked when `confined` promises that the run's
    /// processes cannot write under [`ReaderWorkspace::linked`]. Otherwise each repository is a
    /// private copy in the workspace. A writer's checkouts already in the workspace are parked
    /// first, and come back when a writing team prepares it again.
    async fn prepare_reader(
        &self,
        runtime: &dyn WorkspaceRuntime,
        spec: &v1::WorkspaceSpec,
        confined: bool,
    ) -> Result<ReaderWorkspace, PrepareError> {
        let _ = (runtime, spec, confined);
        Err(PrepareError::Invalid(
            "this worker cannot prepare a read-access team's workspace".to_owned(),
        ))
    }

    /// Fetch the spec's repositories into this worker's mirrors without making a workspace, so
    /// that an issue moved here later finds them (section 7.7). A repository this worker lacks
    /// is cloned without holding up the workspaces of other repositories.
    async fn prefetch(&self, spec: &v1::WorkspaceSpec) -> Result<(), PrepareError> {
        let _ = spec;
        Err(PrepareError::Invalid(
            "this worker cannot fetch repositories ahead of a move".to_owned(),
        ))
    }

    /// The bare mirror of `repository` that the repository tools of a team without a checkout
    /// read (section 20.8): cloned blobless when this worker has none, and fetched when its
    /// last fetch is older than `fresh`. A read fetches the blobs it needs.
    async fn read_mirror(
        &self,
        repository: &v1::RepositorySpec,
        fresh: Duration,
    ) -> Result<PathBuf, PrepareError> {
        let _ = (repository, fresh);
        Err(PrepareError::Invalid(
            "this worker keeps no mirrors to read repositories from".to_owned(),
        ))
    }

    /// The issue closed: delete the workspace, or keep it warm when its policy says so.
    async fn release(
        &self,
        runtime: &dyn WorkspaceRuntime,
        workspace: &WorkspaceHandle,
    ) -> Result<(), PrepareError>;

    /// The directory an issue's workspace is in on this worker now, where a person's terminal
    /// opens (section 7.8). `None` when it is not here: never made, parked, or, in the shared
    /// and existing modes, while another issue holds the checkout.
    async fn directory(
        &self,
        runtime: &dyn WorkspaceRuntime,
        workspace_id: &str,
    ) -> Option<PathBuf> {
        let dir = runtime
            .paths(&WorkspaceHandle {
                key: workspace_id.to_owned(),
            })
            .outside;
        dir.is_dir().then_some(dir)
    }

    /// The repositories held and the disk each project uses, for the heartbeat.
    async fn report(&self, _in_use: &BTreeSet<String>) -> WorkspaceReport {
        WorkspaceReport::default()
    }

    /// Give back what no attempt or background command uses any more: in the existing mode the
    /// member's checkout returns to where the member left it. Called when an attempt ends and
    /// before every heartbeat.
    async fn settle(&self, _runtime: &dyn WorkspaceRuntime, _in_use: &BTreeSet<String>) {}
}

/// The `worktree` mode: git worktrees from bare mirrors kept under `<root>/repos`, with the
/// workspace records in `<root>/workspaces.json`.
#[derive(Debug)]
pub struct PlainWorktrees {
    root: PathBuf,
    min_free_bytes: u64,
    state: tokio::sync::Mutex<Option<State>>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct State {
    workspaces: BTreeMap<String, Workspace>,
    mirrors: BTreeMap<String, Mirror>,
    projects: BTreeMap<String, Limits>,
    /// The one checkout per project of the shared and existing modes.
    #[serde(default)]
    checkouts: BTreeMap<String, shared::SharedCheckout>,
    /// The reader copies under `<root>/readers`, by directory name.
    #[serde(default)]
    reader_copies: BTreeMap<String, readers::ReaderCopy>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
struct Limits {
    max_workspaces: u32,
    disk_budget_bytes: u64,
    keep_warm: u32,
    /// In the shared mode: ignored files are cleaned when the checkout passes on.
    #[serde(default)]
    clean_ignored: bool,
}

impl Limits {
    fn of(policy: Option<&v1::WorkspacePolicy>) -> Self {
        let policy = policy.cloned().unwrap_or_default();
        Self {
            max_workspaces: policy.max_workspaces,
            disk_budget_bytes: policy.disk_budget_bytes,
            keep_warm: if policy.after_issue() == v1::AfterIssue::KeepWarm {
                policy.keep_warm
            } else {
                0
            },
            clean_ignored: policy.ignored_files() == v1::IgnoredFiles::Clean,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kept {
    /// The directory exists.
    Ready,
    /// Saved in the mirrors, no directory.
    Parked,
    /// The issue closed and the directory is kept by `keep_warm`.
    Warm,
}

/// How an issue's workspace is made (section 7.7).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    /// A worktree of its own.
    #[default]
    Worktree,
    /// In a container: a clone of its own that borrows the mirror's objects.
    Clone,
    /// Its branch and parked state in the project's one checkout.
    Shared,
    /// Its branch and parked state in a member's checkout.
    Existing,
}

impl Mode {
    fn of(spec: &v1::WorkspaceSpec) -> Self {
        match spec.policy.as_ref().map(v1::WorkspacePolicy::mode) {
            Some(v1::WorkspaceMode::Shared) => Self::Shared,
            Some(v1::WorkspaceMode::Existing) => Self::Existing,
            Some(v1::WorkspaceMode::Clone) => Self::Clone,
            _ => Self::Worktree,
        }
    }

    /// The workspace is a directory of its own, rather than a branch in a checkout.
    fn own_directory(self) -> bool {
        matches!(self, Self::Worktree | Self::Clone)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Workspace {
    #[serde(default)]
    mode: Mode,
    project_id: String,
    kept: Kept,
    limits: Limits,
    checkouts: Vec<Checkout>,
    bytes: u64,
    last_used_ms: u64,
    parked_ms: Option<u64>,
    closed_ms: Option<u64>,
    /// A read-access team's workspace: its checkouts are reader copies, and `checkouts` holds
    /// only what a writer parked before.
    #[serde(default)]
    reader: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Checkout {
    url: String,
    path: PathBuf,
    branch: String,
    sparse_paths: Vec<String>,
    /// The commit that holds the parked tree.
    parked: Option<String>,
}

/// Fetch shapes, from the least to the most complete.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Shape {
    Shallow,
    Blobless,
    Full,
}

impl Shape {
    fn of(repository: &v1::RepositorySpec) -> Self {
        match repository.fetch() {
            v1::FetchShape::Full => Self::Full,
            v1::FetchShape::Shallow => Self::Shallow,
            v1::FetchShape::Blobless | v1::FetchShape::Unspecified => Self::Blobless,
        }
    }

    fn proto(self) -> v1::FetchShape {
        match self {
            Self::Shallow => v1::FetchShape::Shallow,
            Self::Blobless => v1::FetchShape::Blobless,
            Self::Full => v1::FetchShape::Full,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Mirror {
    shape: Shape,
    depth: u32,
    bytes: u64,
    fetched_ms: u64,
    clone_millis: u64,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn timestamp(ms: u64) -> prost_types::Timestamp {
    (UNIX_EPOCH + Duration::from_millis(ms)).into()
}

impl PlainWorktrees {
    /// Mirrors under `root/repos`, records in `root/workspaces.json`. No free-disk threshold.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            min_free_bytes: 0,
            state: tokio::sync::Mutex::new(None),
        }
    }

    /// Refuse a new workspace that would leave less than `bytes` free on the disk (section 7.4).
    #[must_use]
    pub fn with_min_free_bytes(mut self, bytes: u64) -> Self {
        self.min_free_bytes = bytes;
        self
    }

    fn repos(&self) -> PathBuf {
        self.root.join("repos")
    }

    fn mirror_dir(&self, url: &str) -> PathBuf {
        let digest = Sha256::digest(url.as_bytes());
        let name: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
        self.repos().join(format!("{name}.git"))
    }

    async fn state(&self) -> tokio::sync::MappedMutexGuard<'_, State> {
        let mut guard = self.state.lock().await;
        if guard.is_none() {
            let path = self.root.join(STATE_FILE);
            let state = match tokio::fs::read(&path).await {
                Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
                    tracing::warn!(%error, "the workspace records are unreadable; starting empty");
                    State::default()
                }),
                Err(_) => State::default(),
            };
            *guard = Some(state);
        }
        tokio::sync::MutexGuard::map(guard, |state| state.get_or_insert_with(State::default))
    }

    async fn save(&self, state: &State) {
        let path = self.root.join(STATE_FILE);
        let temporary = self.root.join(format!("{STATE_FILE}.tmp"));
        let result = async {
            tokio::fs::create_dir_all(&self.root).await?;
            let bytes = serde_json::to_vec_pretty(state).map_err(std::io::Error::other)?;
            tokio::fs::write(&temporary, bytes).await?;
            tokio::fs::rename(&temporary, &path).await
        }
        .await;
        if let Err(error) = result {
            tracing::warn!(%error, "could not save the workspace records");
        }
    }

    /// Bring the mirror of `url` to at least `shape` and fetch it.
    async fn sync_mirror(
        &self,
        state: &mut State,
        url: &str,
        shape: Shape,
        depth: u32,
    ) -> Result<PathBuf, PrepareError> {
        let dir = self.mirror_dir(url);
        let started = Instant::now();
        if !dir.join("HEAD").exists() {
            clone_mirror(&dir, url, shape, depth).await?;
            state.mirrors.insert(
                url.to_owned(),
                Mirror {
                    shape,
                    depth,
                    bytes: 0,
                    fetched_ms: now_ms(),
                    clone_millis: u64::try_from(started.elapsed().as_millis()).unwrap_or(0),
                },
            );
            return Ok(dir);
        }
        let mut mirror = state.mirrors.get(url).cloned().unwrap_or(Mirror {
            shape: Shape::Full,
            depth: 0,
            bytes: 0,
            fetched_ms: 0,
            clone_millis: 0,
        });
        if git_output(&dir, &["config", "--get", "remote.origin.mirror"])
            .await
            .is_ok_and(|v| v.trim() == "true")
        {
            git(&dir, &["config", "--unset", "remote.origin.mirror"]).await?;
            git(
                &dir,
                &[
                    "config",
                    "--replace-all",
                    "remote.origin.fetch",
                    "+refs/heads/*:refs/remotes/origin/*",
                ],
            )
            .await?;
        }
        if shape > mirror.shape {
            if mirror.shape == Shape::Shallow {
                git(&dir, &["fetch", "--quiet", "--unshallow", "origin"]).await?;
                mirror.shape = Shape::Full;
            }
            if shape == Shape::Full && mirror.shape == Shape::Blobless {
                git(
                    &dir,
                    &["config", "--unset", "remote.origin.partialclonefilter"],
                )
                .await?;
                git(&dir, &["fetch", "--quiet", "--refetch", "origin"]).await?;
                mirror.shape = Shape::Full;
            }
        } else if shape == Shape::Shallow && mirror.shape == Shape::Shallow && depth > mirror.depth
        {
            let depth_arg = format!("--depth={depth}");
            git(&dir, &["fetch", "--quiet", &depth_arg, "origin"]).await?;
            mirror.depth = depth;
        }
        git(&dir, &["fetch", "--quiet", "--prune", "origin"]).await?;
        let _ = git(&dir, &["remote", "set-head", "origin", "--auto"]).await;
        mirror.fetched_ms = now_ms();
        state.mirrors.insert(url.to_owned(), mirror);
        Ok(dir)
    }

    /// Add the worktree of one repository at `target`, sparse to its paths.
    async fn add_worktree(
        mirror: &Path,
        target: &Path,
        checkout: &Checkout,
        base_ref: &str,
    ) -> Result<(), PrepareError> {
        let target_arg = target.display().to_string();
        let branch = &checkout.branch;
        let local = ref_exists(mirror, &format!("refs/heads/{branch}")).await;
        let remote = !local && ref_exists(mirror, &format!("refs/remotes/origin/{branch}")).await;
        let base = if remote {
            format!("refs/remotes/origin/{branch}")
        } else {
            resolve_base(mirror, base_ref).await
        };
        let mut args = vec!["worktree", "add", "--quiet"];
        if !checkout.sparse_paths.is_empty() {
            args.push("--no-checkout");
        }
        if local {
            args.extend([target_arg.as_str(), branch.as_str()]);
        } else {
            args.extend(["-b", branch.as_str(), target_arg.as_str(), base.as_str()]);
        }
        git(mirror, &args).await?;
        if !checkout.sparse_paths.is_empty() {
            let mut sparse = vec!["sparse-checkout", "set", "--cone", "--sparse-index", "--"];
            sparse.extend(checkout.sparse_paths.iter().map(String::as_str));
            git(target, &sparse).await?;
            git(target, &["reset", "--quiet", "--hard"]).await?;
        }
        Ok(())
    }

    /// Make the clone of one repository at `target` on its branch, sparse to its paths: a
    /// repository of its own that borrows the mirror's objects, so it holds a checkout and new
    /// objects only. A branch the mirror holds (a parked clone's) is taken up where it was.
    async fn add_clone(
        mirror: &Path,
        target: &Path,
        checkout: &Checkout,
        base_ref: &str,
    ) -> Result<(), PrepareError> {
        let branch = &checkout.branch;
        let mut name = resolve_base(mirror, base_ref).await;
        for candidate in [
            format!("refs/heads/{branch}"),
            format!("refs/remotes/origin/{branch}"),
        ] {
            if ref_exists(mirror, &candidate).await {
                name = candidate;
                break;
            }
        }
        let commit = git_output(
            mirror,
            &["rev-parse", "--verify", &format!("{name}^{{commit}}")],
        )
        .await?;
        readers::make_copy(
            mirror,
            &checkout.url,
            commit.trim(),
            &checkout.sparse_paths,
            target,
        )
        .await?;
        git(target, &["switch", "--quiet", "-c", branch]).await
    }

    /// Save every checkout of a waiting workspace in the mirrors, then remove its directory.
    async fn park(
        &self,
        state: &mut State,
        runtime: &dyn WorkspaceRuntime,
        id: &str,
    ) -> Result<(), PrepareError> {
        let handle = WorkspaceHandle { key: id.to_owned() };
        let root = runtime.paths(&handle).outside;
        let mut workspace = state
            .workspaces
            .get(id)
            .cloned()
            .ok_or_else(|| PrepareError::Invalid(format!("no workspace {id}")))?;
        if !workspace.reader {
            self.save_checkouts(&root, id, &mut workspace).await?;
        }
        workspace.kept = Kept::Parked;
        workspace.parked_ms = Some(now_ms());
        workspace.bytes = 0;
        state.workspaces.insert(id.to_owned(), workspace.clone());
        self.save(state).await;
        if !workspace.reader {
            self.remove_worktrees(&root, &workspace).await?;
        }
        runtime.destroy(&handle).await?;
        self.release_copies(state, id, &[]).await;
        tracing::info!(workspace_id = %id, project_id = %workspace.project_id, "parked a waiting workspace");
        Ok(())
    }

    /// Save the tracked and untracked files of each checkout present under `root` as a commit
    /// under [`PARKED_REFS`], and remember it in the checkout.
    async fn save_checkouts(
        &self,
        root: &Path,
        id: &str,
        workspace: &mut Workspace,
    ) -> Result<(), PrepareError> {
        for (index, checkout) in workspace.checkouts.iter_mut().enumerate() {
            let dir = root.join(&checkout.path);
            if !dir.join(".git").exists() {
                continue;
            }
            let commit = snapshot(&dir, &self.root.join(format!("park-{id}.idx"))).await?;
            let name = format!("{PARKED_REFS}/{id}/{index}");
            git(&dir, &["update-ref", &name, &commit]).await?;
            if workspace.mode == Mode::Clone {
                let source = dir.display().to_string();
                let branch = format!("+refs/heads/{0}:refs/heads/{0}", checkout.branch);
                git(
                    &self.mirror_dir(&checkout.url),
                    &[
                        "fetch",
                        "--quiet",
                        "--no-tags",
                        "--no-write-fetch-head",
                        &source,
                        &format!("+{name}:{name}"),
                        &branch,
                    ],
                )
                .await?;
            }
            checkout.parked = Some(commit);
        }
        Ok(())
    }

    /// Remove the worktree or clone of each checkout present under `root`.
    async fn remove_worktrees(
        &self,
        root: &Path,
        workspace: &Workspace,
    ) -> Result<(), PrepareError> {
        for checkout in &workspace.checkouts {
            let dir = root.join(&checkout.path);
            if workspace.mode == Mode::Clone {
                readers::clear(&dir).await?;
            } else if dir.join(".git").exists() {
                let target = dir.display().to_string();
                git(
                    &self.mirror_dir(&checkout.url),
                    &["worktree", "remove", "--force", &target],
                )
                .await?;
            }
        }
        Ok(())
    }

    /// Remove a workspace and everything kept for it.
    async fn remove(
        &self,
        state: &mut State,
        runtime: &dyn WorkspaceRuntime,
        id: &str,
    ) -> Result<(), PrepareError> {
        let handle = WorkspaceHandle { key: id.to_owned() };
        let root = runtime.paths(&handle).outside;
        if let Some(workspace) = state.workspaces.get(id) {
            for (index, checkout) in workspace.checkouts.iter().enumerate() {
                let mirror = self.mirror_dir(&checkout.url);
                let dir = root.join(&checkout.path);
                if !workspace.reader
                    && workspace.mode == Mode::Worktree
                    && dir.join(".git").exists()
                {
                    let target = dir.display().to_string();
                    let _ = git(&mirror, &["worktree", "remove", "--force", &target]).await;
                }
                if checkout.parked.is_some() {
                    let name = format!("{PARKED_REFS}/{id}/{index}");
                    let _ = git(&mirror, &["update-ref", "-d", &name]).await;
                }
            }
        }
        runtime.destroy(&handle).await?;
        state.workspaces.remove(id);
        self.release_copies(state, id, &[]).await;
        Ok(())
    }

    /// What one project holds: the mirrors its workspaces use and the workspaces themselves.
    fn parts(state: &State, project_id: &str, in_use: &BTreeSet<String>) -> Vec<v1::DiskPart> {
        let mut urls = BTreeSet::new();
        let mut parts = Vec::new();
        for (id, workspace) in &state.workspaces {
            if workspace.project_id != project_id
                || (!workspace.mode.own_directory() && workspace.kept == Kept::Ready)
            {
                continue;
            }
            urls.extend(workspace.checkouts.iter().map(|c| c.url.clone()));
            let kind = match workspace.kept {
                Kept::Ready => v1::DiskPartKind::Workspace,
                Kept::Parked => v1::DiskPartKind::Parked,
                Kept::Warm => v1::DiskPartKind::Warm,
            };
            parts.push(v1::DiskPart {
                kind: kind.into(),
                workspace_id: id.clone(),
                url: String::new(),
                bytes: workspace.bytes,
                in_use: in_use.contains(id),
                last_used_at: Some(timestamp(workspace.last_used_ms)),
                parked_at: workspace.parked_ms.map(timestamp),
            });
        }
        if let Some(checkout) = state.checkouts.get(project_id).filter(|c| !c.existing) {
            parts.push(v1::DiskPart {
                kind: v1::DiskPartKind::Workspace.into(),
                workspace_id: checkout.key.clone(),
                bytes: checkout.bytes,
                in_use: checkout.holder.as_ref().is_some_and(|h| in_use.contains(h)),
                last_used_at: Some(timestamp(checkout.last_used_ms)),
                ..Default::default()
            });
        }
        for url in urls {
            if !state.mirrors.contains_key(&url) {
                continue;
            }
            let bytes = state.mirrors.get(&url).map_or(0, |m| m.bytes);
            parts.push(v1::DiskPart {
                kind: v1::DiskPartKind::Mirror.into(),
                url,
                bytes,
                in_use: true,
                ..Default::default()
            });
        }
        parts
    }

    /// Free space for a workspace of `project_id` that is expected to take `needed` bytes.
    #[allow(clippy::too_many_arguments)]
    async fn make_room(
        &self,
        state: &mut State,
        runtime: &dyn WorkspaceRuntime,
        project_id: &str,
        target: &str,
        needed: u64,
        limits: Limits,
        in_use: &BTreeSet<String>,
    ) -> Result<(), PrepareError> {
        loop {
            let ready = state
                .workspaces
                .iter()
                .filter(|(id, w)| {
                    w.project_id == project_id
                        && w.mode.own_directory()
                        && w.kept == Kept::Ready
                        && id.as_str() != target
                })
                .count()
                + state
                    .checkouts
                    .get(project_id)
                    .map_or(0, |c| usize::from(!c.existing));
            let parts = Self::parts(state, project_id, in_use);
            let used: u64 = parts.iter().map(|p| p.bytes).sum();
            let free = if self.min_free_bytes > 0 {
                crate::inventory::disk_free(&self.root)
            } else {
                u64::MAX
            };
            let over_count = limits.max_workspaces > 0
                && ready >= usize::try_from(limits.max_workspaces).unwrap_or(usize::MAX);
            let over_budget = limits.disk_budget_bytes > 0
                && used.saturating_add(needed) > limits.disk_budget_bytes;
            let low_disk =
                self.min_free_bytes > 0 && free < needed.saturating_add(self.min_free_bytes);
            if !(over_count || over_budget || low_disk) {
                return Ok(());
            }
            let anywhere = low_disk && !over_budget && !over_count;
            let candidate = |kept: Kept| {
                state
                    .workspaces
                    .iter()
                    .filter(|(id, w)| {
                        w.kept == kept
                            && w.mode.own_directory()
                            && id.as_str() != target
                            && !in_use.contains(id.as_str())
                            && (anywhere || w.project_id == project_id)
                    })
                    .min_by_key(|(_, w)| match kept {
                        Kept::Warm => w.closed_ms.unwrap_or(0),
                        _ => w.last_used_ms,
                    })
                    .map(|(id, _)| id.clone())
            };
            if (over_budget || low_disk)
                && let Some(id) = candidate(Kept::Warm)
            {
                tracing::info!(workspace_id = %id, "removing a closed issue's workspace to make room");
                self.remove(state, runtime, &id).await?;
                self.save(state).await;
                continue;
            }
            if let Some(id) = candidate(Kept::Ready) {
                self.park(state, runtime, &id).await?;
                continue;
            }
            if over_count {
                return Err(PrepareError::WorkspaceLimit {
                    project_id: project_id.to_owned(),
                    limit: limits.max_workspaces,
                });
            }
            return Err(PrepareError::DiskPressure {
                project_id: project_id.to_owned(),
                needed_bytes: needed,
                used_bytes: used,
                budget_bytes: limits.disk_budget_bytes,
                free_bytes: if free == u64::MAX { 0 } else { free },
                min_free_bytes: self.min_free_bytes,
                parts,
            });
        }
    }

    /// Measure a workspace and the mirrors it uses.
    async fn measure(&self, state: &mut State, runtime: &dyn WorkspaceRuntime, id: &str) {
        let Some(workspace) = state.workspaces.get(id) else {
            return;
        };
        let root = runtime
            .paths(&WorkspaceHandle { key: id.to_owned() })
            .outside;
        let urls: Vec<String> = workspace.checkouts.iter().map(|c| c.url.clone()).collect();
        let bytes = if workspace.kept == Kept::Parked {
            0
        } else {
            dir_size(root).await
        };
        if let Some(workspace) = state.workspaces.get_mut(id) {
            workspace.bytes = bytes;
        }
        for url in urls {
            let size = dir_size(self.mirror_dir(&url)).await;
            if let Some(mirror) = state.mirrors.get_mut(&url) {
                mirror.bytes = size;
            }
        }
    }
}

fn checkouts_of(spec: &v1::WorkspaceSpec) -> Result<Vec<Checkout>, PrepareError> {
    spec.repositories
        .iter()
        .map(|repository| {
            for path in &repository.sparse_paths {
                if !relative(path) {
                    return Err(PrepareError::Invalid(format!(
                        "sparse path {path:?} is not a directory inside the repository"
                    )));
                }
            }
            Ok(Checkout {
                url: repository.url.clone(),
                path: checkout_path(repository)?,
                branch: if repository.branch.is_empty() {
                    format!("gremlet/{}", spec.workspace_id)
                } else {
                    repository.branch.clone()
                },
                sparse_paths: repository.sparse_paths.clone(),
                parked: None,
            })
        })
        .collect()
}

/// The workspace's one checkout, relative to its root, when exactly one of the paths is a
/// checkout there: where a new session and the workspace's terminal start (section 7.2). A link
/// to a member's existing checkout does not count: a harness started through it would be in the
/// member's own directory tree and read the instruction files above it.
fn only_checkout<'a>(root: &Path, paths: impl IntoIterator<Item = &'a Path>) -> Option<PathBuf> {
    let mut present = paths.into_iter().filter(|path| {
        let dir = root.join(path);
        dir.join(".git").exists() && !dir.is_symlink()
    });
    match (present.next(), present.next()) {
        (Some(path), None) => Some(path.to_path_buf()),
        _ => None,
    }
}

/// [`only_checkout`] of the checkouts the spec names.
pub(crate) fn single_checkout(spec: &v1::WorkspaceSpec, root: &Path) -> Option<PathBuf> {
    let checkouts = checkouts_of(spec).ok()?;
    only_checkout(root, checkouts.iter().map(|c| c.path.as_path()))
}

/// How wide a level is: write 2, read 1, none 0 (TEAM-20). None for a level this worker does not
/// know, which is no access at all.
fn width(level: &str) -> Option<u8> {
    match level {
        "write" => Some(2),
        "read" => Some(1),
        "none" => Some(0),
        _ => None,
    }
}

/// The level a run holds on one repository: the agent's own row under its team's, and a
/// repository neither names taking the defaults above it (TEAM-20). None when either level is one
/// this worker does not know.
pub(crate) fn level(
    team: &v1::TeamSnapshot,
    agent: &v1::AgentSpec,
    url: &str,
) -> Option<&'static str> {
    let team_access = team
        .repositories
        .get(url)
        .map(String::as_str)
        .unwrap_or(&team.repo_access);
    let own = if agent.repo_access.is_empty() {
        team_access
    } else {
        agent.repo_access.as_str()
    };
    let row = agent
        .repositories
        .get(url)
        .map(String::as_str)
        .unwrap_or(team_access);
    match width(team_access)?.min(width(own)?.min(width(row)?)) {
        2 => Some("write"),
        1 => Some("read"),
        _ => Some("none"),
    }
}

/// Whether a run is a reader run: everything it checks out is read, and it may commit to none of
/// them (TEAM-20). A run with no checkout that the platform gives a `read` level reads through the
/// repository tools, and is a reader run as it was before there were levels per repository.
pub(crate) fn readers_only(
    spec: &v1::WorkspaceSpec,
    team: &v1::TeamSnapshot,
    agent: &v1::AgentSpec,
) -> bool {
    if spec.repositories.is_empty() {
        return team.repo_access == "read";
    }
    spec.repositories
        .iter()
        .all(|checkout| level(team, agent, &checkout.url) == Some("read"))
}

/// What every agent of a run is told about its workspace: where it starts (`start`, relative to
/// `root`), and one line per checkout present under `root`, with its directory relative to where
/// it starts, its repository, its branch, and what the run may do to that repository. `None` when
/// no checkout is there.
pub(crate) fn checkouts_text(
    spec: &v1::WorkspaceSpec,
    root: &Path,
    start: &Path,
    team: &v1::TeamSnapshot,
    agent: &v1::AgentSpec,
) -> Option<String> {
    let lines: Vec<String> = checkouts_of(spec)
        .ok()?
        .iter()
        .filter(|checkout| root.join(&checkout.path).join(".git").exists())
        .map(|checkout| {
            let line = format!(
                "- `{}`: the repository {}, on the branch `{}`",
                from_start(start, &checkout.path),
                repository_name(&checkout.url),
                checkout.branch
            );
            match level(team, agent, &checkout.url) {
                Some("write") => format!("{line}; this team may commit to it."),
                Some(_) => format!("{line}; this team may read it but must not change it."),
                None => format!("{line}."),
            }
        })
        .collect();
    if lines.is_empty() {
        return None;
    }
    Some(format!(
        "# Workspace\n\n{}\n\n{}",
        start_text(start),
        lines.join("\n")
    ))
}

/// A checkout's directory as an agent that starts in `start` names it; both are relative to the
/// workspace root.
pub(crate) fn from_start(start: &Path, path: &Path) -> String {
    if start.as_os_str().is_empty() {
        format!("{}/", path.display())
    } else if path == start {
        "./".to_owned()
    } else {
        format!(
            "{}{}/",
            "../".repeat(start.components().count()),
            path.display()
        )
    }
}

/// Where an agent starts, relative to the workspace root, in the words of the workspace text.
pub(crate) fn start_text(start: &Path) -> String {
    if start.as_os_str().is_empty() {
        "You start in the workspace root, which is not itself a repository. Its checkouts, \
         relative to it:"
            .to_owned()
    } else {
        format!(
            "You start in the workspace's one checkout, `{}/` under the workspace root, which is \
             not itself a repository. Its checkouts, relative to where you start:",
            start.display()
        )
    }
}

/// The last part of a repository's URL, without `.git`.
fn repository_name(url: &str) -> &str {
    let name = url
        .trim_end_matches('/')
        .rsplit(['/', ':'])
        .next()
        .unwrap_or_default();
    name.strip_suffix(".git").unwrap_or(name)
}

fn check_spec(spec: &v1::WorkspaceSpec) -> Result<(), PrepareError> {
    if !matches!(spec.runtime.as_str(), "" | "host_dir") {
        return Err(PrepareError::Invalid(format!(
            "this worker has no {:?} runtime",
            spec.runtime
        )));
    }
    Ok(())
}

/// The workspace's mode, when this runtime can make it: a clone needs a container, whose
/// processes see the mirror's objects, and a worktree with repositories cannot serve one, whose
/// processes do not see the mirror the worktree's git directory is in (US-06.3).
fn check_mode(
    spec: &v1::WorkspaceSpec,
    runtime: &dyn WorkspaceRuntime,
) -> Result<Mode, PrepareError> {
    let contained = runtime.isolation() == IsolationLevel::Container;
    match Mode::of(spec) {
        Mode::Clone if !contained => Err(PrepareError::Invalid(format!(
            "workspace mode {} needs the container runtime, and this worker runs workspaces on the host",
            v1::WorkspaceMode::Clone.as_str_name()
        ))),
        Mode::Worktree if contained && !spec.repositories.is_empty() => {
            Err(PrepareError::Invalid(
                "a worktree cannot serve a container, which does not see the worker's mirror; this worker makes clones (the clone mode)"
                    .to_owned(),
            ))
        }
        mode => Ok(mode),
    }
}

#[async_trait]
impl WorkspacePreparer for PlainWorktrees {
    async fn read_mirror(
        &self,
        repository: &v1::RepositorySpec,
        fresh: Duration,
    ) -> Result<PathBuf, PrepareError> {
        self.mirror_to_read(repository, fresh).await
    }

    async fn directory(
        &self,
        runtime: &dyn WorkspaceRuntime,
        workspace_id: &str,
    ) -> Option<PathBuf> {
        let state = self.state().await;
        let workspace = state.workspaces.get(workspace_id)?;
        let paths = workspace.checkouts.iter().map(|c| c.path.as_path());
        let dir = match workspace.mode {
            Mode::Worktree | Mode::Clone if workspace.kept != Kept::Parked => {
                let root = runtime
                    .paths(&WorkspaceHandle {
                        key: workspace_id.to_owned(),
                    })
                    .outside;
                match only_checkout(&root, paths) {
                    Some(checkout) => root.join(checkout),
                    None => root,
                }
            }
            Mode::Worktree | Mode::Clone => return None,
            Mode::Shared | Mode::Existing => {
                let checkout = state
                    .checkouts
                    .values()
                    .find(|c| c.holder.as_deref() == Some(workspace_id))?;
                if checkout.existing {
                    let mut dirs = checkout.dirs.values();
                    match (dirs.next(), dirs.next()) {
                        (Some(dir), None) => dir.clone(),
                        _ => return None,
                    }
                } else {
                    let root = runtime
                        .paths(&WorkspaceHandle {
                            key: checkout.key.clone(),
                        })
                        .outside;
                    match only_checkout(&root, paths) {
                        Some(checkout) => root.join(checkout),
                        None => root,
                    }
                }
            }
        };
        dir.is_dir().then_some(dir)
    }

    async fn admit(
        &self,
        runtime: &dyn WorkspaceRuntime,
        spec: &v1::WorkspaceSpec,
        in_use: &BTreeSet<String>,
    ) -> Result<(), PrepareError> {
        check_spec(spec)?;
        let mode = check_mode(spec, runtime)?;
        if !mode.own_directory() {
            return self.admit_shared(runtime, spec, in_use, mode).await;
        }
        let checkouts = checkouts_of(spec)?;
        let mut state = self.state().await;
        let limits = Limits::of(spec.policy.as_ref());
        if !spec.project_id.is_empty() {
            state.projects.insert(spec.project_id.clone(), limits);
        }
        let id = spec.workspace_id.as_str();
        let root = runtime
            .paths(&WorkspaceHandle { key: id.to_owned() })
            .outside;
        let present = state
            .workspaces
            .get(id)
            .is_some_and(|w| w.kept == Kept::Ready && root.exists());
        if present {
            return Ok(());
        }
        let needed: u64 = checkouts
            .iter()
            .map(|checkout| {
                state
                    .workspaces
                    .values()
                    .filter(|w| w.kept != Kept::Parked && w.checkouts.len() == 1)
                    .filter(|w| w.checkouts[0].url == checkout.url)
                    .map(|w| w.bytes)
                    .max()
                    .unwrap_or(0)
            })
            .sum();
        let project_id = spec.project_id.clone();
        let result = self
            .make_room(&mut state, runtime, &project_id, id, needed, limits, in_use)
            .await;
        self.save(&state).await;
        result
    }

    async fn prepare(
        &self,
        runtime: &dyn WorkspaceRuntime,
        spec: &v1::WorkspaceSpec,
    ) -> Result<WorkspaceHandle, PrepareError> {
        check_spec(spec)?;
        let mode = check_mode(spec, runtime)?;
        if !mode.own_directory() {
            return self.prepare_shared(runtime, spec, mode).await;
        }
        let wanted = checkouts_of(spec)?;
        let mut state = self.state().await;
        let id = spec.workspace_id.clone();
        let handle = runtime.ensure(&WorkspaceSpec { key: id.clone() }).await?;
        let root = runtime.paths(&handle).outside;
        let mut workspace = state.workspaces.get(&id).cloned().unwrap_or(Workspace {
            mode,
            project_id: spec.project_id.clone(),
            kept: Kept::Ready,
            limits: Limits::of(spec.policy.as_ref()),
            checkouts: Vec::new(),
            bytes: 0,
            last_used_ms: now_ms(),
            parked_ms: None,
            closed_ms: None,
            reader: false,
        });
        let parked = workspace.kept == Kept::Parked;
        for checkout in wanted {
            if !workspace.checkouts.iter().any(|c| c.path == checkout.path) {
                workspace.checkouts.push(checkout);
            }
        }
        if workspace.reader {
            for checkout in &workspace.checkouts {
                readers::clear(&root.join(&checkout.path)).await?;
            }
            workspace.reader = false;
            runtime.bind_read_only(&handle, &[]);
            self.release_copies(&mut state, &id, &[]).await;
        }
        for (index, checkout) in workspace.checkouts.iter_mut().enumerate() {
            let target = root.join(&checkout.path);
            if target.join(".git").exists() {
                checkout.parked = None;
                continue;
            }
            let repository = spec
                .repositories
                .iter()
                .find(|r| r.url == checkout.url)
                .cloned()
                .unwrap_or_else(|| v1::RepositorySpec {
                    url: checkout.url.clone(),
                    ..Default::default()
                });
            let mirror = self
                .sync_mirror(
                    &mut state,
                    &checkout.url,
                    Shape::of(&repository),
                    repository.depth,
                )
                .await?;
            if workspace.mode == Mode::Clone {
                Self::add_clone(&mirror, &target, checkout, &repository.base_ref).await?;
            } else {
                Self::add_worktree(&mirror, &target, checkout, &repository.base_ref).await?;
            }
            if let Some(commit) = checkout.parked.take() {
                restore(&target, &commit).await?;
                let name = format!("{PARKED_REFS}/{id}/{index}");
                let _ = git(&mirror, &["update-ref", "-d", &name]).await;
            }
        }
        if workspace.mode == Mode::Clone {
            let mut binds = Vec::new();
            for checkout in &workspace.checkouts {
                let objects = self.mirror_dir(&checkout.url).join("objects");
                let objects = std::fs::canonicalize(&objects)
                    .map_err(|e| PrepareError::Invalid(format!("{}: {e}", objects.display())))?;
                if !binds.iter().any(|(source, _)| *source == objects) {
                    binds.push((objects.clone(), objects));
                }
            }
            runtime.bind_read_only(&handle, &binds);
        }
        if parked {
            tracing::info!(workspace_id = %id, "restored a parked workspace");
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
        self.measure(&mut state, runtime, &id).await;
        self.save(&state).await;
        Ok(handle)
    }

    async fn prepare_reader(
        &self,
        runtime: &dyn WorkspaceRuntime,
        spec: &v1::WorkspaceSpec,
        confined: bool,
    ) -> Result<ReaderWorkspace, PrepareError> {
        self.prepare_readers(runtime, spec, confined).await
    }

    async fn release(
        &self,
        runtime: &dyn WorkspaceRuntime,
        workspace: &WorkspaceHandle,
    ) -> Result<(), PrepareError> {
        let mut state = self.state().await;
        let id = workspace.key.clone();
        let record = state.workspaces.get(&id).cloned();
        if record.as_ref().is_some_and(|r| !r.mode.own_directory()) {
            let result = self.release_shared(&mut state, runtime, &id).await;
            self.save(&state).await;
            return result;
        }
        match record {
            Some(record) if record.kept == Kept::Ready && record.limits.keep_warm > 0 => {
                if let Some(w) = state.workspaces.get_mut(&id) {
                    w.kept = Kept::Warm;
                    w.closed_ms = Some(now_ms());
                }
                let mut warm: Vec<(u64, String)> = state
                    .workspaces
                    .iter()
                    .filter(|(_, w)| w.project_id == record.project_id && w.kept == Kept::Warm)
                    .map(|(id, w)| (w.closed_ms.unwrap_or(0), id.clone()))
                    .collect();
                warm.sort();
                let keep = usize::try_from(record.limits.keep_warm).unwrap_or(usize::MAX);
                let excess = warm.len().saturating_sub(keep);
                for (_, old) in warm.into_iter().take(excess) {
                    self.remove(&mut state, runtime, &old).await?;
                }
            }
            Some(_) => self.remove(&mut state, runtime, &id).await?,
            None => runtime.destroy(workspace).await?,
        }
        self.save(&state).await;
        drop(state);
        let Ok(mut entries) = tokio::fs::read_dir(self.repos()).await else {
            return Ok(());
        };
        while let Ok(Some(entry)) = entries.next_entry().await {
            let _ = git(&entry.path(), &["worktree", "prune"]).await;
        }
        Ok(())
    }

    async fn prefetch(&self, spec: &v1::WorkspaceSpec) -> Result<(), PrepareError> {
        for repository in &spec.repositories {
            let url = repository.url.as_str();
            if url.is_empty() {
                return Err(PrepareError::Invalid(
                    "a repository to fetch has no URL".to_owned(),
                ));
            }
            let shape = Shape::of(repository);
            let dir = self.mirror_dir(url);
            if !dir.join("HEAD").exists() {
                let name = dir.file_name().map(PathBuf::from).unwrap_or_default();
                let staging =
                    self.root
                        .join("prefetch")
                        .join(format!("{}.{}", name.display(), now_ms()));
                let started = Instant::now();
                let cloned = clone_mirror(&staging, url, shape, repository.depth).await;
                let mut state = self.state().await;
                if cloned.is_ok() && !dir.join("HEAD").exists() {
                    let moved = tokio::fs::create_dir_all(self.repos()).await;
                    let moved = match moved {
                        Ok(()) => tokio::fs::rename(&staging, &dir).await,
                        Err(error) => Err(error),
                    };
                    if let Err(error) = moved {
                        let _ = tokio::fs::remove_dir_all(&staging).await;
                        return Err(PrepareError::Invalid(format!(
                            "move the mirror of {url} into place: {error}"
                        )));
                    }
                    state.mirrors.insert(
                        url.to_owned(),
                        Mirror {
                            shape,
                            depth: repository.depth,
                            bytes: dir_size(dir).await,
                            fetched_ms: now_ms(),
                            clone_millis: u64::try_from(started.elapsed().as_millis()).unwrap_or(0),
                        },
                    );
                    self.save(&state).await;
                    continue;
                }
                let _ = tokio::fs::remove_dir_all(&staging).await;
                cloned?;
            }
            let mut state = self.state().await;
            self.sync_mirror(&mut state, url, shape, repository.depth)
                .await?;
            let size = dir_size(dir).await;
            if let Some(mirror) = state.mirrors.get_mut(url) {
                mirror.bytes = size;
            }
            self.save(&state).await;
        }
        Ok(())
    }

    async fn report(&self, in_use: &BTreeSet<String>) -> WorkspaceReport {
        let state = self.state().await;
        let mut repositories: Vec<v1::RepositoryHolding> = state
            .mirrors
            .iter()
            .map(|(url, mirror)| v1::RepositoryHolding {
                url: url.clone(),
                fetch: mirror.shape.proto().into(),
                size_bytes: mirror.bytes,
                last_fetch_at: (mirror.fetched_ms > 0).then(|| timestamp(mirror.fetched_ms)),
                clone_millis: mirror.clone_millis,
                warm_checkout: false,
                checkout_path: String::new(),
            })
            .collect();
        for registered in registered_checkouts(&self.root) {
            let path = registered.path.display().to_string();
            match repositories.iter_mut().find(|r| r.url == registered.url) {
                Some(holding) => holding.checkout_path = path,
                None => repositories.push(v1::RepositoryHolding {
                    url: registered.url,
                    checkout_path: path,
                    ..Default::default()
                }),
            }
        }
        let projects: BTreeSet<&String> = state
            .workspaces
            .values()
            .map(|w| &w.project_id)
            .filter(|p| !p.is_empty())
            .collect();
        let projects = projects
            .into_iter()
            .map(|project_id| {
                let limits = state.projects.get(project_id).copied().unwrap_or_default();
                let parts = Self::parts(&state, project_id, in_use);
                v1::ProjectDisk {
                    project_id: project_id.clone(),
                    used_bytes: parts.iter().map(|p| p.bytes).sum(),
                    budget_bytes: limits.disk_budget_bytes,
                    workspaces: u32::try_from(
                        parts
                            .iter()
                            .filter(|p| p.kind() == v1::DiskPartKind::Workspace)
                            .count(),
                    )
                    .unwrap_or(u32::MAX),
                    max_workspaces: limits.max_workspaces,
                    parts,
                }
            })
            .collect();
        WorkspaceReport {
            repositories,
            projects,
        }
    }

    async fn settle(&self, runtime: &dyn WorkspaceRuntime, in_use: &BTreeSet<String>) {
        self.settle_existing(runtime, in_use).await;
    }
}

/// A commit of the checkout's tracked and untracked files on top of its `HEAD`, made with a
/// copy of the checkout's own index so that index is left alone. The copy keeps a sparse index
/// sparse and its cached trees, so the work follows what the sparse checkout holds and what
/// changed, not the whole tree. Nothing is fetched: in a partial clone the entries a sparse
/// checkout leaves out keep their object ids without their blobs, and only what the checkout
/// changed must be here.
async fn snapshot(dir: &Path, index: &Path) -> Result<String, PrepareError> {
    let _ = tokio::fs::remove_file(index).await;
    let no_fetch = std::ffi::OsStr::new("1");
    let env = [
        ("GIT_INDEX_FILE", index.as_os_str()),
        ("GIT_NO_LAZY_FETCH", no_fetch),
    ];
    let result = async {
        let own = git_output(dir, &["rev-parse", "--git-path", "index"]).await?;
        if tokio::fs::copy(dir.join(own.trim()), index).await.is_err() {
            run_git(dir, &["read-tree", "HEAD"], &env, None).await?;
        }
        run_git(dir, &["add", "--all", "--sparse", "."], &env, None).await?;
        let tree = run_git(dir, &["write-tree", "--missing-ok"], &env, None).await?;
        let head = git_output(dir, &["rev-parse", "HEAD"]).await?;
        let changed = run_git(
            dir,
            &[
                "diff-tree",
                "-r",
                "-z",
                "--no-renames",
                "--diff-filter=AMT",
                head.trim(),
                tree.trim(),
            ],
            &env,
            None,
        )
        .await?;
        let records: Vec<&str> = changed.split('\0').collect();
        let blobs: String = records
            .chunks(2)
            .filter_map(|record| {
                let fields: Vec<&str> = record[0].strip_prefix(':')?.split(' ').collect();
                (fields.len() == 5 && fields[1] != "160000").then(|| format!("{}\n", fields[3]))
            })
            .collect();
        if !blobs.is_empty() {
            let answer = run_git(
                dir,
                &["cat-file", "--batch-check=%(objectname)"],
                &env,
                Some(blobs.as_bytes()),
            )
            .await?;
            if let Some(missing) = answer.lines().find(|line| line.ends_with(" missing")) {
                return Err(PrepareError::Git {
                    command: "write-tree".to_owned(),
                    message: format!("a changed file's object is not in the repository: {missing}"),
                });
            }
        }
        let name = std::ffi::OsStr::new("Gremlet worker");
        let email = std::ffi::OsStr::new("worker@gremlet.invalid");
        let identity = [
            ("GIT_AUTHOR_NAME", name),
            ("GIT_AUTHOR_EMAIL", email),
            ("GIT_COMMITTER_NAME", name),
            ("GIT_COMMITTER_EMAIL", email),
        ];
        run_git(
            dir,
            &[
                "commit-tree",
                tree.trim(),
                "-p",
                head.trim(),
                "-m",
                "Parked workspace",
            ],
            &identity,
            None,
        )
        .await
    }
    .await;
    let _ = tokio::fs::remove_file(index).await;
    Ok(result?.trim().to_owned())
}

/// Put a parked tree back into a fresh checkout of its branch, leaving the index at `HEAD` so
/// changes show as they did before. Only paths that differ from `HEAD` are written, straight
/// from the commit's tree, so a sparse checkout stays sparse and its index is never filled with
/// the paths it leaves out. A path the cone leaves out is written only when the run wrote it,
/// through an index of its own, since git does not match such paths against a sparse index.
async fn restore(dir: &Path, commit: &str) -> Result<(), PrepareError> {
    let changed_paths = |filter: &'static str| {
        let filter = format!("--diff-filter={filter}");
        async move {
            run_git(
                dir,
                &[
                    "diff",
                    "-z",
                    "--name-only",
                    "--no-renames",
                    &filter,
                    "HEAD",
                    commit,
                ],
                &[],
                None,
            )
            .await
        }
    };
    let written = changed_paths("AMT").await?;
    let sparse = git_output(dir, &["config", "--bool", "core.sparseCheckout"])
        .await
        .is_ok_and(|s| s.trim() == "true");
    let cone: Vec<String> = if sparse {
        git_output(dir, &["sparse-checkout", "list"])
            .await?
            .lines()
            .map(|d| d.trim().trim_matches('/').to_owned())
            .filter(|d| !d.is_empty())
            .collect()
    } else {
        Vec::new()
    };
    let (inside, outside): (Vec<&str>, Vec<&str>) = written
        .split('\0')
        .filter(|p| !p.is_empty())
        .partition(|path| !sparse || in_cone(&cone, path));
    if !inside.is_empty() {
        let source = format!("--source={commit}");
        run_git(
            dir,
            &[
                "--literal-pathspecs",
                "restore",
                &source,
                "--worktree",
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
            ],
            &[],
            Some(nul_separated(&inside).as_bytes()),
        )
        .await?;
    }
    if !outside.is_empty() {
        let index = git_output(dir, &["rev-parse", "--git-path", "parked-restore.index"]).await?;
        let index = dir.join(index.trim());
        let env = [("GIT_INDEX_FILE", index.as_os_str())];
        let result = async {
            run_git(dir, &["read-tree", commit], &env, None).await?;
            run_git(
                dir,
                &["checkout-index", "--force", "-z", "--stdin"],
                &env,
                Some(nul_separated(&outside).as_bytes()),
            )
            .await
        }
        .await;
        let _ = tokio::fs::remove_file(&index).await;
        result?;
    }
    let deleted = changed_paths("D").await?;
    for path in deleted.split(char::from(0)).filter(|p| !p.is_empty()) {
        let _ = tokio::fs::remove_file(dir.join(path)).await;
    }
    Ok(())
}

/// Whether `path` is in the sparse cone made of the directories `cone`: in one of them, or
/// a file directly in the root or in a directory above one of them.
fn in_cone(cone: &[String], path: &str) -> bool {
    let parent = Path::new(path).parent().unwrap_or(Path::new(""));
    cone.iter()
        .any(|dir| Path::new(path).starts_with(dir) || Path::new(dir).starts_with(parent))
}

fn nul_separated(paths: &[&str]) -> String {
    paths.iter().flat_map(|p| [*p, "\0"]).collect()
}

/// Make a bare mirror of `url` at `dir` in `shape` and fetch it, with the remote's branches as
/// remote-tracking refs. Nothing is left at `dir` when the fetch fails.
async fn clone_mirror(dir: &Path, url: &str, shape: Shape, depth: u32) -> Result<(), PrepareError> {
    let parent = dir
        .parent()
        .ok_or_else(|| PrepareError::Invalid(format!("no parent for {}", dir.display())))?;
    tokio::fs::create_dir_all(parent)
        .await
        .map_err(|e| PrepareError::Invalid(format!("create {}: {e}", parent.display())))?;
    let target = dir.display().to_string();
    git(parent, &["init", "--quiet", "--bare", &target]).await?;
    let fetched = async {
        git(dir, &["remote", "add", "origin", url]).await?;
        if shape == Shape::Blobless {
            git(dir, &["config", "remote.origin.promisor", "true"]).await?;
            git(
                dir,
                &["config", "remote.origin.partialclonefilter", "blob:none"],
            )
            .await?;
        }
        let depth_arg = format!("--depth={}", depth.max(1));
        let mut args = vec!["fetch", "--quiet", "--prune"];
        match shape {
            Shape::Blobless => args.push("--filter=blob:none"),
            Shape::Shallow => args.push(&depth_arg),
            Shape::Full => {}
        }
        args.push("origin");
        git(dir, &args).await
    }
    .await;
    if let Err(error) = fetched {
        let _ = tokio::fs::remove_dir_all(dir).await;
        return Err(error);
    }
    let _ = git(dir, &["remote", "set-head", "origin", "--auto"]).await;
    Ok(())
}

async fn ref_exists(mirror: &Path, name: &str) -> bool {
    git(mirror, &["rev-parse", "--verify", "--quiet", name])
        .await
        .is_ok()
}

/// The commit a new branch starts from: the remote's branch of that name, else the name as it
/// is, else the remote's default branch.
async fn resolve_base(mirror: &Path, base_ref: &str) -> String {
    if !base_ref.is_empty() {
        let remote = format!("refs/remotes/origin/{base_ref}");
        if ref_exists(mirror, &remote).await {
            return remote;
        }
        return base_ref.to_owned();
    }
    for candidate in [
        "refs/remotes/origin/HEAD",
        "refs/remotes/origin/main",
        "refs/remotes/origin/master",
    ] {
        if ref_exists(mirror, candidate).await {
            return candidate.to_owned();
        }
    }
    "HEAD".to_owned()
}

fn relative(path: &str) -> bool {
    !path.is_empty()
        && Path::new(path)
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
}

/// Where a repository goes in the workspace: its path, else the last part of its URL.
fn checkout_path(repository: &v1::RepositorySpec) -> Result<PathBuf, PrepareError> {
    let path = if repository.path.is_empty() {
        let name = repository
            .url
            .trim_end_matches('/')
            .rsplit(['/', ':'])
            .next()
            .unwrap_or_default();
        name.strip_suffix(".git").unwrap_or(name).to_owned()
    } else {
        repository.path.clone()
    };
    if !relative(&path) {
        return Err(PrepareError::Invalid(format!(
            "repository path {path:?} is not relative to the workspace"
        )));
    }
    Ok(PathBuf::from(path))
}

/// The space a directory takes on disk, without following links.
async fn dir_size(path: PathBuf) -> u64 {
    tokio::task::spawn_blocking(move || {
        let mut total = 0u64;
        let mut stack = vec![path];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let Ok(metadata) = entry.metadata() else {
                    continue;
                };
                if metadata.is_dir() {
                    stack.push(entry.path());
                } else {
                    #[cfg(unix)]
                    let size = std::os::unix::fs::MetadataExt::blocks(&metadata) * 512;
                    #[cfg(not(unix))]
                    let size = metadata.len();
                    total = total.saturating_add(size);
                }
            }
        }
        total
    })
    .await
    .unwrap_or(0)
}

async fn run_git(
    dir: &Path,
    args: &[&str],
    env: &[(&str, &std::ffi::OsStr)],
    input: Option<&[u8]>,
) -> Result<String, PrepareError> {
    let command = args.first().copied().unwrap_or_default().to_owned();
    let failed = |message: String| PrepareError::Git {
        command: command.clone(),
        message,
    };
    let mut child = tokio::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .envs(
            super::git::PREPARE_ENV
                .try_with(Clone::clone)
                .unwrap_or_default(),
        )
        .envs(env.iter().copied())
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| failed(e.to_string()))?;
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        stdin
            .write_all(input)
            .await
            .map_err(|e| failed(e.to_string()))?;
    }
    let output = child
        .wait_with_output()
        .await
        .map_err(|e| failed(e.to_string()))?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    Err(failed(
        String::from_utf8_lossy(&output.stderr).trim().to_owned(),
    ))
}

async fn git_output(dir: &Path, args: &[&str]) -> Result<String, PrepareError> {
    run_git(dir, args, &[], None).await
}

async fn git(dir: &Path, args: &[&str]) -> Result<(), PrepareError> {
    run_git(dir, args, &[], None).await.map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn team(repo_access: &str) -> v1::TeamSnapshot {
        v1::TeamSnapshot {
            repo_access: repo_access.into(),
            ..Default::default()
        }
    }

    #[test]
    fn a_path_is_in_the_cone_where_a_cone_mode_sparse_checkout_writes_it() {
        let cone = ["apps/web".to_owned()];
        for (path, inside) in [
            ("README.md", true),
            ("apps/top.txt", true),
            ("apps/web/d0/f1.txt", true),
            ("apps/webby/f1.txt", false),
            ("apps/other/f1.txt", false),
            ("docs/new/notes.txt", false),
        ] {
            assert_eq!(in_cone(&cone, path), inside, "{path}");
        }
    }

    #[test]
    fn the_checkouts_text_names_each_checkout_present_and_the_teams_access() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("app/.git")).unwrap();
        let spec = v1::WorkspaceSpec {
            workspace_id: "ws-1".into(),
            repositories: vec![
                v1::RepositorySpec {
                    url: "git@example.test:acme/app.git".into(),
                    path: "app".into(),
                    ..Default::default()
                },
                v1::RepositorySpec {
                    url: "https://example.test/acme/absent".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let text = checkouts_text(
            &spec,
            dir.path(),
            Path::new(""),
            &team("write"),
            &v1::AgentSpec::default(),
        )
        .unwrap();
        assert!(text.starts_with("# Workspace\n"));
        assert!(text.ends_with(
            "- `app/`: the repository app, on the branch `gremlet/ws-1`; this team may commit to it."
        ));
        assert!(!text.contains("absent"));
        assert!(
            checkouts_text(
                &spec,
                dir.path(),
                Path::new(""),
                &team("read"),
                &v1::AgentSpec::default()
            )
            .unwrap()
            .ends_with("; this team may read it but must not change it.")
        );
        assert!(
            checkouts_text(
                &spec,
                dir.path(),
                Path::new(""),
                &team(""),
                &v1::AgentSpec::default()
            )
            .unwrap()
            .ends_with("on the branch `gremlet/ws-1`.")
        );
        assert_eq!(
            checkouts_text(
                &spec,
                &dir.path().join("none"),
                Path::new(""),
                &team("write"),
                &v1::AgentSpec::default()
            ),
            None
        );
    }

    /// TEAM-20 test 4: the checkout text words each repository by the level the run holds on it,
    /// and a run is a reader run only when everything it checks out is read.
    #[test]
    fn team_20_the_checkout_text_carries_each_repositorys_level_and_all_read_is_a_reader_run() {
        let dir = tempfile::tempdir().unwrap();
        for path in ["app", "docs"] {
            std::fs::create_dir_all(dir.path().join(path).join(".git")).unwrap();
        }
        let repository = |url: &str, path: &str| v1::RepositorySpec {
            url: url.into(),
            path: path.into(),
            ..Default::default()
        };
        let spec = v1::WorkspaceSpec {
            workspace_id: "ws-1".into(),
            repositories: vec![
                repository("https://github.com/acme/app", "app"),
                repository("https://git.example.com/acme/docs", "docs"),
            ],
            ..Default::default()
        };
        let team = v1::TeamSnapshot {
            repo_access: "read".into(),
            repositories: [("https://github.com/acme/app".to_owned(), "write".to_owned())]
                .into_iter()
                .collect(),
            ..Default::default()
        };
        let lead = v1::AgentSpec::default();
        let text = checkouts_text(&spec, dir.path(), Path::new(""), &team, &lead).unwrap();
        assert!(
            text.contains(
                "- `app/`: the repository app, on the branch `gremlet/ws-1`; this team may commit \
                 to it."
            ),
            "{text}"
        );
        assert!(
            text.contains(
                "- `docs/`: the repository docs, on the branch `gremlet/ws-1`; this team may read \
                 it but must not change it."
            ),
            "{text}"
        );
        assert!(
            !readers_only(&spec, &team, &lead),
            "a run that may commit to one repository is a writer run"
        );

        let reading = v1::TeamSnapshot {
            repo_access: "read".into(),
            ..Default::default()
        };
        assert!(
            readers_only(&spec, &reading, &lead),
            "a run whose checkouts are all read is a reader run"
        );
        let narrowed = v1::AgentSpec {
            repositories: [("https://github.com/acme/app".to_owned(), "read".to_owned())]
                .into_iter()
                .collect(),
            ..Default::default()
        };
        assert!(
            readers_only(&spec, &team, &narrowed),
            "an agent that narrows the write repository to read makes the run a reader run"
        );
        assert_eq!(
            level(&team, &lead, "https://github.com/acme/app"),
            Some("write")
        );
        assert_eq!(
            level(&team, &narrowed, "https://github.com/acme/app"),
            Some("read"),
            "the agent's row narrows its team's level for that repository"
        );
        let none = v1::WorkspaceSpec {
            workspace_id: "ws-2".into(),
            ..Default::default()
        };
        assert!(
            readers_only(&none, &reading, &lead),
            "a run with no checkout at a read level reads through the tools and is a reader run"
        );
        let writing = v1::TeamSnapshot {
            repo_access: "write".into(),
            ..Default::default()
        };
        assert!(
            !readers_only(&none, &writing, &lead),
            "a run with no checkout at a write level is not a reader run"
        );
    }

    /// TMW-116: a workspace with one checkout starts its sessions in that checkout and says so;
    /// with several or none they start in the root.
    #[test]
    fn a_workspace_with_one_checkout_starts_in_it() {
        let dir = tempfile::tempdir().unwrap();
        let repository = |url: &str, path: &str| v1::RepositorySpec {
            url: url.into(),
            path: path.into(),
            ..Default::default()
        };
        let mut spec = v1::WorkspaceSpec {
            workspace_id: "ws-1".into(),
            repositories: vec![
                repository("git@example.test:acme/app.git", "app"),
                repository("https://example.test/acme/absent", ""),
            ],
            ..Default::default()
        };
        assert_eq!(
            single_checkout(&spec, dir.path()),
            None,
            "nothing checked out yet"
        );
        std::fs::create_dir_all(dir.path().join("app/.git")).unwrap();
        assert_eq!(
            single_checkout(&spec, dir.path()),
            Some(PathBuf::from("app")),
            "a repository that is not checked out does not count"
        );
        let text = checkouts_text(
            &spec,
            dir.path(),
            Path::new("app"),
            &team("write"),
            &v1::AgentSpec::default(),
        )
        .unwrap();
        assert!(
            text.starts_with(
                "# Workspace\n\nYou start in the workspace's one checkout, `app/` under the \
                 workspace root, which is not itself a repository. Its checkouts, relative to where \
                 you start:\n\n- `./`: the repository app,"
            ),
            "{text}"
        );
        std::fs::create_dir_all(dir.path().join("absent/.git")).unwrap();
        assert_eq!(single_checkout(&spec, dir.path()), None, "two checkouts");
        std::fs::remove_dir_all(dir.path().join("absent")).unwrap();
        let member = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(member.path().join(".git")).unwrap();
        std::fs::remove_dir_all(dir.path().join("app")).unwrap();
        std::os::unix::fs::symlink(member.path(), dir.path().join("app")).unwrap();
        assert_eq!(
            single_checkout(&spec, dir.path()),
            None,
            "a link to a member's existing checkout"
        );
        spec.repositories.clear();
        assert_eq!(single_checkout(&spec, dir.path()), None, "no repository");
    }

    #[test]
    fn checkouts_go_under_the_workspace_root_only() {
        let spec = |url: &str, path: &str| v1::RepositorySpec {
            url: url.into(),
            path: path.into(),
            ..Default::default()
        };
        assert_eq!(
            checkout_path(&spec("git@host:org/app.git", "")).ok(),
            Some(PathBuf::from("app"))
        );
        assert_eq!(
            checkout_path(&spec("/srv/repos/tool/", "")).ok(),
            Some(PathBuf::from("tool"))
        );
        assert_eq!(
            checkout_path(&spec("x", "src/app")).ok(),
            Some(PathBuf::from("src/app"))
        );
        assert!(checkout_path(&spec("x", "../escape")).is_err());
        assert!(checkout_path(&spec("x", "/abs")).is_err());
    }

    #[test]
    fn the_mirror_takes_the_most_complete_shape() {
        assert!(Shape::Full > Shape::Blobless);
        assert!(Shape::Blobless > Shape::Shallow);
        assert_eq!(Shape::of(&v1::RepositorySpec::default()), Shape::Blobless);
    }

    const LEFT_OUT: usize = 3000;

    fn run_sync(dir: &Path, args: &[&str], input: Option<&str>) -> String {
        use std::io::Write as _;
        let mut child = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
            stdin.write_all(input.as_bytes()).unwrap();
        }
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    /// A repository served for blobless fetches: twenty files under `apps/web` for the sparse
    /// checkout, and `LEFT_OUT` files under `other` that it leaves out.
    fn sparse_origin(at: &Path) -> String {
        std::fs::create_dir_all(at).unwrap();
        run_sync(at, &["init", "--quiet", "--bare", "-b", "main"], None);
        run_sync(at, &["config", "uploadpack.allowFilter", "true"], None);
        run_sync(
            at,
            &["config", "uploadpack.allowAnySHA1InWant", "true"],
            None,
        );
        let mut stream = String::from(
            "commit refs/heads/main\ncommitter Test <test@example.invalid> 1700000000 +0000\ndata 5\nfirst\n",
        );
        let mut file = |path: String, text: String| {
            stream.push_str(&format!(
                "M 100644 inline {path}\ndata {}\n{text}",
                text.len()
            ));
            stream.push('\n');
        };
        file(".gitignore".to_owned(), "build/\n".to_owned());
        for i in 0..20 {
            file(format!("apps/web/f{i}.txt"), format!("web {i}\n"));
        }
        for i in 0..LEFT_OUT {
            file(
                format!("other/d{}/f{i}.txt", i / 100),
                format!("other {i}\n"),
            );
        }
        run_sync(at, &["fast-import", "--quiet"], Some(&stream));
        format!("file://{}", at.display())
    }

    fn sparse_spec(url: &str, id: &str, mode: v1::WorkspaceMode, slots: u32) -> v1::WorkspaceSpec {
        v1::WorkspaceSpec {
            workspace_id: id.into(),
            runtime: "host_dir".into(),
            project_id: "prj-1".into(),
            policy: Some(v1::WorkspacePolicy {
                mode: mode.into(),
                max_workspaces: slots,
                ..Default::default()
            }),
            repositories: vec![v1::RepositorySpec {
                url: url.into(),
                base_ref: "main".into(),
                path: "app".into(),
                fetch: v1::FetchShape::Blobless.into(),
                sparse_paths: vec!["apps/web".into()],
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    async fn ready_app(
        preparer: &PlainWorktrees,
        runtime: &gremlet_harness::host::HostRuntime,
        spec: &v1::WorkspaceSpec,
    ) -> PathBuf {
        preparer
            .admit(runtime, spec, &BTreeSet::new())
            .await
            .expect("room for the workspace");
        let handle = preparer
            .prepare(runtime, spec)
            .await
            .expect("the workspace is prepared");
        runtime.paths(&handle).outside.join("app")
    }

    /// The largest index any traced git process read or wrote, and how often one expanded a
    /// sparse index to the whole tree.
    fn traced(dir: &Path) -> (usize, usize) {
        let mut largest = 0;
        let mut expanded = 0;
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
            expanded += text.matches("\"label\":\"ensure_full_index\"").count();
            for key in ["read/cache_nr", "write/cache_nr"] {
                let key = format!("\"key\":\"{key}\",\"value\":\"");
                for (at, _) in text.match_indices(&key) {
                    let digits: String = text[at + key.len()..]
                        .chars()
                        .take_while(char::is_ascii_digit)
                        .collect();
                    largest = largest.max(digits.parse().unwrap_or(0));
                }
            }
        }
        (largest, expanded)
    }

    /// US-19.1, worker side: on a blobless sparse checkout, handing a shared checkout over,
    /// parking a workspace for another in a one-slot worker, and restoring the parked one never
    /// put the paths the sparse checkout leaves out in an index, and fetch nothing. Every git
    /// process the worker runs records its index through Trace2, so a step whose work grows with
    /// the whole tree fails here.
    #[tokio::test]
    async fn us_19_1_hand_over_parking_and_restore_follow_the_sparse_checkout_not_the_tree() {
        let dir = tempfile::tempdir().unwrap();
        let url = sparse_origin(&dir.path().join("origin.git"));
        for (name, mode, slots) in [
            ("shared", v1::WorkspaceMode::Shared, 0),
            ("worktree", v1::WorkspaceMode::Worktree, 1),
        ] {
            let root = dir.path().join(name);
            let runtime = gremlet_harness::host::HostRuntime::new(&root, BTreeMap::new());
            let preparer = PlainWorktrees::new(&root);
            let missing = || {
                let mirror = std::fs::read_dir(root.join("repos"))
                    .unwrap()
                    .flatten()
                    .next()
                    .unwrap()
                    .path();
                run_sync(
                    &mirror,
                    &["rev-list", "--objects", "--all", "--missing=print"],
                    None,
                )
                .lines()
                .filter(|line| line.starts_with('?'))
                .count()
            };
            let app = ready_app(&preparer, &runtime, &sparse_spec(&url, "ws-a", mode, slots)).await;
            std::fs::write(app.join("apps/web/f1.txt"), "changed\n").unwrap();
            std::fs::write(app.join("apps/web/new.txt"), "new\n").unwrap();
            std::fs::remove_file(app.join("apps/web/f2.txt")).unwrap();
            let before = missing();
            assert!(before >= LEFT_OUT, "{name}: the mirror is blobless");

            let trace = dir.path().join(format!("trace-{name}"));
            std::fs::create_dir_all(&trace).unwrap();
            let env =
                BTreeMap::from([("GIT_TRACE2_EVENT".to_owned(), trace.display().to_string())]);
            let back = crate::run::git::PREPARE_ENV
                .scope(env, async {
                    ready_app(&preparer, &runtime, &sparse_spec(&url, "ws-b", mode, slots)).await;
                    ready_app(&preparer, &runtime, &sparse_spec(&url, "ws-a", mode, slots)).await
                })
                .await;

            let read = |path: &str| std::fs::read_to_string(back.join(path)).unwrap();
            assert_eq!(read("apps/web/f1.txt"), "changed\n", "{name}");
            assert_eq!(read("apps/web/new.txt"), "new\n", "{name}");
            assert!(!back.join("apps/web/f2.txt").exists(), "{name}");
            assert!(
                !back.join("other").exists(),
                "{name}: the checkout stays sparse"
            );
            assert_eq!(missing(), before, "{name}: nothing was fetched");
            let (largest, expanded) = traced(&trace);
            assert!(largest > 0, "{name}: git reported its index");
            assert!(
                largest < LEFT_OUT / 10,
                "{name}: an index held {largest} entries, the sparse checkout about 20"
            );
            assert_eq!(
                expanded, 0,
                "{name}: a sparse index was expanded to the whole tree"
            );
        }
    }
}
