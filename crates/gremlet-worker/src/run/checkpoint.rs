//! Workspace checkpoints (architecture sections 6.5 and 7.7, ADR-0012). A checkpoint holds the
//! uncommitted work of a workspace in parts: for each checkout of a repository, its tracked and
//! untracked files as a commit on top of its HEAD, made in its own repository; for the workspace's
//! own files outside its checkouts, a commit in a shadow repository next to the workspace, outside
//! it. Ignored files and files above [`MAX_FILE_BYTES`] are left out, and the second are listed.
//! The agent's own index, branch and stash are never touched, and git hooks never run.
//!
//! A checkpoint stays cheap on a large tree. Each part keeps an index of its own, seeded from the
//! checkout's, so git finds the changed paths through the index's file data, the untracked cache,
//! and the filesystem monitor where there is one, and hashes only those. Lazy fetches are off, so
//! a blobless checkout never fetches a file's contents for a checkpoint, and paths outside its
//! sparse set are never read. What is uploaded is a git bundle per part with only the objects
//! that neither the repository's remote nor the previous checkpoint holds, so the cost of a
//! checkpoint follows the files that changed, not the size of the tree.
//!
//! A checkpoint that builds on the previous one names it as its base; the platform keeps such
//! chains whole, and a chain is at most [`CHAIN_LIMIT`] checkpoints deep. A restore downloads the
//! chain back to what this worker already holds and fetches every bundle before it writes
//! anything, so a restore that cannot complete changes nothing and says why; one that fails while
//! writing puts back what was there.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex as StdMutex, OnceLock};
use std::time::Duration;

use gremlet_core::blob::BlobHash;
use gremlet_proto::v1::{self, CheckpointContents, CheckpointPart, CheckpointReady};
use prost::Message as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use tokio::io::AsyncWriteExt as _;
use tokio::process::Command;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use super::sync::{SessionRemote, SyncError, download, upload_chunks};
use crate::api::CopyAnswer;

/// Files above this size are left out and listed as skipped (section 6.5).
pub const MAX_FILE_BYTES: u64 = 50 * 1024 * 1024;
/// How many checkpoints a chain of bases may hold before a checkpoint stands on its own.
pub const CHAIN_LIMIT: u32 = 16;
/// Automatic checkpoints take at most this share of wall time (section 7.7): the next one waits
/// this many times as long as the last one took.
const WAIT_FACTOR: u32 = 19;
const MAGIC: &[u8] = b"GREMLET-CHECKPOINT-1\n";
const ROOT_REF: &str = "refs/gremlet/checkpoint";
const CHECKOUTS_FILE: &str = "checkouts.json";
const CHAIN_FILE: &str = "chain.json";

