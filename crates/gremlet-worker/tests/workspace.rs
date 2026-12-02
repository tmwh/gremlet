//! The worktree mode of the workspace policy (architecture section 7.7, W1), against local
//! repositories served over `file://`: blobless and sparse fetches, one mirror per repository,
//! parking and restoring, disk pressure as a named cause, and keeping closed workspaces warm.
//! The acceptance tests of US-08 that need a platform run end to end wait for dispatch; these are
//! their worker halves.

#![allow(clippy::unwrap_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use gremlet_harness::WorkspaceRuntime;
use gremlet_harness::host::HostRuntime;
use gremlet_proto::v1;
use gremlet_worker::{PlainWorktrees, PrepareError, WorkspacePreparer};

fn git(dir: &Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

struct Fixture {
    _dir: tempfile::TempDir,
    source: PathBuf,
    url: String,
    root: PathBuf,
    runtime: HostRuntime,
    preparer: PlainWorktrees,
}

impl Fixture {
    /// A repository with three top-level directories, served with partial clone allowed.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        std::fs::create_dir_all(&source).unwrap();
        git(&source, &["init", "--quiet", "-b", "main"]);
        git(&source, &["config", "uploadpack.allowFilter", "true"]);
        git(
            &source,
            &["config", "uploadpack.allowAnySHA1InWant", "true"],
        );
        for (path, text) in [
            ("README.md", "readme\n"),
            ("apps/web/index.ts", "web\n"),
            ("apps/web/keep.txt", "keep\n"),
            ("packages/ui/button.ts", "ui\n"),
            ("docs/guide.md", "guide\n"),
        ] {
            let file = source.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        git(&source, &["add", "--all"]);
        git(&source, &["commit", "--quiet", "-m", "first"]);
        let url = format!("file://{}", source.display());
        let root = dir.path().join("worker");
        let runtime = HostRuntime::new(&root, BTreeMap::new());
        let preparer = PlainWorktrees::new(&root);
        Self {
            _dir: dir,
            source,
            url,
            root,
            runtime,
            preparer,
        }
    }

    fn spec(&self, workspace_id: &str, policy: v1::WorkspacePolicy) -> v1::WorkspaceSpec {
        v1::WorkspaceSpec {
            workspace_id: workspace_id.into(),
            runtime: "host_dir".into(),
            project_id: "prj-1".into(),
            policy: Some(policy),
            repositories: vec![v1::RepositorySpec {
                url: self.url.clone(),
                path: "app".into(),
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    fn checkout(&self, workspace_id: &str) -> PathBuf {
        self.runtime
            .paths(&gremlet_harness::WorkspaceHandle {
                key: workspace_id.into(),
            })
            .outside
            .join("app")
    }

    fn mirrors(&self) -> Vec<PathBuf> {
        std::fs::read_dir(self.root.join("repos"))
            .map(|entries| entries.flatten().map(|e| e.path()).collect())
            .unwrap_or_default()
    }

    async fn ready(&self, spec: &v1::WorkspaceSpec, in_use: &[&str]) {
        let in_use: BTreeSet<String> = in_use.iter().map(|s| (*s).to_owned()).collect();
        self.preparer
            .admit(&self.runtime, spec, &in_use)
            .await
            .expect("room for the workspace");
        self.preparer
            .prepare(&self.runtime, spec)
            .await
            .expect("the workspace is prepared");
    }
}

fn files(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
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
                found.push(
                    path.strip_prefix(dir)
                        .unwrap()
                        .to_string_lossy()
                        .replace(std::path::MAIN_SEPARATOR, "/"),
                );
            }
        }
    }
    found.sort();
    found
}

/// US-08.2, worker side: the default fetch is blobless, and a sparse path materializes only
/// that directory; contents outside it are never fetched.
#[tokio::test]
async fn us_08_2_a_blobless_fetch_with_sparse_paths_materializes_only_those_directories() {
    let fixture = Fixture::new();
    let mut spec = fixture.spec("ws-1", v1::WorkspacePolicy::default());
    spec.repositories[0].sparse_paths = vec!["apps/web".into()];
    fixture.ready(&spec, &[]).await;

    let checkout = fixture.checkout("ws-1");
    assert_eq!(
        files(&checkout),
        ["README.md", "apps/web/index.ts", "apps/web/keep.txt"]
    );
    assert_eq!(
        git(&checkout, &["branch", "--show-current"]),
        "gremlet/ws-1"
    );

    let mirrors = fixture.mirrors();
    assert_eq!(mirrors.len(), 1);
    let mirror = &mirrors[0];
    assert_eq!(
        git(mirror, &["config", "remote.origin.partialclonefilter"]),
        "blob:none"
    );
    let outside = git(
        &fixture.source,
        &["rev-parse", "HEAD:packages/ui/button.ts"],
    );
    let missing = git(
        mirror,
        &["rev-list", "--objects", "--all", "--missing=print"],
    );
    assert!(
        missing.lines().any(|l| l == format!("?{outside}")),
        "a blob outside the sparse paths was fetched: {missing}"
    );
}

/// US-08.3, worker side: one mirror per repository serves every workspace of it, each a
/// worktree that borrows the mirror's objects.
#[tokio::test]
async fn us_08_3_one_mirror_serves_every_workspace_of_a_repository() {
    let fixture = Fixture::new();
    for id in ["ws-1", "ws-2", "ws-3"] {
        fixture
            .ready(&fixture.spec(id, v1::WorkspacePolicy::default()), &[])
            .await;
        assert!(fixture.checkout(id).join("README.md").exists());
        assert_eq!(
            fixture.preparer.directory(&fixture.runtime, id).await,
            Some(fixture.checkout(id)),
            "TMW-116: the terminal opens in the workspace's one checkout"
        );
    }
    let mirrors = fixture.mirrors();
    assert_eq!(mirrors.len(), 1);
    let worktrees = git(&mirrors[0], &["worktree", "list", "--porcelain"]);
    for id in ["ws-1", "ws-2", "ws-3"] {
        assert!(worktrees.contains(&format!("{id}/app")), "{worktrees}");
    }
    let report = fixture.preparer.report(&BTreeSet::new()).await;
    assert_eq!(report.repositories.len(), 1);
    let holding = &report.repositories[0];
    assert_eq!(holding.url, fixture.url);
    assert_eq!(holding.fetch(), v1::FetchShape::Blobless);
    assert!(holding.size_bytes > 0);
    assert!(holding.last_fetch_at.is_some());
    assert_eq!(report.projects.len(), 1);
    assert_eq!(report.projects[0].workspaces, 3);
}

/// US-08.4, worker side: with a limit of two workspaces, the least recently used waiting
/// workspace is parked (its work saved, its directory removed) and restored at its next run;
/// a workspace in use is never touched.
#[tokio::test]
async fn us_08_4_the_least_recently_used_waiting_workspace_is_parked_and_restored() {
    let fixture = Fixture::new();
    let policy = v1::WorkspacePolicy {
        max_workspaces: 2,
        ..Default::default()
    };
    fixture.ready(&fixture.spec("ws-1", policy), &[]).await;
    fixture.ready(&fixture.spec("ws-2", policy), &[]).await;

    let two = fixture.checkout("ws-2");
    std::fs::write(two.join("README.md"), "changed\n").unwrap();
    std::fs::write(two.join("apps/web/new.ts"), "new\n").unwrap();
    std::fs::remove_file(two.join("docs/guide.md")).unwrap();
    git(&two, &["add", "apps/web/new.ts"]);
    git(&two, &["commit", "--quiet", "-m", "work on the branch"]);
    std::fs::write(two.join("untracked.txt"), "scratch\n").unwrap();
    let head = git(&two, &["rev-parse", "HEAD"]);

    // ws-1 is the oldest, but it is in use, so ws-2 is parked.
    fixture
        .ready(&fixture.spec("ws-3", policy), &["ws-1"])
        .await;
    assert!(fixture.checkout("ws-1").exists());
    assert!(fixture.checkout("ws-3").exists());
    assert!(!fixture.root.join("ws").join("ws-2").exists());
    let report = fixture.preparer.report(&BTreeSet::new()).await;
    let parked: Vec<&v1::DiskPart> = report.projects[0]
        .parts
        .iter()
        .filter(|p| p.kind() == v1::DiskPartKind::Parked)
        .collect();
    assert_eq!(parked.len(), 1);
    assert_eq!(parked[0].workspace_id, "ws-2");
    assert!(parked[0].parked_at.is_some());

    // ws-2 comes back: ws-1 is now the least recently used waiting workspace.
    fixture
        .ready(&fixture.spec("ws-2", policy), &["ws-3"])
        .await;
    assert!(!fixture.root.join("ws").join("ws-1").exists());
    assert_eq!(git(&two, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(&two, &["branch", "--show-current"]), "gremlet/ws-2");
    assert_eq!(
        std::fs::read_to_string(two.join("README.md")).unwrap(),
        "changed\n"
    );
    assert_eq!(
        std::fs::read_to_string(two.join("untracked.txt")).unwrap(),
        "scratch\n"
    );
    assert!(!two.join("docs/guide.md").exists());
    let status = git(&two, &["status", "--porcelain"]);
    assert!(status.contains("M README.md"), "{status}");
    assert!(status.contains(" D docs/guide.md"), "{status}");
    assert!(status.contains("?? untracked.txt"), "{status}");
    let mirror = &fixture.mirrors()[0];
    let parked_refs = git(mirror, &["for-each-ref", "refs/gremlet/parked"]);
    assert!(parked_refs.contains("ws-1"), "{parked_refs}");
    assert!(!parked_refs.contains("ws-2"), "{parked_refs}");
}

/// US-08.4: with two waiting workspaces that could be parked, the one used least recently goes,
/// not the oldest or the first by name.
#[tokio::test]
async fn us_08_4_of_two_waiting_workspaces_the_least_recently_used_is_parked() {
    let fixture = Fixture::new();
    let policy = v1::WorkspacePolicy {
        max_workspaces: 3,
        ..Default::default()
    };
    let pause = || tokio::time::sleep(std::time::Duration::from_millis(5));
    for id in ["ws-1", "ws-2", "ws-3"] {
        fixture.ready(&fixture.spec(id, policy), &[]).await;
        pause().await;
    }
    fixture.ready(&fixture.spec("ws-1", policy), &[]).await;
    pause().await;
    let gone = |id: &str| !fixture.root.join("ws").join(id).exists();

    fixture.ready(&fixture.spec("ws-4", policy), &[]).await;
    assert!(gone("ws-2"));
    assert!(!gone("ws-1") && !gone("ws-3") && !gone("ws-4"));
    pause().await;

    fixture.ready(&fixture.spec("ws-5", policy), &[]).await;
    assert!(gone("ws-3"));
    assert!(!gone("ws-1") && !gone("ws-4") && !gone("ws-5"));
    let report = fixture.preparer.report(&BTreeSet::new()).await;
    let mut parked: Vec<&str> = report.projects[0]
        .parts
        .iter()
        .filter(|p| p.kind() == v1::DiskPartKind::Parked)
        .map(|p| p.workspace_id.as_str())
        .collect();
    parked.sort_unstable();
    assert_eq!(parked, ["ws-2", "ws-3"]);
}

/// US-08.4, worker side: a refusal for a low disk says so in words a person reads on the issue,
/// with the sizes in MB or GB and what to do; sizes the worker does not know are left out.
#[test]
fn us_08_4_a_low_disk_refusal_reads_in_plain_words() {
    let low = |needed_bytes| PrepareError::DiskPressure {
        project_id: "prj_1".to_owned(),
        needed_bytes,
        used_bytes: 0,
        budget_bytes: 0,
        free_bytes: 646_029_312,
        min_free_bytes: 1 << 30,
        parts: Vec::new(),
    };
    assert_eq!(
        low(0).to_string(),
        "the computer running the worker is low on disk space: 646 MB is free, and the worker \
         needs at least 1.1 GB free before it starts a run. Free up space on that computer; the \
         run starts again once there is room."
    );
    assert_eq!(
        low(2_400_000_000).to_string(),
        "the computer running the worker is low on disk space: 646 MB is free, and the worker \
         needs 3.5 GB free before it starts this run: about 2.4 GB for the run's workspace and \
         1.1 GB kept free. Free up space on that computer; the run starts again once there is \
         room."
    );
    let budget = PrepareError::DiskPressure {
        project_id: "prj_1".to_owned(),
        needed_bytes: 300_000_000,
        used_bytes: 4_960_000_000,
        budget_bytes: 5_000_000_000,
        free_bytes: 0,
        min_free_bytes: 0,
        parts: Vec::new(),
    };
    assert_eq!(
        budget.to_string(),
        "this project has used its disk budget on the worker: its workspaces there hold 5.0 GB \
         of 5.0 GB, and this run's workspace needs about 300 MB more. Raise the project's disk \
         budget, or wait until its other runs finish; the run starts again once there is room."
    );
}

/// US-08.4, worker side: when the budget is used up and every workspace is in use, the
/// refusal names its cause and what holds the space; at the workspace limit it names that.
#[tokio::test]
async fn us_08_4_disk_pressure_and_the_workspace_limit_are_named_causes() {
    let fixture = Fixture::new();
    fixture
        .ready(&fixture.spec("ws-1", v1::WorkspacePolicy::default()), &[])
        .await;
    let in_use = BTreeSet::from(["ws-1".to_owned()]);
    let tight = v1::WorkspacePolicy {
        disk_budget_bytes: 1,
        ..Default::default()
    };
    let error = fixture
        .preparer
        .admit(&fixture.runtime, &fixture.spec("ws-2", tight), &in_use)
        .await
        .expect_err("no room");
    assert_eq!(error.blocked_reason(), v1::BlockedReason::DiskPressure);
    let PrepareError::DiskPressure {
        parts, used_bytes, ..
    } = &error
    else {
        panic!("{error}");
    };
    assert!(*used_bytes > 0);
    assert!(parts.iter().any(|p| p.kind() == v1::DiskPartKind::Mirror));
    assert!(
        parts.iter().any(|p| p.kind() == v1::DiskPartKind::Workspace
            && p.workspace_id == "ws-1"
            && p.in_use)
    );
    assert!(
        error
            .to_string()
            .starts_with("this project has used its disk budget on the worker"),
        "{error}"
    );
    assert!(fixture.checkout("ws-1").exists());

    let one = v1::WorkspacePolicy {
        max_workspaces: 1,
        ..Default::default()
    };
    let error = fixture
        .preparer
        .admit(&fixture.runtime, &fixture.spec("ws-2", one), &in_use)
        .await
        .expect_err("no room");
    assert_eq!(error.blocked_reason(), v1::BlockedReason::WorkspaceLimit);
    assert!(fixture.checkout("ws-1").exists());
}

/// A closed issue's workspace is removed, or kept warm up to the policy's count; warm ones are
/// the first to go when space is needed.
#[tokio::test]
async fn closed_workspaces_are_removed_or_kept_warm() {
    let fixture = Fixture::new();
    let warm = v1::WorkspacePolicy {
        after_issue: v1::AfterIssue::KeepWarm.into(),
        keep_warm: 1,
        ..Default::default()
    };
    for id in ["ws-1", "ws-2"] {
        fixture.ready(&fixture.spec(id, warm), &[]).await;
    }
    let handle = |id: &str| gremlet_harness::WorkspaceHandle { key: id.into() };
    fixture
        .preparer
        .release(&fixture.runtime, &handle("ws-1"))
        .await
        .unwrap();
    assert!(fixture.checkout("ws-1").exists());
    fixture
        .preparer
        .release(&fixture.runtime, &handle("ws-2"))
        .await
        .unwrap();
    assert!(!fixture.root.join("ws").join("ws-1").exists());
    assert!(fixture.checkout("ws-2").exists());
    let report = fixture.preparer.report(&BTreeSet::new()).await;
    let kinds: Vec<v1::DiskPartKind> = report.projects[0].parts.iter().map(|p| p.kind()).collect();
    assert!(kinds.contains(&v1::DiskPartKind::Warm), "{kinds:?}");
    assert_eq!(report.projects[0].workspaces, 0);

    let removed = fixture.spec("ws-3", v1::WorkspacePolicy::default());
    fixture.ready(&removed, &[]).await;
    fixture
        .preparer
        .release(&fixture.runtime, &handle("ws-3"))
        .await
        .unwrap();
    assert!(!fixture.root.join("ws").join("ws-3").exists());

    let budget = v1::WorkspacePolicy {
        disk_budget_bytes: 1,
        ..Default::default()
    };
    let error = fixture
        .preparer
        .admit(
            &fixture.runtime,
            &fixture.spec("ws-4", budget),
            &BTreeSet::new(),
        )
        .await
        .expect_err("the mirror alone passes a one-byte budget");
    assert_eq!(error.blocked_reason(), v1::BlockedReason::DiskPressure);
    assert!(
        !fixture.root.join("ws").join("ws-2").exists(),
        "the warm workspace went first"
    );
}

/// The mirror follows the most complete shape any workspace needs: a full fetch turns a
/// blobless mirror into a complete one.
#[tokio::test]
async fn a_full_fetch_completes_a_blobless_mirror() {
    let fixture = Fixture::new();
    let mut sparse = fixture.spec("ws-1", v1::WorkspacePolicy::default());
    sparse.repositories[0].sparse_paths = vec!["apps/web".into()];
    fixture.ready(&sparse, &[]).await;
    let mut full = fixture.spec("ws-2", v1::WorkspacePolicy::default());
    full.repositories[0].fetch = v1::FetchShape::Full.into();
    fixture.ready(&full, &[]).await;
    let mirror = &fixture.mirrors()[0];
    let missing = git(
        mirror,
        &["rev-list", "--objects", "--all", "--missing=print"],
    );
    assert!(
        !missing.lines().any(|l| l.starts_with('?')),
        "objects still missing: {missing}"
    );
    let report = fixture.preparer.report(&BTreeSet::new()).await;
    assert_eq!(report.repositories[0].fetch(), v1::FetchShape::Full);
}

/// Modes this worker cannot run yet are refused rather than silently treated as worktrees.
#[tokio::test]
async fn an_unsupported_mode_is_refused() {
    let fixture = Fixture::new();
    let clone = v1::WorkspacePolicy {
        mode: v1::WorkspaceMode::Clone.into(),
        ..Default::default()
    };
    let error = fixture
        .preparer
        .prepare(&fixture.runtime, &fixture.spec("ws-1", clone))
        .await
        .expect_err("clone needs a container runtime");
    assert!(
        error.to_string().contains("WORKSPACE_MODE_CLONE"),
        "{error}"
    );
}
