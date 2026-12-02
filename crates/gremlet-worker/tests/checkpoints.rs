//! Workspace checkpoints on a large tree (architecture sections 6.5 and 7.7, W2), against local
//! repositories served over `file://` and a platform kept in memory: a checkpoint of a blobless,
//! sparse checkout uploads only what changed and never fetches a file's contents; its cost
//! follows the changed files, not the tree; a checkpoint and a parked workspace come back on a
//! second worker that holds only its own mirror; and a restore that cannot complete changes
//! nothing and says why.

#![allow(clippy::unwrap_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use async_trait::async_trait;
use gremlet_core::blob::BlobHash;
use gremlet_harness::host::HostRuntime;
use gremlet_harness::{WorkspaceHandle, WorkspaceRuntime};
use gremlet_proto::v1::{
    self, CheckpointReady, CheckpointReceipt, SessionDivergence, SessionManifest,
};
use gremlet_worker::{
    ApiError, Checkpointer, CopyAnswer, PlainWorktrees, SessionRemote, SyncError, WorkspacePreparer,
};

fn git(dir: &Path, args: &[&str]) -> String {
    git_in(dir, args, None)
}

fn git_in(dir: &Path, args: &[&str], stdin: Option<&[u8]>) -> String {
    let mut child = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("git runs");
    if let Some(bytes) = stdin {
        child.stdin.take().unwrap().write_all(bytes).unwrap();
    }
    drop(child.stdin.take());
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// The platform's side, kept in memory: chunks, and checkpoints with their bases.
#[derive(Default)]
struct Platform {
    chunks: Mutex<BTreeMap<BlobHash, Vec<u8>>>,
    checkpoints: Mutex<Vec<CheckpointReady>>,
    uploaded: Mutex<u64>,
}

impl Platform {
    fn uploaded(&self) -> u64 {
        *self.uploaded.lock().unwrap()
    }

    fn latest(&self) -> CheckpointReady {
        self.checkpoints.lock().unwrap().last().cloned().unwrap()
    }

    /// Stores `id` again under a new id, as taking a leftover does, and returns the new id.
    fn copy(&self, id: &str) -> String {
        let mut checkpoints = self.checkpoints.lock().unwrap();
        let mut copy = checkpoints
            .iter()
            .find(|c| c.checkpoint_id == id)
            .cloned()
            .unwrap();
        copy.checkpoint_id = format!("ckp-{}-copy", checkpoints.len() + 1);
        copy.kind = v1::CheckpointKind::Manual.into();
        checkpoints.push(copy.clone());
        copy.checkpoint_id
    }
}

#[async_trait]
impl SessionRemote for Platform {
    async fn has_chunk(&self, hash: BlobHash) -> Result<bool, ApiError> {
        Ok(self.chunks.lock().unwrap().contains_key(&hash))
    }

    async fn put_chunk(&self, hash: BlobHash, bytes: &[u8]) -> Result<(), ApiError> {
        *self.uploaded.lock().unwrap() += bytes.len() as u64;
        self.chunks.lock().unwrap().insert(hash, bytes.to_vec());
        Ok(())
    }

    async fn get_chunk(&self, hash: BlobHash, _size: usize) -> Result<Option<Vec<u8>>, ApiError> {
        Ok(self.chunks.lock().unwrap().get(&hash).cloned())
    }

    async fn put_manifest(&self, _: &SessionManifest) -> Result<CopyAnswer<u64>, ApiError> {
        Ok(CopyAnswer::Stale)
    }

    async fn get_manifest(
        &self,
        _: &str,
        _: &str,
        _: u32,
    ) -> Result<Option<SessionManifest>, ApiError> {
        Ok(None)
    }

    async fn report_divergence(&self, _: &str, _: &SessionDivergence) -> Result<(), ApiError> {
        Ok(())
    }

    async fn put_checkpoint(
        &self,
        checkpoint: &CheckpointReady,
    ) -> Result<CopyAnswer<CheckpointReceipt>, ApiError> {
        let chunks = self.chunks.lock().unwrap();
        let missing: Vec<BlobHash> = checkpoint
            .chunks
            .iter()
            .map(|c| BlobHash::from_bytes(c).unwrap())
            .filter(|h| !chunks.contains_key(h))
            .collect();
        if !missing.is_empty() {
            return Ok(CopyAnswer::Missing(missing));
        }
        let mut checkpoints = self.checkpoints.lock().unwrap();
        if !checkpoint.base_checkpoint_id.is_empty() {
            assert!(
                checkpoints
                    .iter()
                    .any(|c| c.checkpoint_id == checkpoint.base_checkpoint_id),
                "the base is stored"
            );
        }
        let mut stored = checkpoint.clone();
        stored.checkpoint_id = format!("ckp-{}", checkpoints.len() + 1);
        checkpoints.push(stored.clone());
        Ok(CopyAnswer::Accepted(CheckpointReceipt {
            checkpoint_id: stored.checkpoint_id,
            seq: checkpoints.len() as u64,
        }))
    }

    async fn get_checkpoint(
        &self,
        _: &str,
        checkpoint_id: &str,
    ) -> Result<Option<CheckpointReady>, ApiError> {
        Ok(self
            .checkpoints
            .lock()
            .unwrap()
            .iter()
            .find(|c| c.checkpoint_id == checkpoint_id)
            .cloned())
    }
}

/// A bare repository made with fast-import: `files` files under each of `dirs`, a
/// `.gitignore`, and a README, served with partial clone allowed.
fn origin(at: &Path, dirs: &[(&str, usize)]) -> String {
    origin_sized(at, dirs, 0)
}

/// [`origin`] with files of about `bytes` bytes each.
fn origin_sized(at: &Path, dirs: &[(&str, usize)], bytes: usize) -> String {
    std::fs::create_dir_all(at).unwrap();
    git(at, &["init", "--quiet", "--bare", "-b", "main"]);
    git(at, &["config", "uploadpack.allowFilter", "true"]);
    git(at, &["config", "uploadpack.allowAnySHA1InWant", "true"]);
    let mut stream = Vec::new();
    stream.extend_from_slice(
        b"commit refs/heads/main\ncommitter Test <test@example.invalid> 1700000000 +0000\ndata 5\nfirst\n",
    );
    let mut file = |path: &str, text: &str| {
        stream.extend_from_slice(
            format!("M 100644 inline {path}\ndata {}\n{text}\n", text.len()).as_bytes(),
        );
    };
    file("README.md", "readme\n");
    file(".gitignore", "*.log\nbuild/\n");
    for (dir, files) in dirs {
        for i in 0..*files {
            let line = format!("{dir} file {i}\n");
            let text = line.repeat(bytes / line.len() + 1);
            file(&format!("{dir}/d{}/f{i}.txt", i / 100), &text);
        }
    }
    git_in(at, &["fast-import", "--quiet"], Some(&stream));
    format!("file://{}", at.display())
}

fn add_commit(origin: &Path, path: &str, text: &str) {
    let parent = git(origin, &["rev-parse", "refs/heads/main"]);
    let stream = format!(
        "commit refs/heads/main\ncommitter Test <test@example.invalid> 1700000100 +0000\ndata 7\nsecond\nfrom {parent}\nM 100644 inline {path}\ndata {}\n{text}\n",
        text.len()
    );
    git_in(origin, &["fast-import", "--quiet"], Some(stream.as_bytes()));
}

struct Worker {
    root: PathBuf,
    runtime: HostRuntime,
    preparer: PlainWorktrees,
}

impl Worker {
    fn new(root: PathBuf) -> Self {
        Self {
            runtime: HostRuntime::new(&root, BTreeMap::new()),
            preparer: PlainWorktrees::new(&root),
            root,
        }
    }

    async fn ready(&self, spec: &v1::WorkspaceSpec, in_use: &[&str]) -> Checkpointer {
        let in_use: BTreeSet<String> = in_use.iter().map(|s| (*s).to_owned()).collect();
        self.preparer
            .admit(&self.runtime, spec, &in_use)
            .await
            .expect("room for the workspace");
        self.preparer
            .prepare(&self.runtime, spec)
            .await
            .expect("the workspace is prepared");
        let checkpointer = self.checkpointer(&spec.workspace_id);
        checkpointer.remember_checkouts(spec).unwrap();
        checkpointer
    }

    fn workspace(&self, id: &str) -> PathBuf {
        self.runtime
            .paths(&WorkspaceHandle { key: id.into() })
            .outside
    }

    fn checkout(&self, id: &str) -> PathBuf {
        self.workspace(id).join("app")
    }

    fn checkpointer(&self, id: &str) -> Checkpointer {
        Checkpointer::new(self.root.join("meta").join(id), self.workspace(id), id)
    }

    fn mirror(&self) -> PathBuf {
        std::fs::read_dir(self.root.join("repos"))
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .next()
            .unwrap()
    }

    /// Objects the mirror knows of but does not hold: a lazy fetch would lower the count.
    fn missing_objects(&self) -> usize {
        git(
            &self.mirror(),
            &["rev-list", "--objects", "--all", "--missing=print"],
        )
        .lines()
        .filter(|l| l.starts_with('?'))
        .count()
    }
}

fn spec(url: &str, id: &str, sparse: &[&str], max_workspaces: u32) -> v1::WorkspaceSpec {
    v1::WorkspaceSpec {
        workspace_id: id.into(),
        runtime: "host_dir".into(),
        project_id: "prj-1".into(),
        policy: Some(v1::WorkspacePolicy {
            max_workspaces,
            ..Default::default()
        }),
        repositories: vec![v1::RepositorySpec {
            url: url.into(),
            path: "app".into(),
            fetch: v1::FetchShape::Blobless.into(),
            sparse_paths: sparse.iter().map(|s| (*s).to_owned()).collect(),
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn ready(kind: v1::CheckpointKind) -> CheckpointReady {
    CheckpointReady {
        workspace_id: "ws-1".into(),
        kind: kind.into(),
        ..Default::default()
    }
}

/// Every file under `dir` with its contents, leaving out git's own files.
fn tree(dir: &Path) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(next) = stack.pop() {
        for entry in std::fs::read_dir(&next).unwrap().flatten() {
            let path = entry.path();
            if entry.file_name() == ".git" {
                continue;
            }
            if path.is_dir() {
                stack.push(path);
            } else {
                let name = path.strip_prefix(dir).unwrap().display().to_string();
                found.insert(name, std::fs::read_to_string(&path).unwrap_or_default());
            }
        }
    }
    found
}

fn status(dir: &Path) -> BTreeSet<String> {
    git(dir, &["status", "--porcelain", "--untracked-files=all"])
        .lines()
        .map(str::to_owned)
        .collect()
}

#[tokio::test]
async fn us_22_4_a_checkpoint_of_a_blobless_sparse_checkout_uploads_only_what_changed() {
    let dir = tempfile::tempdir().unwrap();
    let url = origin(
        &dir.path().join("origin.git"),
        &[("apps/web", 300), ("packages/ui", 300), ("docs", 300)],
    );
    let platform = Platform::default();
    let a = Worker::new(dir.path().join("a"));
    let checkpointer = a.ready(&spec(&url, "ws-1", &["apps/web"], 0), &[]).await;
    let checkout = a.checkout("ws-1");
    assert!(!checkout.join("packages").exists());
    let missing_before = a.missing_objects();
    assert!(missing_before >= 600, "the mirror is blobless");

    std::fs::write(checkout.join("apps/web/d0/f1.txt"), "changed\n").unwrap();
    std::fs::write(checkout.join("apps/web/new.txt"), "new\n").unwrap();
    git(&checkout, &["add", "apps/web/new.txt"]);
    git(&checkout, &["commit", "--quiet", "-m", "local work"]);
    std::fs::write(checkout.join("apps/web/d1/f150.txt"), "uncommitted\n").unwrap();
    std::fs::write(checkout.join("apps/web/scratch.txt"), "untracked\n").unwrap();
    std::fs::write(checkout.join("apps/web/out.log"), "ignored\n").unwrap();

    let first = checkpointer
        .store(&platform, ready(v1::CheckpointKind::Auto))
        .await
        .unwrap()
        .expect("a first checkpoint");
    let after_first = platform.uploaded();
    assert!(
        after_first < 8 * 1024,
        "the first checkpoint holds only the changes: {after_first} bytes"
    );
    assert!(platform.latest().base_checkpoint_id.is_empty());

    std::fs::write(checkout.join("apps/web/d2/f250.txt"), "one more change\n").unwrap();
    let second = checkpointer
        .store(&platform, ready(v1::CheckpointKind::Auto))
        .await
        .unwrap()
        .expect("a second checkpoint");
    let second_bytes = platform.uploaded() - after_first;
    let latest = platform.latest();
    assert_eq!(latest.base_checkpoint_id, first.checkpoint_id);
    assert!(
        second_bytes < after_first,
        "the second checkpoint uploads only what changed since the first: {second_bytes} of {after_first} bytes"
    );
    assert_ne!(second.checkpoint_id, first.checkpoint_id);

    assert!(
        checkpointer
            .store(&platform, ready(v1::CheckpointKind::Auto))
            .await
            .unwrap()
            .is_none(),
        "nothing changed, so nothing is uploaded"
    );
    assert_eq!(
        a.missing_objects(),
        missing_before,
        "no file contents were fetched"
    );
    assert!(!checkout.join("packages").exists());
    assert!(!checkout.join("docs").exists());
    let index = git(&checkout, &["diff", "--cached", "--name-only"]);
    assert!(
        index.is_empty(),
        "the checkout's own index is untouched: {index}"
    );
}

/// A checkpoint names the git operation a checkout was in the middle of, so a move can refuse it;
/// an operation a move does not need to know of, such as a bisect, is not named.
#[tokio::test]
async fn a_checkpoint_names_the_git_operation_its_checkout_is_in_the_middle_of() {
    let dir = tempfile::tempdir().unwrap();
    let url = origin(&dir.path().join("origin.git"), &[("apps/web", 3)]);
    let platform = Platform::default();
    let a = Worker::new(dir.path().join("a"));
    let checkpointer = a.ready(&spec(&url, "ws-1", &["apps/web"], 0), &[]).await;
    let checkout = a.checkout("ws-1");
    let head = git(&checkout, &["rev-parse", "HEAD"]);
    let marker =
        |name: &str| checkout.join(git(&checkout, &["rev-parse", "--git-path", name]).trim());

    for (file, named) in [
        ("BISECT_LOG", ""),
        ("CHERRY_PICK_HEAD", "cherry_pick"),
        ("MERGE_HEAD", "merge"),
    ] {
        std::fs::write(marker(file), &head).unwrap();
        std::fs::write(checkout.join("apps/web/d0/f1.txt"), format!("{file}\n")).unwrap();
        checkpointer
            .store(&platform, ready(v1::CheckpointKind::Auto))
            .await
            .unwrap()
            .expect("a checkpoint");
        assert_eq!(platform.latest().git_operation, named, "{file}");
        std::fs::remove_file(marker(file)).unwrap();
    }

    std::fs::write(checkout.join("apps/web/d0/f1.txt"), "done\n").unwrap();
    checkpointer
        .store(&platform, ready(v1::CheckpointKind::Auto))
        .await
        .unwrap()
        .expect("a checkpoint");
    assert_eq!(platform.latest().git_operation, "", "nothing unfinished");
}

/// The cost of a checkpoint on a small and on a large tree with the same changes, against what a
/// scan of the whole sparse cone costs. Files are about 2 KiB, as source files are. What a
/// checkpoint uploads and fetches follows the changed files, which is asserted; its time is only
/// printed for the report, since two timings from one loaded runner race each other. The time
/// bounds are enforced on the large repository fixture (.github/workflows/large-repository.yml).
#[tokio::test]
async fn us_19_1_the_cost_of_a_checkpoint_follows_the_changed_files_not_the_tree() {
    let dir = tempfile::tempdir().unwrap();
    let mut rows = Vec::new();
    for (name, in_cone, outside) in [("small", 200, 400), ("large", 20_000, 40_000)] {
        let url = origin_sized(
            &dir.path().join(format!("{name}.git")),
            &[("apps/web", in_cone), ("packages/ui", outside)],
            2048,
        );
        let platform = Platform::default();
        let worker = Worker::new(dir.path().join(name));
        let checkpointer = worker
            .ready(&spec(&url, "ws-1", &["apps/web"], 0), &[])
            .await;
        let checkout = worker.checkout("ws-1");
        checkpointer
            .store(&platform, ready(v1::CheckpointKind::Auto))
            .await
            .unwrap();
        let missing = worker.missing_objects();
        let mut runs = Vec::new();
        for round in 0..3 {
            let before = platform.uploaded();
            for i in 0..10 {
                std::fs::write(
                    checkout.join(format!("apps/web/d0/f{}.txt", round * 10 + i)),
                    format!("changed {round} {i}\n"),
                )
                .unwrap();
                std::fs::write(
                    checkout.join(format!("apps/web/new-{round}-{i}.txt")),
                    "new\n",
                )
                .unwrap();
            }
            let started = Instant::now();
            checkpointer
                .store(&platform, ready(v1::CheckpointKind::Auto))
                .await
                .unwrap()
                .expect("a checkpoint");
            runs.push((started.elapsed(), platform.uploaded() - before));
        }
        assert_eq!(
            worker.missing_objects(),
            missing,
            "no file contents were fetched"
        );
        let index = dir.path().join(format!("{name}-scan.index"));
        let started = Instant::now();
        let scan = std::process::Command::new("git")
            .args(["add", "--all", "."])
            .current_dir(&checkout)
            .env("GIT_INDEX_FILE", &index)
            .output()
            .unwrap();
        assert!(scan.status.success());
        let scan_took = started.elapsed();
        let bytes = runs.iter().map(|r| r.1).max().unwrap();
        eprintln!(
            "{name}: {} files, {in_cone} in the sparse cone; checkpoints of 20 changed files: {} ms; at most {bytes} bytes uploaded; a scan of the whole cone: {:.0} ms",
            in_cone + outside,
            runs.iter()
                .map(|r| format!("{:.0}", r.0.as_secs_f64() * 1000.0))
                .collect::<Vec<_>>()
                .join(", "),
            scan_took.as_secs_f64() * 1000.0
        );
        rows.push(bytes);
    }
    let (small, large) = (rows[0], rows[1]);
    assert!(
        large <= small + small / 2,
        "the upload follows the changes: {large} bytes on the large tree, {small} on the small one"
    );
}

/// The Drives' directory never reaches a checkpoint, whatever stores it: a run's own, a move's
/// cut-over, or one taken after a restore.
#[tokio::test]
async fn a_checkpoint_never_carries_the_drives_directory() {
    let dir = tempfile::tempdir().unwrap();
    let url = origin(&dir.path().join("origin.git"), &[("apps/web", 5)]);
    let platform = Platform::default();
    let a = Worker::new(dir.path().join("a"));
    let checkpointer = a.ready(&spec(&url, "ws-1", &["apps/web"], 0), &[]).await;
    let workspace = a.workspace("ws-1");
    std::fs::write(workspace.join("notes.md"), "the workspace's own file\n").unwrap();
    std::fs::create_dir_all(workspace.join("drive/team")).unwrap();
    std::fs::write(workspace.join("drive/team/secret.md"), "a Drive file\n").unwrap();
    std::fs::write(workspace.join("drive/PROVENANCE.md"), "a list\n").unwrap();
    checkpointer
        .store(&platform, ready(v1::CheckpointKind::Auto))
        .await
        .unwrap()
        .unwrap();
    std::fs::write(workspace.join("drive/team/secret.md"), "changed\n").unwrap();
    std::fs::write(workspace.join("notes.md"), "changed too\n").unwrap();
    checkpointer
        .store(&platform, ready(v1::CheckpointKind::RunEnd))
        .await
        .unwrap()
        .unwrap();

    let b = Worker::new(dir.path().join("b"));
    let restorer = b.ready(&spec(&url, "ws-1", &["apps/web"], 0), &[]).await;
    restorer
        .restore(&platform, &platform.latest().checkpoint_id)
        .await
        .unwrap();
    let restored = b.workspace("ws-1");
    assert_eq!(
        std::fs::read_to_string(restored.join("notes.md")).unwrap(),
        "changed too\n"
    );
    assert!(
        !restored.join("drive").exists(),
        "no Drive file was checkpointed"
    );
}

#[tokio::test]
async fn us_22_4_a_checkpoint_and_a_parked_workspace_come_back_on_a_second_worker() {
    let dir = tempfile::tempdir().unwrap();
    let url = origin(
        &dir.path().join("origin.git"),
        &[("apps/web", 50), ("docs", 50)],
    );
    let platform = Platform::default();
    let a = Worker::new(dir.path().join("a"));
    let checkpointer = a.ready(&spec(&url, "ws-1", &["apps/web"], 1), &[]).await;
    let checkout = a.checkout("ws-1");
    std::fs::write(checkout.join("apps/web/d0/f1.txt"), "committed\n").unwrap();
    git(&checkout, &["commit", "--quiet", "-am", "unpushed work"]);
    std::fs::write(checkout.join("apps/web/d0/f2.txt"), "uncommitted\n").unwrap();
    std::fs::remove_file(checkout.join("apps/web/d0/f3.txt")).unwrap();
    std::fs::write(checkout.join("apps/web/untracked.txt"), "untracked\n").unwrap();
    std::fs::create_dir_all(checkout.join("build")).unwrap();
    std::fs::write(checkout.join("build/out.txt"), "ignored\n").unwrap();
    std::fs::write(checkout.join("apps/web/run.log"), "ignored\n").unwrap();
    std::fs::write(
        a.workspace("ws-1").join("notes.md"),
        "the workspace's own file\n",
    )
    .unwrap();
    checkpointer
        .store(&platform, ready(v1::CheckpointKind::Auto))
        .await
        .unwrap()
        .unwrap();
    std::fs::write(checkout.join("apps/web/d0/f4.txt"), "later\n").unwrap();
    checkpointer
        .store(&platform, ready(v1::CheckpointKind::RunEnd))
        .await
        .unwrap()
        .unwrap();
    let latest = platform.latest();
    assert!(!latest.base_checkpoint_id.is_empty(), "a chain of two");
    let head = git(&checkout, &["rev-parse", "HEAD"]);
    let expected_status = status(&checkout);
    let mut expected_files = tree(&checkout);
    expected_files.remove("build/out.txt");
    expected_files.remove("apps/web/run.log");

    // A new workspace of the project parks ws-1 on worker A.
    a.ready(&spec(&url, "ws-2", &["apps/web"], 1), &[]).await;
    assert!(!a.workspace("ws-1").exists(), "ws-1 is parked");

    // Worker B has its own mirror only, and none of A's commits.
    let b = Worker::new(dir.path().join("b"));
    let restorer = b.ready(&spec(&url, "ws-1", &["apps/web"], 0), &[]).await;
    let restored = b.checkout("ws-1");
    assert!(
        !b.mirror().join("refs/heads/gremlet/ws-1").exists()
            || git(&b.mirror(), &["rev-parse", "refs/heads/gremlet/ws-1"]) != head
    );
    restorer
        .restore(&platform, &latest.checkpoint_id)
        .await
        .expect("the checkpoint is restored on B");
    assert_eq!(git(&restored, &["rev-parse", "HEAD"]), head);
    assert_eq!(
        git(&restored, &["branch", "--show-current"]),
        "gremlet/ws-1"
    );
    assert_eq!(status(&restored), expected_status);
    assert_eq!(tree(&restored), expected_files);
    assert!(
        !restored.join("build").exists(),
        "ignored files are left out"
    );
    assert!(!restored.join("docs").exists(), "the checkout stays sparse");
    assert_eq!(
        std::fs::read_to_string(b.workspace("ws-1").join("notes.md")).unwrap(),
        "the workspace's own file\n"
    );

    // B goes on from the restored checkpoint.
    std::fs::write(restored.join("apps/web/d0/f5.txt"), "on B\n").unwrap();
    restorer
        .store(&platform, ready(v1::CheckpointKind::Auto))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(platform.latest().base_checkpoint_id, latest.checkpoint_id);
}

#[tokio::test]
async fn us_22_4_a_restore_that_cannot_complete_changes_nothing_and_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let origin_dir = dir.path().join("origin.git");
    let url = origin(&origin_dir, &[("apps/web", 20)]);
    let platform = Platform::default();

    // B fetched before the remote moved on; A works on the newer commit.
    let b = Worker::new(dir.path().join("b"));
    let restorer = b.ready(&spec(&url, "ws-1", &[], 0), &[]).await;
    let restored = b.checkout("ws-1");
    std::fs::write(restored.join("mine.txt"), "B's own\n").unwrap();
    add_commit(&origin_dir, "apps/web/next.txt", "next\n");
    let a = Worker::new(dir.path().join("a"));
    let checkpointer = a.ready(&spec(&url, "ws-1", &[], 0), &[]).await;
    let checkout = a.checkout("ws-1");
    std::fs::write(checkout.join("apps/web/next.txt"), "changed on A\n").unwrap();
    std::fs::write(a.workspace("ws-1").join("notes.md"), "notes\n").unwrap();
    let stored = checkpointer
        .store(&platform, ready(v1::CheckpointKind::Auto))
        .await
        .unwrap()
        .unwrap();

    let before = (
        tree(&b.workspace("ws-1")),
        git(&restored, &["rev-parse", "HEAD"]),
        status(&restored),
    );
    let error = restorer
        .restore(&platform, &stored.checkpoint_id)
        .await
        .expect_err("B lacks the commit the checkpoint is on");
    assert!(matches!(error, SyncError::Unrestorable(_)), "{error}");
    assert!(
        error
            .to_string()
            .contains("needs commits this worker does not have"),
        "{error}"
    );
    let after = (
        tree(&b.workspace("ws-1")),
        git(&restored, &["rev-parse", "HEAD"]),
        status(&restored),
    );
    assert_eq!(after, before, "nothing changed");

    // With the commit fetched, a file that cannot be written stops the restore part way, and
    // every part is put back, the workspace's own files included.
    git(&b.mirror(), &["fetch", "--quiet", "origin"]);
    let locked = restored.join("apps/web");
    let mut permissions = std::fs::metadata(&locked).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o555);
    std::fs::set_permissions(&locked, permissions.clone()).unwrap();
    let error = restorer
        .restore(&platform, &stored.checkpoint_id)
        .await
        .expect_err("apps/web cannot be written");
    std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
    std::fs::set_permissions(&locked, permissions).unwrap();
    assert!(error.to_string().contains("put back as it was"), "{error}");
    let after = (
        tree(&b.workspace("ws-1")),
        git(&restored, &["rev-parse", "HEAD"]),
        status(&restored),
    );
    assert_eq!(after, before, "every part was put back");
    assert!(!b.workspace("ws-1").join("notes.md").exists());

    restorer
        .restore(&platform, &stored.checkpoint_id)
        .await
        .expect("once the directory is writable the restore completes");
    assert_eq!(
        std::fs::read_to_string(restored.join("apps/web/next.txt")).unwrap(),
        "changed on A\n"
    );
    assert!(
        !restored.join("mine.txt").exists(),
        "files the checkpoint did not hold are removed"
    );
}

/// Work a run leaves outside the sparse cone: a new file in a directory the cone leaves out, and
/// a tracked file there that the run wrote by hand.
fn work_outside_the_cone(checkout: &Path) {
    std::fs::create_dir_all(checkout.join("docs/new")).unwrap();
    std::fs::write(checkout.join("docs/new/notes.txt"), "notes\n").unwrap();
    std::fs::create_dir_all(checkout.join("docs/d0")).unwrap();
    std::fs::write(checkout.join("docs/d0/f1.txt"), "changed by hand\n").unwrap();
}

fn assert_work_outside_the_cone_kept(checkout: &Path) {
    let lost: Vec<&str> = [
        ("docs/new/notes.txt", "notes\n"),
        ("docs/d0/f1.txt", "changed by hand\n"),
    ]
    .into_iter()
    .filter(|(path, text)| {
        std::fs::read_to_string(checkout.join(path)).ok().as_deref() != Some(*text)
    })
    .map(|(path, _)| path)
    .collect();
    assert!(
        lost.is_empty(),
        "work outside the sparse cone was lost: {lost:?}"
    );
    assert!(
        !checkout.join("docs/d0/f0.txt").exists() && !checkout.join("docs/d1").exists(),
        "only the run's own work outside the cone is written"
    );
}

fn shared(mut spec: v1::WorkspaceSpec) -> v1::WorkspaceSpec {
    if let Some(policy) = spec.policy.as_mut() {
        policy.mode = v1::WorkspaceMode::Shared.into();
    }
    spec
}

/// US-19.1: a checkpoint restored on another worker keeps the work a run left outside the cone.
#[tokio::test]
async fn us_19_1_a_checkpoint_keeps_work_outside_the_sparse_cone() {
    let dir = tempfile::tempdir().unwrap();
    let url = origin(
        &dir.path().join("origin.git"),
        &[("apps/web", 20), ("docs", 20)],
    );
    let platform = Platform::default();
    let a = Worker::new(dir.path().join("a"));
    let checkpointer = a.ready(&spec(&url, "ws-1", &["apps/web"], 0), &[]).await;
    work_outside_the_cone(&a.checkout("ws-1"));
    let stored = checkpointer
        .store(&platform, ready(v1::CheckpointKind::Auto))
        .await
        .expect("the checkpoint is stored")
        .expect("a checkpoint");

    let b = Worker::new(dir.path().join("b"));
    let restorer = b.ready(&spec(&url, "ws-1", &["apps/web"], 0), &[]).await;
    restorer
        .restore(&platform, &stored.checkpoint_id)
        .await
        .expect("the checkpoint is restored");
    assert_work_outside_the_cone_kept(&b.checkout("ws-1"));
}

/// US-19.1: parking a workspace and readying it again keeps the work a run left outside the cone.
#[tokio::test]
async fn us_19_1_parking_keeps_work_outside_the_sparse_cone() {
    let dir = tempfile::tempdir().unwrap();
    let url = origin(
        &dir.path().join("origin.git"),
        &[("apps/web", 20), ("docs", 20)],
    );
    let worker = Worker::new(dir.path().join("w"));
    worker
        .ready(&spec(&url, "ws-1", &["apps/web"], 1), &[])
        .await;
    work_outside_the_cone(&worker.checkout("ws-1"));
    worker
        .ready(&spec(&url, "ws-2", &["apps/web"], 1), &[])
        .await;
    assert!(!worker.workspace("ws-1").exists(), "ws-1 is parked");
    worker
        .ready(&spec(&url, "ws-1", &["apps/web"], 1), &[])
        .await;
    assert_work_outside_the_cone_kept(&worker.checkout("ws-1"));
}

/// US-19.1: handing a shared checkout over to another workspace and back keeps the work a run left
/// outside the cone, and does not show it to the other workspace.
#[tokio::test]
async fn us_19_1_a_hand_over_keeps_work_outside_the_sparse_cone() {
    let dir = tempfile::tempdir().unwrap();
    let url = origin(
        &dir.path().join("origin.git"),
        &[("apps/web", 20), ("docs", 20)],
    );
    let worker = Worker::new(dir.path().join("w"));
    worker
        .ready(&shared(spec(&url, "ws-1", &["apps/web"], 0)), &[])
        .await;
    work_outside_the_cone(&worker.checkout("ws-1"));
    worker
        .ready(&shared(spec(&url, "ws-2", &["apps/web"], 0)), &[])
        .await;
    let other = worker.checkout("ws-2");
    assert!(
        !other.join("docs/new/notes.txt").exists() && !other.join("docs/d0/f1.txt").exists(),
        "the other workspace does not see ws-1's work"
    );
    worker
        .ready(&shared(spec(&url, "ws-1", &["apps/web"], 0)), &[])
        .await;
    assert_work_outside_the_cone_kept(&worker.checkout("ws-1"));
}

/// What a run start does with the workspace's latest checkpoint on the platform, `assigned`,
/// when the workspace is already on the worker: restore it only when the worker must.
async fn start_run(checkpointer: &Checkpointer, platform: &Platform, assigned: &str) -> bool {
    let restore = checkpointer.must_restore(platform, assigned).await.unwrap();
    if restore {
        checkpointer.restore(platform, assigned).await.unwrap();
    }
    restore
}

/// A worker whose run was fenced: it stored ckp-1 during the run, then kept `lost.txt` and
/// stored it as a leftover after the fence. Returns the worker's checkpointer and the ids.
async fn fenced(dir: &Path, platform: &Platform) -> (Worker, Checkpointer, String, String) {
    let url = origin(&dir.join("origin.git"), &[("apps/web", 5)]);
    let a = Worker::new(dir.join("a"));
    let checkpointer = a.ready(&spec(&url, "ws-1", &["apps/web"], 1), &[]).await;
    let checkout = a.checkout("ws-1");
    std::fs::write(checkout.join("apps/web/kept.txt"), "checkpointed\n").unwrap();
    checkpointer
        .store(platform, ready(v1::CheckpointKind::Auto))
        .await
        .unwrap()
        .unwrap();
    let latest = platform.latest().checkpoint_id;
    std::fs::write(checkout.join("apps/web/lost.txt"), "after the fence\n").unwrap();
    checkpointer
        .store(platform, ready(v1::CheckpointKind::Leftover))
        .await
        .unwrap()
        .unwrap();
    let leftover = platform.latest().checkpoint_id;
    (a, checkpointer, latest, leftover)
}

#[tokio::test]
async fn us_25_4_a_discarded_leftover_whose_restore_was_missed_is_gone_when_the_next_run_starts() {
    let dir = tempfile::tempdir().unwrap();
    let platform = Platform::default();
    let (a, checkpointer, latest, _) = fenced(dir.path(), &platform).await;
    assert!(start_run(&checkpointer, &platform, &latest).await);
    let checkout = a.checkout("ws-1");
    assert!(!checkout.join("apps/web/lost.txt").exists());
    assert!(checkout.join("apps/web/kept.txt").exists());
    assert_eq!(checkpointer.latest().as_deref(), Some(latest.as_str()));
    assert!(
        !start_run(&checkpointer, &platform, &latest).await,
        "once restored, the next run keeps the workspace"
    );
}

#[tokio::test]
async fn us_25_4_a_taken_leftover_starts_the_next_run_from_its_copy() {
    let dir = tempfile::tempdir().unwrap();
    let platform = Platform::default();
    let (a, checkpointer, _, leftover) = fenced(dir.path(), &platform).await;
    let taken = platform.copy(&leftover);
    assert!(start_run(&checkpointer, &platform, &taken).await);
    assert_eq!(
        std::fs::read_to_string(a.checkout("ws-1").join("apps/web/lost.txt")).unwrap(),
        "after the fence\n"
    );
    assert_eq!(checkpointer.latest().as_deref(), Some(taken.as_str()));
}

#[tokio::test]
async fn us_25_4_a_run_on_an_undecided_leftover_starts_from_the_latest_and_taking_it_brings_it_back()
 {
    let dir = tempfile::tempdir().unwrap();
    let platform = Platform::default();
    let (a, checkpointer, latest, leftover) = fenced(dir.path(), &platform).await;
    let checkout = a.checkout("ws-1");
    let held = tree(&checkout);
    assert!(start_run(&checkpointer, &platform, &latest).await);
    assert!(
        !checkout.join("apps/web/lost.txt").exists(),
        "the leftover does not leak into the run"
    );
    let taken = platform.copy(&leftover);
    checkpointer.restore(&platform, &taken).await.unwrap();
    assert_eq!(tree(&checkout), held, "taking it brings back all it held");
}

#[tokio::test]
async fn a_workspace_whose_latest_builds_on_the_assigned_checkpoint_keeps_its_files() {
    let dir = tempfile::tempdir().unwrap();
    let url = origin(&dir.path().join("origin.git"), &[("apps/web", 5)]);
    let platform = Platform::default();
    let a = Worker::new(dir.path().join("a"));
    let checkpointer = a.ready(&spec(&url, "ws-1", &["apps/web"], 1), &[]).await;
    let checkout = a.checkout("ws-1");
    std::fs::write(checkout.join("apps/web/first.txt"), "first\n").unwrap();
    checkpointer
        .store(&platform, ready(v1::CheckpointKind::Auto))
        .await
        .unwrap()
        .unwrap();
    let assigned = platform.latest().checkpoint_id;
    std::fs::write(checkout.join("apps/web/newer.txt"), "newer\n").unwrap();
    checkpointer
        .store(&platform, ready(v1::CheckpointKind::Auto))
        .await
        .unwrap()
        .unwrap();
    let files = tree(&checkout);
    assert!(!start_run(&checkpointer, &platform, &assigned).await);
    assert_eq!(tree(&checkout), files, "the newer work stays");

    // A latest that does not build on the assigned one, as another worker's newer checkpoint,
    // is restored.
    let b = Worker::new(dir.path().join("b"));
    let other = b.ready(&spec(&url, "ws-1", &["apps/web"], 0), &[]).await;
    other.restore(&platform, &assigned).await.unwrap();
    std::fs::write(b.checkout("ws-1").join("apps/web/on-b.txt"), "on b\n").unwrap();
    other
        .store(&platform, ready(v1::CheckpointKind::Auto))
        .await
        .unwrap()
        .unwrap();
    let on_b = platform.latest().checkpoint_id;
    assert!(start_run(&checkpointer, &platform, &on_b).await);
    assert!(checkout.join("apps/web/on-b.txt").exists());
    assert!(!checkout.join("apps/web/newer.txt").exists());
}

#[tokio::test]
async fn a_restore_over_work_never_checkpointed_keeps_that_work_under_a_ref() {
    let dir = tempfile::tempdir().unwrap();
    let url = origin(&dir.path().join("origin.git"), &[("apps/web", 5)]);
    let platform = Platform::default();
    let a = Worker::new(dir.path().join("a"));
    let checkpointer = a.ready(&spec(&url, "ws-1", &["apps/web"], 1), &[]).await;
    let checkout = a.checkout("ws-1");
    std::fs::write(checkout.join("apps/web/first.txt"), "first\n").unwrap();
    checkpointer
        .store(&platform, ready(v1::CheckpointKind::Auto))
        .await
        .unwrap()
        .unwrap();
    let assigned = platform.latest().checkpoint_id;
    // The attempt ends without a final checkpoint and no leftover is stored for it.
    std::fs::write(
        checkout.join("apps/web/unsaved.txt"),
        "never checkpointed\n",
    )
    .unwrap();
    std::fs::remove_file(checkout.join("apps/web/first.txt")).unwrap();

    let b = Worker::new(dir.path().join("b"));
    let other = b.ready(&spec(&url, "ws-1", &["apps/web"], 0), &[]).await;
    other.restore(&platform, &assigned).await.unwrap();
    std::fs::write(b.checkout("ws-1").join("apps/web/on-b.txt"), "on b\n").unwrap();
    other
        .store(&platform, ready(v1::CheckpointKind::Auto))
        .await
        .unwrap()
        .unwrap();
    let on_b = platform.latest().checkpoint_id;

    assert!(start_run(&checkpointer, &platform, &on_b).await);
    assert!(checkout.join("apps/web/on-b.txt").exists());
    assert!(!checkout.join("apps/web/unsaved.txt").exists());
    let kept = git(
        &checkout,
        &[
            "for-each-ref",
            "--format=%(refname)",
            "refs/gremlet/before-restore/ws-1/",
        ],
    );
    assert_eq!(
        kept.lines().count(),
        1,
        "one ref keeps what was there: {kept}"
    );
    assert_eq!(
        git(
            &checkout,
            &["show", &format!("{kept}:apps/web/unsaved.txt")]
        ),
        "never checkpointed"
    );
    assert!(
        git(&checkout, &["ls-tree", "--name-only", &kept, "apps/web/"])
            .lines()
            .all(|name| name != "apps/web/first.txt" && name != "apps/web/on-b.txt"),
        "the ref holds the work tree as it was, deletions included"
    );

    assert!(
        !start_run(&checkpointer, &platform, &on_b).await,
        "once restored, the next run keeps the workspace"
    );
    assert_eq!(
        git(
            &checkout,
            &[
                "for-each-ref",
                "--format=%(refname)",
                "refs/gremlet/before-restore/"
            ]
        ),
        kept,
        "a restore that loses nothing keeps nothing"
    );
}

#[tokio::test]
async fn a_workspace_whose_latest_the_worker_does_not_know_keeps_its_files() {
    let dir = tempfile::tempdir().unwrap();
    let platform = Platform::default();
    let (a, checkpointer, latest, _) = fenced(dir.path(), &platform).await;
    std::fs::remove_file(dir.path().join("a/meta/ws-1/chain.json")).unwrap();
    let files = tree(&a.checkout("ws-1"));
    assert!(!start_run(&checkpointer, &platform, &latest).await);
    assert_eq!(tree(&a.checkout("ws-1")), files);
}

#[tokio::test]
async fn a_chain_recorded_before_leftovers_were_marked_reads_as_not_a_leftover() {
    let dir = tempfile::tempdir().unwrap();
    let platform = Platform::default();
    let (a, checkpointer, latest, leftover) = fenced(dir.path(), &platform).await;
    let chain = dir.path().join("a/meta/ws-1/chain.json");
    let mut recorded: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&chain).unwrap()).unwrap();
    assert_eq!(recorded["checkpoint_id"], leftover.as_str());
    recorded.as_object_mut().unwrap().remove("leftover");
    std::fs::write(&chain, serde_json::to_vec(&recorded).unwrap()).unwrap();
    let files = tree(&a.checkout("ws-1"));
    assert!(
        !start_run(&checkpointer, &platform, &latest).await,
        "it builds on the latest, so the files stay"
    );
    assert_eq!(tree(&a.checkout("ws-1")), files);
}