fn failed(context: &str, output: &std::process::Output) -> SyncError {
    SyncError::Io {
        context: format!(
            "git {context} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ),
        source: std::io::Error::other("git failed"),
    }
}

fn io(context: impl Into<String>) -> impl FnOnce(std::io::Error) -> SyncError {
    super::sync::io(context)
}

fn text(bytes: Vec<u8>) -> String {
    String::from_utf8_lossy(&bytes).trim().to_owned()
}

/// A short, stable name for a checkout path in ref and file names.
fn key(path: &str) -> String {
    Sha256::digest(path.as_bytes())[..8]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Escape a path for a git glob pattern.
fn glob_escape(path: &str) -> String {
    let mut escaped = String::with_capacity(path.len());
    for c in path.chars() {
        if matches!(c, '*' | '?' | '[' | '\\' | '!' | '#') {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

fn place(path: &str) -> String {
    if path.is_empty() {
        "the workspace's own files".to_owned()
    } else {
        format!("the checkout {path}")
    }
}

/// Which index a git command uses.
#[derive(Clone, Copy)]
enum Index<'a> {
    /// The part's own: the shadow repository's index, or the checkout's checkpoint index.
    Own,
    /// The checkout's own index (the shadow repository has only one).
    Real,
    Temporary(&'a Path),
}

/// The repository of one part.
#[derive(Debug, Clone)]
enum Repo {
    /// The shadow repository whose work tree is the workspace root.
    Shadow { dir: PathBuf, root: PathBuf },
    /// A checkout, with the index the checkpoints of this part keep.
    Checkout { dir: PathBuf, index: PathBuf },
}

impl Repo {
    /// Where the repository is: the shadow's git directory, or the checkout.
    fn place(&self) -> &Path {
        match self {
            Self::Shadow { dir, .. } | Self::Checkout { dir, .. } => dir,
        }
    }

    fn workdir(&self) -> &Path {
        match self {
            Self::Shadow { root, .. } => root,
            Self::Checkout { dir, .. } => dir,
        }
    }

    fn command(&self, index: Index<'_>) -> Command {
        let mut command = Command::new("git");
        let fsmonitor = matches!(self, Self::Checkout { .. })
            && cfg!(any(target_os = "macos", target_os = "windows"));
        command
            .arg("-c")
            .arg("core.hooksPath=/dev/null")
            .arg("-c")
            .arg("core.untrackedCache=true")
            .arg("-c")
            .arg(format!("core.fsmonitor={fsmonitor}"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_AUTHOR_NAME", "Gremlet checkpoint")
            .env("GIT_AUTHOR_EMAIL", "checkpoint@gremlet.invalid")
            .env("GIT_COMMITTER_NAME", "Gremlet checkpoint")
            .env("GIT_COMMITTER_EMAIL", "checkpoint@gremlet.invalid")
            .env_remove("GIT_INDEX_FILE")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_OBJECT_DIRECTORY")
            .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
            .env_remove("GIT_LITERAL_PATHSPECS")
            .kill_on_drop(true);
        let own = match self {
            Self::Shadow { dir, root } => {
                command
                    .arg("-c")
                    .arg("core.autocrlf=false")
                    .arg("--git-dir")
                    .arg(dir)
                    .arg("--work-tree")
                    .arg(root)
                    .current_dir(root);
                None
            }
            Self::Checkout { dir, index } => {
                command.current_dir(dir);
                Some(index.as_path())
            }
        };
        match index {
            Index::Own => {
                if let Some(own) = own {
                    command.env("GIT_INDEX_FILE", own);
                }
            }
            Index::Real => {}
            Index::Temporary(path) => {
                command.env("GIT_INDEX_FILE", path);
            }
        }
        command
    }

    async fn run_with(
        &self,
        index: Index<'_>,
        args: &[&str],
        stdin: Option<&[u8]>,
        env: &[(&str, &str)],
    ) -> Result<Vec<u8>, SyncError> {
        let mut command = self.command(index);
        command
            .args(args)
            .envs(env.iter().copied())
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let context = args.first().copied().unwrap_or_default();
        let mut child = command.spawn().map_err(io(format!("run git {context}")))?;
        if let (Some(bytes), Some(mut pipe)) = (stdin, child.stdin.take()) {
            pipe.write_all(bytes)
                .await
                .map_err(io(format!("write to git {context}")))?;
        }
        let output = child
            .wait_with_output()
            .await
            .map_err(io(format!("run git {context}")))?;
        if !output.status.success() {
            return Err(failed(context, &output));
        }
        Ok(output.stdout)
    }

    async fn run(&self, index: Index<'_>, args: &[&str]) -> Result<String, SyncError> {
        self.run_with(index, args, None, &[]).await.map(text)
    }

    /// Whether the repository holds the commit, without asking any remote.
    async fn has_commit(&self, oid: &str) -> bool {
        let object = format!("{oid}^{{commit}}");
        self.run(Index::Real, &["cat-file", "-e", &object])
            .await
            .is_ok()
    }

    async fn head(&self) -> Option<String> {
        match self {
            Self::Shadow { .. } => None,
            Self::Checkout { .. } => self
                .run(Index::Real, &["rev-parse", "--verify", "--quiet", "HEAD"])
                .await
                .ok()
                .filter(|h| !h.is_empty()),
        }
    }

    async fn branch(&self) -> String {
        match self {
            Self::Shadow { .. } => String::new(),
            Self::Checkout { .. } => self
                .run(Index::Real, &["symbolic-ref", "--quiet", "HEAD"])
                .await
                .ok()
                .and_then(|r| r.strip_prefix("refs/heads/").map(str::to_owned))
                .unwrap_or_default(),
        }
    }

    /// The pathspecs of the checkout's sparse cone; empty when every path is checked out.
    async fn cone(&self) -> Result<Vec<String>, SyncError> {
        if matches!(self, Self::Shadow { .. }) {
            return Ok(Vec::new());
        }
        let sparse = self
            .run(Index::Real, &["config", "--bool", "core.sparseCheckout"])
            .await
            .unwrap_or_default();
        if sparse != "true" {
            return Ok(Vec::new());
        }
        let cone = self
            .run(
                Index::Real,
                &["config", "--bool", "core.sparseCheckoutCone"],
            )
            .await
            .unwrap_or_default();
        if cone == "false" {
            return Err(SyncError::Unrestorable(
                "a sparse checkout that is not in cone mode".into(),
            ));
        }
        let listed = self.run(Index::Real, &["sparse-checkout", "list"]).await?;
        let mut specs = BTreeSet::from([":(glob)*".to_owned()]);
        for dir in listed.lines().map(str::trim).filter(|d| !d.is_empty()) {
            let dir = dir.trim_matches('/');
            specs.insert(format!(":(glob){}/**", glob_escape(dir)));
            let mut parent = Path::new(dir).parent();
            while let Some(p) = parent.filter(|p| !p.as_os_str().is_empty()) {
                specs.insert(format!(":(glob){}/*", glob_escape(&p.to_string_lossy())));
                parent = p.parent();
            }
        }
        Ok(specs.into_iter().collect())
    }

    /// Whether the work tree holds a path in a directory that `index` keeps collapsed as one
    /// sparse entry. Git expands the sparse index for such paths, and the expansion asks for blobs
    /// a partial clone does not hold, which a full index does not. The listing itself is told
    /// to expect such paths, or it would expand the entries it is asked about.
    async fn holds_collapsed(&self, index: Index<'_>) -> Result<bool, SyncError> {
        let listed = self
            .run_with(
                index,
                &["ls-files", "--sparse", "-z"],
                None,
                &[
                    ("GIT_CONFIG_COUNT", "1"),
                    ("GIT_CONFIG_KEY_0", "sparse.expectFilesOutsideOfPatterns"),
                    ("GIT_CONFIG_VALUE_0", "true"),
                ],
            )
            .await?;
        let workdir = self.workdir();
        Ok(listed
            .split(|b| *b == 0)
            .filter(|p| p.ends_with(b"/"))
            .any(|p| workdir.join(String::from_utf8_lossy(p).as_ref()).exists()))
    }

    /// The paths that differ between two trees within `pathspecs`, each with whether `to`
    /// lacks it.
    async fn diff(
        &self,
        from: &str,
        to: &str,
        pathspecs: &[String],
    ) -> Result<Vec<(bool, String)>, SyncError> {
        let mut args = vec![
            "diff-tree",
            "-r",
            "-z",
            "--no-renames",
            "--name-status",
            from,
            to,
            "--",
        ];
        args.extend(pathspecs.iter().map(String::as_str));
        let diff = self.run_with(Index::Real, &args, None, &[]).await?;
        let mut fields = diff.split(|b| *b == 0).filter(|f| !f.is_empty());
        let mut changes = Vec::new();
        while let (Some(status), Some(path)) = (fields.next(), fields.next()) {
            changes.push((
                status.first() == Some(&b'D'),
                String::from_utf8_lossy(path).into_owned(),
            ));
        }
        Ok(changes)
    }

    /// Whether a blob that `tree` replaces in `head` is not in the repository, as in a partial
    /// clone where a run wrote a file the sparse checkout leaves out.
    async fn lacks_replaced_blobs(&self, head: &str, tree: &str) -> Result<bool, SyncError> {
        let diff = self
            .run(
                Index::Real,
                &[
                    "diff-tree",
                    "-r",
                    "--no-renames",
                    "--diff-filter=MT",
                    head,
                    tree,
                ],
            )
            .await?;
        let replaced: String = diff
            .lines()
            .filter_map(|line| {
                let fields: Vec<&str> = line.strip_prefix(':')?.split([' ', '\t']).collect();
                (fields.len() > 4 && fields[0] != "160000").then(|| format!("{}\n", fields[2]))
            })
            .collect();
        if replaced.is_empty() {
            return Ok(false);
        }
        let answer = self
            .run_with(
                Index::Real,
                &["cat-file", "--batch-check=%(objectname)"],
                Some(replaced.as_bytes()),
                &[],
            )
            .await
            .map(text)?;
        Ok(answer.lines().any(|line| line.ends_with(" missing")))
    }
}

/// Pathspecs for every path outside the sparse cone that [`Repo::cone`] returned.
fn outside(cone: &[String]) -> Vec<String> {
    cone.iter()
        .map(|spec| spec.replacen(":(glob)", ":(exclude,glob)", 1))
        .collect()
}

/// One part of a workspace on this worker.
#[derive(Debug, Clone)]
struct Part {
    /// The checkout's path in the workspace; empty for the workspace's own files.
    path: String,
    repo: Repo,
    /// The ref that holds the part's latest checkpoint.
    ref_name: String,
}

/// What the work tree of a part holds now.
struct Captured {
    tree: String,
    head: Option<String>,
    branch: String,
    skipped: Vec<String>,
}

/// The checkpoints this worker has stored for a workspace: the platform's id of the latest, how
/// deep its chain is, and each part's commit in it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Chain {
    checkpoint_id: String,
    depth: u32,
    parts: BTreeMap<String, String>,
    /// The latest is a leftover this worker stored after its attempt was fenced, which a run
    /// starts from only once a person takes it. A chain recorded before this was kept reads as
    /// not one.
    #[serde(default)]
    leftover: bool,
}

/// One checkpoint taken on this worker, before it is uploaded.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    /// The checkpoint's bytes: the header and the parts' bundles.
    pub file: PathBuf,
    /// The tree of the workspace's own files outside its checkouts.
    pub tree_id: String,
    /// The HEAD of the workspace's first checkout.
    pub base_ref: String,
    pub skipped: Vec<String>,
    /// The checkpoint this one builds on.
    pub base_checkpoint_id: String,
    pub contents: CheckpointContents,
    /// The git operation a checkout was in the middle of, as CheckpointReady names it; empty
    /// when none.
    pub git_operation: String,
}

/// One downloaded checkpoint of a chain.
struct Level {
    ready: CheckpointReady,
    contents: CheckpointContents,
    bundles: Vec<Option<PathBuf>>,
}

/// A part written by a restore, with what it held before.
struct Applied {
    part: Part,
    before: String,
    after: String,
    cone: Vec<String>,
    /// The paths outside the cone that a run changed on either side: what differs from its
    /// `HEAD` in the work tree before and in the checkpoint.
    worked: BTreeSet<String>,
    head: Option<HeadBefore>,
    /// The ref that keeps what the work tree held before, when the restore changes it.
    kept: Option<String>,
}

struct HeadBefore {
    symbolic: Option<String>,
    oid: Option<String>,
    /// The branch the restore moves, with where it pointed before.
    branch: Option<(String, Option<String>)>,
}

/// One checkpoint operation at a time per workspace.
fn lock_for(meta: &Path) -> Arc<tokio::sync::Mutex<()>> {
    static LOCKS: OnceLock<StdMutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>> =
        OnceLock::new();
    let mut locks = LOCKS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    locks.entry(meta.to_path_buf()).or_default().clone()
}

/// Where a repository goes in the workspace: the same rule the workspace preparer follows.
pub(super) fn checkout_path(repository: &v1::RepositorySpec) -> Option<String> {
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
    relative(&path).then_some(path)
}

fn relative(path: &str) -> bool {
    !path.is_empty()
        && Path::new(path)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
}

/// The checkpoints of one workspace on this worker: its root, and the directory beside it where
/// the shadow repository, the parts' indexes and the chain are kept.
#[derive(Debug, Clone)]
pub struct Checkpointer {
    meta: PathBuf,
    root: PathBuf,
    workspace_id: String,
}

impl Checkpointer {
    pub fn new(
        meta: impl Into<PathBuf>,
        root: impl Into<PathBuf>,
        workspace_id: impl Into<String>,
    ) -> Self {
        Self {
            meta: meta.into(),
            root: root.into(),
            workspace_id: workspace_id.into(),
        }
    }

    /// Record where the workspace's checkouts are, from the spec it was prepared with.
    pub fn remember_checkouts(&self, spec: &v1::WorkspaceSpec) -> Result<(), SyncError> {
        let paths: Vec<String> = spec.repositories.iter().filter_map(checkout_path).collect();
        std::fs::create_dir_all(&self.meta).map_err(io("create the checkpoint directory"))?;
        let bytes = serde_json::to_vec(&paths).unwrap_or_default();
        std::fs::write(self.meta.join(CHECKOUTS_FILE), bytes)
            .map_err(io("record the workspace's checkouts"))
    }

    fn checkout_paths(&self) -> Vec<String> {
        std::fs::read(self.meta.join(CHECKOUTS_FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Vec<String>>(&bytes).ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|p| relative(p))
            .collect()
    }

    fn shadow(&self) -> Part {
        Part {
            path: String::new(),
            repo: Repo::Shadow {
                dir: self.meta.join("shadow.git"),
                root: self.root.clone(),
            },
            ref_name: ROOT_REF.to_owned(),
        }
    }

    fn checkout(&self, path: &str) -> Part {
        let name = key(path);
        Part {
            path: path.to_owned(),
            repo: Repo::Checkout {
                dir: self.root.join(path),
                index: self.meta.join("checkpoint").join(format!("{name}.index")),
            },
            ref_name: format!("{ROOT_REF}/{}/{name}", self.workspace_id),
        }
    }

    /// The workspace's own files, then every checkout that is on this worker.
    fn parts(&self) -> Vec<Part> {
        let mut parts = vec![self.shadow()];
        for path in self.checkout_paths() {
            if self.root.join(&path).join(".git").exists() {
                parts.push(self.checkout(&path));
            }
        }
        parts
    }

    /// The part a checkpoint names, which must be on this worker.
    fn part(&self, path: &str) -> Result<Part, SyncError> {
        if path.is_empty() {
            return Ok(self.shadow());
        }
        if !relative(path) {
            return Err(SyncError::Corrupt(format!(
                "the checkpoint names the path {path:?}"
            )));
        }
        if !self.root.join(path).join(".git").exists() {
            return Err(SyncError::Unrestorable(format!(
                "the checkout {path} is not prepared on this worker"
            )));
        }
        Ok(self.checkout(path))
    }

    /// The latest checkpoint of the workspace this worker stored or restored.
    pub fn latest(&self) -> Option<String> {
        self.load_chain().map(|chain| chain.checkpoint_id)
    }

    /// Whether a run that starts on this worker's copy of the workspace must first restore
    /// `assigned`, the workspace's latest checkpoint on the platform. Only when this worker
    /// knows its own latest, that is not `assigned`, and either it is a leftover this worker
    /// stored after a fence, or one of its parts does not build on `assigned`'s commit. A
    /// latest that builds on `assigned` holds newer work and is kept, and so is a copy whose
    /// latest this worker does not know.
    pub async fn must_restore(
        &self,
        remote: &dyn SessionRemote,
        assigned: &str,
    ) -> Result<bool, SyncError> {
        let Some(chain) = self.load_chain() else {
            return Ok(false);
        };
        if chain.checkpoint_id == assigned {
            return Ok(false);
        }
        if chain.leftover {
            return Ok(true);
        }
        let lock = lock_for(&self.meta);
        let _guard = lock.lock().await;
        let level = self.download_level(remote, assigned).await?;
        for bundle in level.bundles.iter().flatten() {
            let _ = std::fs::remove_file(bundle);
        }
        for part in &level.contents.parts {
            let Some(head) = chain.parts.get(&part.path) else {
                return Ok(true);
            };
            let Ok(local) = self.part(&part.path) else {
                return Ok(true);
            };
            if !local.repo.has_commit(&part.commit).await {
                return Ok(true);
            }
            let builds_on = local
                .repo
                .run(
                    Index::Real,
                    &["merge-base", "--is-ancestor", &part.commit, head],
                )
                .await
                .is_ok();
            if !builds_on {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn load_chain(&self) -> Option<Chain> {
        std::fs::read(self.meta.join(CHAIN_FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
    }

    fn save_chain(&self, chain: &Chain) -> Result<(), SyncError> {
        let bytes = serde_json::to_vec(chain).unwrap_or_default();
        std::fs::write(self.meta.join(CHAIN_FILE), bytes).map_err(io("record the checkpoint"))
    }

    fn forget_chain(&self) {
        let _ = std::fs::remove_file(self.meta.join(CHAIN_FILE));
    }

    async fn ensure_shadow(&self) -> Result<(), SyncError> {
        let dir = self.meta.join("shadow.git");
        if dir.join("HEAD").exists() {
            return Ok(());
        }
        std::fs::create_dir_all(&dir).map_err(io("create the shadow repository"))?;
        let output = Command::new("git")
            .arg("init")
            .arg("--quiet")
            .arg("--bare")
            .arg(&dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .kill_on_drop(true)
            .output()
            .await
            .map_err(io("run git init"))?;
        if !output.status.success() {
            return Err(failed("init", &output));
        }
        self.shadow()
            .repo
            .run(Index::Own, &["config", "core.bare", "false"])
            .await?;
        Ok(())
    }

    /// Prepare the part's index: the shadow repository keeps its own and leaves out the
    /// checkouts; a checkout's index is copied from the checkout's own whenever its HEAD or its
    /// sparse paths changed, which keeps the file data that lets git skip unchanged files.
    async fn ready_index(&self, part: &Part) -> Result<(), SyncError> {
        match &part.repo {
            Repo::Shadow { dir, .. } => {
                self.ensure_shadow().await?;
                let mut exclude = format!(
                    "/{}/
",
                    super::drive::DIR
                );
                for path in self.checkout_paths() {
                    exclude.push('/');
                    exclude.push_str(&glob_escape(&path));
                    exclude.push_str("/\n");
                }
                let info = dir.join("info");
                std::fs::create_dir_all(&info).map_err(io("create the shadow info directory"))?;
                std::fs::write(info.join("exclude"), exclude)
                    .map_err(io("write the shadow excludes"))?;
            }
            Repo::Checkout { dir, index } => {
                let real = part
                    .repo
                    .run(Index::Real, &["rev-parse", "--git-path", "index"])
                    .await?;
                let real = dir.join(real);
                let sparse = part
                    .repo
                    .run(
                        Index::Real,
                        &["rev-parse", "--git-path", "info/sparse-checkout"],
                    )
                    .await?;
                let head = part.repo.head().await;
                let mut seed = Sha256::new();
                seed.update(head.clone().unwrap_or_default());
                seed.update([0]);
                seed.update(std::fs::read(dir.join(sparse)).unwrap_or_default());
                let seed: String = seed.finalize().iter().map(|b| format!("{b:02x}")).collect();
                let seed_file = index.with_extension("seed");
                if index.exists() && std::fs::read_to_string(&seed_file).is_ok_and(|s| s == seed) {
                    return Ok(());
                }
                if let Some(parent) = index.parent() {
                    std::fs::create_dir_all(parent).map_err(io("create the index directory"))?;
                }
                let _ = std::fs::remove_file(index);
                if real.exists() {
                    std::fs::copy(&real, index).map_err(io("copy the checkout's index"))?;
                } else if head.is_some() {
                    part.repo.run(Index::Own, &["read-tree", "HEAD"]).await?;
                }
                std::fs::write(&seed_file, seed).map_err(io("record the index seed"))?;
            }
        }
        Ok(())
    }

    /// The part's work tree as a tree in its repository: only the paths git reports as changed
    /// are hashed, and those above the size limit are left at what the index held. The Drives'
    /// directory `drive/` is never part of it: the shadow repository excludes it (see
    /// [`Self::ready_index`]) and any change git still reports under it is dropped, so no
    /// checkpoint, whoever stores it, carries a Drive's content.
    async fn capture(&self, part: &Part) -> Result<Captured, SyncError> {
        self.ready_index(part).await?;
        let shadow = matches!(part.repo, Repo::Shadow { .. });
        let full: &[(&str, &str)] = if part.repo.holds_collapsed(Index::Own).await? {
            &[
                ("GIT_CONFIG_COUNT", "1"),
                ("GIT_CONFIG_KEY_0", "index.sparse"),
                ("GIT_CONFIG_VALUE_0", "false"),
            ]
        } else {
            &[]
        };
        let status = part
            .repo
            .run_with(
                Index::Own,
                &[
                    "status",
                    "--porcelain=v1",
                    "-z",
                    "--untracked-files=all",
                    "--no-renames",
                    "--ignore-submodules=all",
                ],
                None,
                full,
            )
            .await?;
        let workdir = part.repo.workdir();
        let mut add = Vec::new();
        let mut skipped = Vec::new();
        for entry in status.split(|b| *b == 0).filter(|e| e.len() > 3) {
            let (x, y) = (entry[0], entry[1]);
            if y == b' ' && x != b'?' {
                continue;
            }
            let path = String::from_utf8_lossy(&entry[3..]).into_owned();
            if shadow && path.split('/').next() == Some(super::drive::DIR) {
                continue;
            }
            if path.ends_with('/') {
                skipped.push(path);
                continue;
            }
            if y != b'D' {
                let size = std::fs::symlink_metadata(workdir.join(&path)).map_or(0, |m| m.len());
                if size > MAX_FILE_BYTES {
                    skipped.push(path);
                    continue;
                }
            }
            add.extend_from_slice(&entry[3..]);
            add.push(0);
        }
        if !add.is_empty() {
            part.repo
                .run_with(
                    Index::Own,
                    &[
                        "add",
                        "--all",
                        "--sparse",
                        "--pathspec-from-file=-",
                        "--pathspec-file-nul",
                    ],
                    Some(&add),
                    &[full, &[("GIT_LITERAL_PATHSPECS", "1")]].concat(),
                )
                .await?;
        }
        let tree = part.repo.run(Index::Own, &["write-tree"]).await?;
        skipped.sort();
        Ok(Captured {
            tree,
            head: part.repo.head().await,
            branch: part.repo.branch().await,
            skipped,
        })
    }

    /// Whether a part still holds what its commit in the last stored checkpoint holds.
    async fn unchanged(&self, part: &Part, captured: &Captured, commit: &str) -> bool {
        let tree = part
            .repo
            .run(Index::Real, &["rev-parse", &format!("{commit}^{{tree}}")])
            .await
            .unwrap_or_default();
        if tree != captured.tree {
            return false;
        }
        if matches!(part.repo, Repo::Shadow { .. }) {
            return true;
        }
        let head = part
            .repo
            .run(
                Index::Real,
                &["rev-parse", "--verify", "--quiet", &format!("{commit}^1")],
            )
            .await
            .ok();
        head == captured.head
    }

    /// Take a checkpoint of the workspace into its parts' repositories and write its bytes under
    /// the workspace's scratch directory. `None` when nothing changed since the last checkpoint
    /// the platform stored.
    pub async fn take(&self) -> Result<Option<Snapshot>, SyncError> {
        let chain = self.load_chain();
        let base = chain.as_ref().filter(|c| c.depth + 1 < CHAIN_LIMIT);
        let scratch = self.meta.join("scratch");
        std::fs::create_dir_all(&scratch).map_err(io("create the checkpoint scratch"))?;
        let stamp = uuid::Uuid::now_v7().simple().to_string();
        let local = self.parts();
        let mut changed = chain.as_ref().is_none_or(|c| c.parts.len() != local.len());
        let mut parts = Vec::new();
        let mut skipped = Vec::new();
        let mut tree_id = String::new();
        let mut base_ref = String::new();
        for part in local {
            let captured = self.capture(&part).await?;
            let previous = match chain.as_ref().and_then(|c| c.parts.get(&part.path)) {
                Some(commit) if part.repo.has_commit(commit).await => Some(commit.clone()),
                _ => None,
            };
            let same = match &previous {
                Some(commit) => self.unchanged(&part, &captured, commit).await,
                None => false,
            };
            changed |= !same;
            if part.path.is_empty() {
                tree_id.clone_from(&captured.tree);
            } else if base_ref.is_empty() {
                base_ref = captured.head.clone().unwrap_or_default();
            }
            skipped.extend(captured.skipped.iter().map(|s| {
                if part.path.is_empty() {
                    s.clone()
                } else {
                    format!("{}/{s}", part.path)
                }
            }));
            parts.push((part, captured, previous, same));
        }
        if !changed {
            return Ok(None);
        }
        let mut contents = CheckpointContents {
            parts: Vec::new(),
            depth: base.map_or(0, |c| c.depth + 1),
        };
        let mut bundles = Vec::new();
        for (part, captured, previous, same) in parts {
            let base_commit = previous.filter(|_| base.is_some());
            if same && let Some(commit) = &base_commit {
                contents.parts.push(CheckpointPart {
                    path: part.path.clone(),
                    branch: captured.branch,
                    head: captured.head.unwrap_or_default(),
                    commit: commit.clone(),
                    base_commit: commit.clone(),
                    size: 0,
                });
                continue;
            }
            let mut args = vec!["commit-tree", captured.tree.as_str()];
            if let Some(head) = &captured.head {
                args.extend(["-p", head.as_str()]);
            }
            if let Some(commit) = &base_commit {
                args.extend(["-p", commit.as_str()]);
            }
            args.extend(["-m", "Gremlet checkpoint"]);
            let commit = part.repo.run(Index::Real, &args).await?;
            part.repo
                .run(Index::Real, &["update-ref", &part.ref_name, &commit])
                .await?;
            let file = scratch.join(format!("part-{stamp}-{}.bundle", key(&part.path)));
            let file_arg = file.display().to_string();
            let mut args = vec![
                "bundle",
                "create",
                "--quiet",
                file_arg.as_str(),
                part.ref_name.as_str(),
            ];
            let checkout = matches!(part.repo, Repo::Checkout { .. });
            if checkout || base_commit.is_some() {
                args.push("--not");
            }
            if checkout {
                args.push("--remotes");
            }
            if let Some(commit) = &base_commit {
                args.push(commit.as_str());
            }
            let undeltified: &[(&str, &str)] = match &captured.head {
                Some(head)
                    if checkout && part.repo.lacks_replaced_blobs(head, &captured.tree).await? =>
                {
                    &[
                        ("GIT_CONFIG_COUNT", "1"),
                        ("GIT_CONFIG_KEY_0", "pack.window"),
                        ("GIT_CONFIG_VALUE_0", "0"),
                    ]
                }
                _ => &[],
            };
            part.repo
                .run_with(Index::Real, &args, None, undeltified)
                .await?;
            let size = std::fs::metadata(&file).map_or(0, |m| m.len());
            contents.parts.push(CheckpointPart {
                path: part.path.clone(),
                branch: captured.branch,
                head: captured.head.unwrap_or_default(),
                commit,
                base_commit: base_commit.unwrap_or_default(),
                size,
            });
            bundles.push(file);
        }
        let file = scratch.join(format!("checkpoint-{stamp}.bin"));
        let mut out = tokio::fs::File::create(&file)
            .await
            .map_err(io("create the checkpoint file"))?;
        let header = contents.encode_to_vec();
        let length = u32::try_from(header.len())
            .map_err(|_| SyncError::Corrupt("the checkpoint header is too large".into()))?;
        out.write_all(MAGIC)
            .await
            .map_err(io("write the checkpoint"))?;
        out.write_all(&length.to_be_bytes())
            .await
            .map_err(io("write the checkpoint"))?;
        out.write_all(&header)
            .await
            .map_err(io("write the checkpoint"))?;
        for bundle in &bundles {
            let bytes = tokio::fs::read(bundle).await.map_err(io("read a bundle"))?;
            out.write_all(&bytes)
                .await
                .map_err(io("write the checkpoint"))?;
            let _ = tokio::fs::remove_file(bundle).await;
        }
        out.flush().await.map_err(io("write the checkpoint"))?;
        let mut git_operation = String::new();
        for part in &contents.parts {
            let operation = super::workspace::unfinished(&self.root.join(&part.path)).await;
            if let Some(name) = operation.and_then(|op| match op {
                "merge" | "rebase" | "revert" => Some(op),
                "cherry-pick" => Some("cherry_pick"),
                _ => None,
            }) {
                name.clone_into(&mut git_operation);
                break;
            }
        }
        Ok(Some(Snapshot {
            file,
            tree_id,
            base_ref,
            skipped,
            base_checkpoint_id: base.map(|c| c.checkpoint_id.clone()).unwrap_or_default(),
            contents,
            git_operation,
        }))
    }

    /// Take a checkpoint and store it on the platform as the workspace's latest. `None` when
    /// nothing changed since the last one. A checkpoint whose base the platform refuses is taken
    /// again on its own.
    pub async fn store(
        &self,
        remote: &dyn SessionRemote,
        ready: CheckpointReady,
    ) -> Result<Option<v1::CheckpointReceipt>, SyncError> {
        let lock = lock_for(&self.meta);
        let _guard = lock.lock().await;
        for _ in 0..2 {
            let Some(snapshot) = self.take().await? else {
                return Ok(None);
            };
            let uploaded = upload(remote, &snapshot, ready.clone()).await;
            let _ = std::fs::remove_file(&snapshot.file);
            match uploaded {
                Ok(receipt) => {
                    self.save_chain(&Chain {
                        checkpoint_id: receipt.checkpoint_id.clone(),
                        depth: snapshot.contents.depth,
                        parts: snapshot
                            .contents
                            .parts
                            .iter()
                            .map(|p| (p.path.clone(), p.commit.clone()))
                            .collect(),
                        leftover: ready.kind() == v1::CheckpointKind::Leftover,
                    })?;
                    return Ok(Some(receipt));
                }
                Err(SyncError::Stale) => return Err(SyncError::Stale),
                Err(error) if snapshot.base_checkpoint_id.is_empty() => return Err(error),
                Err(error) => {
                    tracing::info!(%error, "a checkpoint on its base was refused; taking one on its own");
                    self.forget_chain();
                }
            }
        }
        Err(SyncError::Incomplete)
    }

    async fn download_level(
        &self,
        remote: &dyn SessionRemote,
        checkpoint_id: &str,
    ) -> Result<Level, SyncError> {
        let scratch = self.meta.join("scratch");
        let (ready, file) = fetch(remote, &self.workspace_id, checkpoint_id, &scratch).await?;
        let bytes = std::fs::read(&file).map_err(io("read the checkpoint"))?;
        let _ = std::fs::remove_file(&file);
        let corrupt = || SyncError::Corrupt(format!("checkpoint {checkpoint_id} is malformed"));
        let rest = bytes.strip_prefix(MAGIC).ok_or_else(corrupt)?;
        let (length, rest) = rest.split_first_chunk::<4>().ok_or_else(corrupt)?;
        let length = usize::try_from(u32::from_be_bytes(*length)).map_err(|_| corrupt())?;
        if rest.len() < length {
            return Err(corrupt());
        }
        let (header, mut rest) = rest.split_at(length);
        let contents = CheckpointContents::decode(header).map_err(|_| corrupt())?;
        let mut bundles = Vec::new();
        for part in &contents.parts {
            if part.size == 0 {
                bundles.push(None);
                continue;
            }
            let size = usize::try_from(part.size).map_err(|_| corrupt())?;
            if rest.len() < size {
                return Err(corrupt());
            }
            let (bundle, tail) = rest.split_at(size);
            rest = tail;
            let path = scratch.join(format!(
                "restore-{checkpoint_id}-{}.bundle",
                key(&part.path)
            ));
            std::fs::write(&path, bundle).map_err(io("write a bundle"))?;
            bundles.push(Some(path));
        }
        if !rest.is_empty() {
            return Err(corrupt());
        }
        Ok(Level {
            ready,
            contents,
            bundles,
        })
    }

    /// The commit a part of a checkpoint needs before its bundle can be fetched, if this worker
    /// lacks it.
    async fn needs(&self, part: &CheckpointPart) -> Result<Option<String>, SyncError> {
        let needs = if part.size == 0 {
            &part.commit
        } else {
            &part.base_commit
        };
        if needs.is_empty() || self.part(&part.path)?.repo.has_commit(needs).await {
            return Ok(None);
        }
        Ok(Some(needs.clone()))
    }

    /// Restore the workspace to a stored checkpoint: each checkout comes back on the
    /// checkpoint's branch and HEAD with the files it held, and the workspace's own files as they
    /// were. Files the checkpoint did not hold that are not ignored are removed; ignored files and
    /// files left out for their size stay. Nothing is written until every commit the checkpoint
    /// needs is on this worker; a failure while writing puts every part back.
    pub async fn restore(
        &self,
        remote: &dyn SessionRemote,
        checkpoint_id: &str,
    ) -> Result<(), SyncError> {
        let lock = lock_for(&self.meta);
        let _guard = lock.lock().await;
        self.ensure_shadow().await?;
        let mut levels: Vec<Level> = Vec::new();
        let result = self
            .restore_levels(remote, checkpoint_id, &mut levels)
            .await;
        for level in &levels {
            for (part, bundle) in level.contents.parts.iter().zip(&level.bundles) {
                if let Some(bundle) = bundle {
                    let _ = std::fs::remove_file(bundle);
                }
                if let Ok(local) = self.part(&part.path) {
                    let staged = self.staged_ref(&part.path);
                    let _ = local
                        .repo
                        .run(Index::Real, &["update-ref", "-d", &staged])
                        .await;
                }
            }
        }
        result
    }

    fn staged_ref(&self, path: &str) -> String {
        format!("refs/gremlet/restore/{}/{}", self.workspace_id, key(path))
    }

    async fn restore_levels(
        &self,
        remote: &dyn SessionRemote,
        checkpoint_id: &str,
        levels: &mut Vec<Level>,
    ) -> Result<(), SyncError> {
        levels.push(self.download_level(remote, checkpoint_id).await?);
        let mut missing = BTreeMap::new();
        for part in &levels[0].contents.parts {
            if let Some(commit) = self.needs(part).await? {
                missing.insert(part.path.clone(), commit);
            }
        }
        while !missing.is_empty() {
            let base = levels
                .last()
                .map(|l| l.ready.base_checkpoint_id.clone())
                .unwrap_or_default();
            if base.is_empty() || levels.len() > CHAIN_LIMIT as usize {
                let places: Vec<String> = missing.keys().map(|p| place(p)).collect();
                return Err(SyncError::Unrestorable(format!(
                    "it builds on commits of {} that neither this worker nor the platform holds",
                    places.join(", ")
                )));
            }
            let level = self.download_level(remote, &base).await?;
            for part in &level.contents.parts {
                if part.size == 0 || missing.get(&part.path) != Some(&part.commit) {
                    continue;
                }
                missing.remove(&part.path);
                if let Some(commit) = self.needs(part).await? {
                    missing.insert(part.path.clone(), commit);
                }
            }
            levels.push(level);
        }
        for level in levels.iter().rev() {
            for (part, bundle) in level.contents.parts.iter().zip(&level.bundles) {
                if let Some(bundle) = bundle {
                    self.fetch_bundle(&self.part(&part.path)?, bundle).await?;
                }
            }
        }
        let target = &levels[0];
        for part in &target.contents.parts {
            if !self.part(&part.path)?.repo.has_commit(&part.commit).await {
                return Err(SyncError::Corrupt(format!(
                    "the checkpoint's commit {} did not arrive",
                    part.commit
                )));
            }
        }
        let mut applied: Vec<Applied> = Vec::new();
        for part in &target.contents.parts {
            match self.apply(part).await {
                Ok(done) => applied.push(done),
                Err(error) => {
                    for done in applied.iter().rev() {
                        if let Err(undo) = self.undo(done).await {
                            tracing::warn!(error = %undo, path = %done.part.path, "could not put a restored part back");
                        }
                    }
                    return Err(SyncError::Unrestorable(format!(
                        "writing {} failed, and the workspace was put back as it was: {error}",
                        place(&part.path)
                    )));
                }
            }
        }
        for done in &applied {
            if let Some(kept) = &done.kept {
                tracing::warn!(
                    workspace_id = %self.workspace_id,
                    checkpoint_id,
                    repository = %done.part.repo.place().display(),
                    reference = %kept,
                    "the restore replaced files in the workspace; what it held before is kept under this ref"
                );
            }
        }
        for part in &target.contents.parts {
            let local = self.part(&part.path)?;
            local
                .repo
                .run(Index::Real, &["update-ref", &local.ref_name, &part.commit])
                .await?;
        }
        self.save_chain(&Chain {
            checkpoint_id: checkpoint_id.to_owned(),
            depth: target.contents.depth,
            parts: target
                .contents
                .parts
                .iter()
                .map(|p| (p.path.clone(), p.commit.clone()))
                .collect(),
            leftover: false,
        })
    }

    /// Fetch one part's bundle into its repository, refusing one whose prerequisites are not
    /// here rather than asking any remote for them.
    async fn fetch_bundle(&self, part: &Part, bundle: &Path) -> Result<(), SyncError> {
        let bundle_arg = bundle.display().to_string();
        if let Err(error) = part
            .repo
            .run(Index::Real, &["bundle", "verify", "--quiet", &bundle_arg])
            .await
        {
            return Err(SyncError::Unrestorable(format!(
                "{} needs commits this worker does not have ({error})",
                place(&part.path)
            )));
        }
        let refspec = format!("+{}:{}", part.ref_name, self.staged_ref(&part.path));
        part.repo
            .run(
                Index::Real,
                &[
                    "fetch",
                    "--quiet",
                    "--no-write-fetch-head",
                    &bundle_arg,
                    &refspec,
                ],
            )
            .await?;
        Ok(())
    }

    /// Write one part of a checkpoint over the work tree, putting it back if writing fails.
    async fn apply(&self, part: &CheckpointPart) -> Result<Applied, SyncError> {
        let local = self.part(&part.path)?;
        let captured = self.capture(&local).await?;
        let after = local
            .repo
            .run(
                Index::Real,
                &["rev-parse", &format!("{}^{{tree}}", part.commit)],
            )
            .await?;
        let head = match local.repo {
            Repo::Shadow { .. } => None,
            Repo::Checkout { .. } => {
                let branch = if part.branch.is_empty() {
                    None
                } else {
                    let name = format!("refs/heads/{}", part.branch);
                    let at = local
                        .repo
                        .run(Index::Real, &["rev-parse", "--verify", "--quiet", &name])
                        .await
                        .ok();
                    Some((name, at))
                };
                Some(HeadBefore {
                    symbolic: local
                        .repo
                        .run(Index::Real, &["symbolic-ref", "--quiet", "HEAD"])
                        .await
                        .ok(),
                    oid: captured.head.clone(),
                    branch,
                })
            }
        };
        let cone = local.repo.cone().await?;
        let mut worked = BTreeSet::new();
        if !cone.is_empty() {
            let sides = [
                (captured.head.as_deref(), captured.tree.as_str()),
                (Some(part.head.as_str()), after.as_str()),
            ];
            for (head, tree) in sides {
                if let Some(head) = head {
                    let changed = local.repo.diff(head, tree, &outside(&cone)).await?;
                    worked.extend(changed.into_iter().map(|(_, path)| path));
                }
            }
        }
        let saved = match self
            .load_chain()
            .and_then(|chain| chain.parts.get(&part.path).cloned())
            .or_else(|| captured.head.clone())
        {
            Some(commit) => local
                .repo
                .run(Index::Real, &["rev-parse", &format!("{commit}^{{tree}}")])
                .await
                .ok(),
            None => local
                .repo
                .run(Index::Real, &["hash-object", "-t", "tree", "/dev/null"])
                .await
                .ok(),
        };
        let kept = if captured.tree == after || saved.as_deref() == Some(captured.tree.as_str()) {
            None
        } else {
            let mut args = vec!["commit-tree", captured.tree.as_str()];
            if let Some(head) = &captured.head {
                args.extend(["-p", head.as_str()]);
            }
            args.extend(["-m", "The workspace before a restore"]);
            let commit = local.repo.run(Index::Real, &args).await?;
            let name = format!(
                "refs/gremlet/before-restore/{}/{}/{}",
                self.workspace_id,
                key(&part.path),
                uuid::Uuid::now_v7().simple()
            );
            local
                .repo
                .run(Index::Real, &["update-ref", &name, &commit])
                .await?;
            Some(name)
        };
        let applied = Applied {
            cone,
            worked,
            part: local,
            before: captured.tree,
            after,
            head,
            kept,
        };
        let written = async {
            if applied.head.is_some() {
                let repo = &applied.part.repo;
                if part.branch.is_empty() {
                    repo.run(
                        Index::Real,
                        &["update-ref", "--no-deref", "HEAD", &part.head],
                    )
                    .await?;
                } else {
                    let name = format!("refs/heads/{}", part.branch);
                    repo.run(Index::Real, &["update-ref", &name, &part.head])
                        .await?;
                    repo.run(Index::Real, &["symbolic-ref", "HEAD", &name])
                        .await?;
                }
                repo.run(Index::Real, &["reset", "--quiet", &part.head])
                    .await?;
            }
            self.write_over(
                &applied.part,
                &applied.before,
                &applied.after,
                &applied.cone,
                &applied.worked,
            )
            .await
        }
        .await;
        if let Err(error) = written {
            if let Err(undo) = self.undo(&applied).await {
                tracing::warn!(error = %undo, path = %applied.part.path, "could not put a restored part back");
            }
            return Err(error);
        }
        Ok(applied)
    }

    /// Put a part back as it was before [`Self::apply`].
    async fn undo(&self, applied: &Applied) -> Result<(), SyncError> {
        self.write_over(
            &applied.part,
            &applied.after,
            &applied.before,
            &applied.cone,
            &applied.worked,
        )
        .await?;
        let Some(head) = &applied.head else {
            return Ok(());
        };
        let repo = &applied.part.repo;
        if let Some((name, at)) = &head.branch {
            match at {
                Some(oid) => repo.run(Index::Real, &["update-ref", name, oid]).await?,
                None => repo.run(Index::Real, &["update-ref", "-d", name]).await?,
            };
        }
        match (&head.symbolic, &head.oid) {
            (Some(name), _) => {
                repo.run(Index::Real, &["symbolic-ref", "HEAD", name])
                    .await?;
            }
            (None, Some(oid)) => {
                repo.run(Index::Real, &["update-ref", "--no-deref", "HEAD", oid])
                    .await?;
            }
            (None, None) => {}
        }
        if let Some(oid) = &head.oid {
            repo.run(Index::Real, &["reset", "--quiet", oid]).await?;
        }
        Ok(())
    }

    /// Make the work tree hold `to` where it held `from`: paths that differ are written from
    /// `to`, and paths `to` lacks are removed. Only the sparse cone is considered, and outside
    /// it the paths in `worked`.
    async fn write_over(
        &self,
        part: &Part,
        from: &str,
        to: &str,
        cone: &[String],
        worked: &BTreeSet<String>,
    ) -> Result<(), SyncError> {
        let mut changes = part.repo.diff(from, to, cone).await?;
        if !worked.is_empty() {
            let elsewhere = part.repo.diff(from, to, &outside(cone)).await?;
            changes.extend(
                elsewhere
                    .into_iter()
                    .filter(|(_, path)| worked.contains(path)),
            );
        }
        let mut write = Vec::new();
        let mut remove = Vec::new();
        for (deleted, path) in changes {
            if deleted {
                remove.push(path);
            } else {
                write.extend_from_slice(path.as_bytes());
                write.push(0);
            }
        }
        let workdir = part.repo.workdir();
        for path in &remove {
            let file = workdir.join(path);
            if std::fs::symlink_metadata(&file).is_ok_and(|m| !m.is_dir()) {
                std::fs::remove_file(&file).map_err(io(format!("remove {path}")))?;
            }
            let mut parent = file.parent();
            while let Some(dir) = parent.filter(|d| d.starts_with(workdir) && *d != workdir) {
                if std::fs::remove_dir(dir).is_err() {
                    break;
                }
                parent = dir.parent();
            }
        }
        if write.is_empty() {
            return Ok(());
        }
        let index = self
            .meta
            .join("scratch")
            .join(format!("apply-{}.index", key(&part.path)));
        let _ = std::fs::remove_file(&index);
        let result = async {
            part.repo
                .run(Index::Temporary(&index), &["read-tree", to])
                .await?;
            part.repo
                .run_with(
                    Index::Temporary(&index),
                    &["checkout-index", "--force", "-z", "--stdin"],
                    Some(&write),
                    &[("GIT_NO_LAZY_FETCH", "0")],
                )
                .await
                .map(drop)
        }
        .await;
        let _ = std::fs::remove_file(&index);
        result
    }
}

/// Upload a snapshot in chunks and record it as the workspace's latest checkpoint.
pub async fn upload(
    remote: &dyn SessionRemote,
    snapshot: &Snapshot,
    mut ready: CheckpointReady,
) -> Result<v1::CheckpointReceipt, SyncError> {
    let bytes = std::fs::read(&snapshot.file).map_err(io("read the checkpoint"))?;
    ready.bundle_sha256 = BlobHash::digest(&bytes).as_bytes().to_vec();
    ready.tree_id.clone_from(&snapshot.tree_id);
    ready.base_ref.clone_from(&snapshot.base_ref);
    ready.skipped.clone_from(&snapshot.skipped);
    ready
        .base_checkpoint_id
        .clone_from(&snapshot.base_checkpoint_id);
    ready.git_operation.clone_from(&snapshot.git_operation);
    ready.size = bytes.len() as u64;
    ready.chunks = super::sync::chunk_hashes(&bytes)
        .iter()
        .map(|h| h.as_bytes().to_vec())
        .collect();
    upload_chunks(remote, &bytes).await?;
    for _ in 0..3 {
        match remote.put_checkpoint(&ready).await? {
            CopyAnswer::Accepted(receipt) => return Ok(receipt),
            CopyAnswer::Missing(missing) => {
                for chunk in bytes.chunks(super::sync::CHUNK_BYTES) {
                    let hash = BlobHash::digest(chunk);
                    if missing.contains(&hash) {
                        remote.put_chunk(hash, chunk).await?;
                    }
                }
            }
            CopyAnswer::Stale => return Err(SyncError::Stale),
        }
    }
    Err(SyncError::Incomplete)
}

/// Download a checkpoint's bytes into `scratch`, verified chunk by chunk and as a whole.
pub async fn fetch(
    remote: &dyn SessionRemote,
    workspace_id: &str,
    checkpoint_id: &str,
    scratch: &Path,
) -> Result<(CheckpointReady, PathBuf), SyncError> {
    let ready = remote
        .get_checkpoint(workspace_id, checkpoint_id)
        .await?
        .ok_or(SyncError::Incomplete)?;
    let mut bytes = Vec::new();
    download(remote, &ready.chunks, ready.size, &mut bytes).await?;
    if BlobHash::digest(&bytes).as_bytes().as_slice() != ready.bundle_sha256.as_slice() {
        return Err(SyncError::Corrupt(
            "the checkpoint does not match its hash".into(),
        ));
    }
    std::fs::create_dir_all(scratch).map_err(io("create the checkpoint scratch"))?;
    let path = scratch.join(format!("restore-{checkpoint_id}.bin"));
    std::fs::write(&path, &bytes).map_err(io("write the checkpoint"))?;
    Ok((ready, path))
}

/// Automatic checkpoints during a run (section 7.7): after the harness did something, at most
/// once per interval, and never more than a twentieth of wall time.
pub(crate) struct AutoCheckpoint {
    wake: Arc<Notify>,
    stop: CancellationToken,
    task: tokio::task::JoinHandle<()>,
}

impl AutoCheckpoint {
    pub(crate) fn start(
        checkpointer: Checkpointer,
        remote: Arc<dyn SessionRemote>,
        ready: CheckpointReady,
        interval: Duration,
    ) -> Self {
        let wake = Arc::new(Notify::new());
        let stop = CancellationToken::new();
        let task = tokio::spawn({
            let wake = wake.clone();
            let stop = stop.clone();
            async move {
                let mut next = tokio::time::Instant::now();
                loop {
                    tokio::select! {
                        () = stop.cancelled() => return,
                        () = wake.notified() => {}
                    }
                    tokio::select! {
                        () = stop.cancelled() => return,
                        () = tokio::time::sleep_until(next) => {}
                    }
                    let started = tokio::time::Instant::now();
                    match checkpointer.store(remote.as_ref(), ready.clone()).await {
                        Ok(Some(receipt)) => {
                            tracing::debug!(checkpoint_id = %receipt.checkpoint_id, "stored an automatic checkpoint");
                        }
                        Ok(None) => {}
                        Err(SyncError::Stale) => {
                            tracing::info!(
                                "this worker no longer holds the workspace; automatic checkpoints stop"
                            );
                            return;
                        }
                        Err(error) => tracing::warn!(%error, "an automatic checkpoint failed"),
                    }
                    let took = started.elapsed();
                    next = tokio::time::Instant::now() + interval.max(took * WAIT_FACTOR);
                }
            }
        });
        Self { wake, stop, task }
    }

    /// The harness did something: checkpoint when the interval allows.
    pub(crate) fn touch(&self) {
        self.wake.notify_one();
    }

    /// Stop, waiting for a checkpoint in progress.
    pub(crate) async fn stop(self) {
        self.stop.cancel();
        let _ = self.task.await;
    }
}
