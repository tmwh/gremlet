//! The clone mode in containers (architecture section 7.7, W3). A worker that runs containers
//! makes every workspace with repositories a clone of its own that borrows the worker's mirror
//! through alternates: the workspace holds a checkout and its new objects only, the mirror's
//! objects are bound read-only into the workspace's containers at their own path, and git works
//! inside the container. A worktree is refused there, and a clone on the host.

#![allow(clippy::unwrap_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use gremlet_harness::host::HostRuntime;
use gremlet_harness::stub::StubAdapter;
use gremlet_harness::{
    ChildProcess, IsolationLevel, ProcessSpec, WorkspaceHandle, WorkspacePaths, WorkspaceRuntime,
    WorkspaceSpec,
};
use gremlet_proto::v1::{self, platform_frame, worker_frame};
use gremlet_worker::{
    ContainerConfig, PlainWorktrees, Supervisor, SupervisorConfig, WorkspacePreparer, probe_docker,
};
use serde_json::Value;
use tokio::io::AsyncWriteExt as _;

const WAIT: Duration = Duration::from_secs(90);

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

/// A repository served over `file://` with partial clone allowed, and its URL.
fn source(dir: &Path) -> String {
    let source = dir.join("source");
    std::fs::create_dir_all(source.join("src")).unwrap();
    git(&source, &["init", "--quiet", "-b", "main"]);
    git(&source, &["config", "uploadpack.allowFilter", "true"]);
    git(
        &source,
        &["config", "uploadpack.allowAnySHA1InWant", "true"],
    );
    std::fs::write(source.join("README.md"), "readme\n").unwrap();
    std::fs::write(source.join("src/lib.rs"), "// lib\n").unwrap();
    git(&source, &["add", "--all"]);
    git(&source, &["commit", "--quiet", "-m", "first"]);
    format!("file://{}", source.display())
}

fn spec(workspace_id: &str, url: &str, mode: v1::WorkspaceMode, max: u32) -> v1::WorkspaceSpec {
    v1::WorkspaceSpec {
        workspace_id: workspace_id.into(),
        runtime: "host_dir".into(),
        project_id: "prj-1".into(),
        policy: Some(v1::WorkspacePolicy {
            mode: mode.into(),
            max_workspaces: max,
            ..Default::default()
        }),
        repositories: vec![v1::RepositorySpec {
            url: url.into(),
            base_ref: "main".into(),
            path: "app".into(),
            ..Default::default()
        }],
        ..Default::default()
    }
}

/// Host directories that the preparer takes for a container runtime, with the read-only binds
/// it asks for.
struct Contained {
    host: HostRuntime,
    binds: Mutex<BTreeMap<String, Vec<(PathBuf, PathBuf)>>>,
}

#[async_trait]
impl WorkspaceRuntime for Contained {
    async fn ensure(&self, spec: &WorkspaceSpec) -> gremlet_harness::Result<WorkspaceHandle> {
        self.host.ensure(spec).await
    }

    async fn spawn(
        &self,
        ws: &WorkspaceHandle,
        cmd: ProcessSpec,
    ) -> gremlet_harness::Result<Box<dyn ChildProcess>> {
        self.host.spawn(ws, cmd).await
    }

    fn paths(&self, ws: &WorkspaceHandle) -> WorkspacePaths {
        self.host.paths(ws)
    }

    async fn suspend(&self, ws: &WorkspaceHandle) -> gremlet_harness::Result<()> {
        self.host.suspend(ws).await
    }

    async fn destroy(&self, ws: &WorkspaceHandle) -> gremlet_harness::Result<()> {
        self.host.destroy(ws).await
    }

    fn isolation(&self) -> IsolationLevel {
        IsolationLevel::Container
    }

    fn bind_read_only(&self, ws: &WorkspaceHandle, binds: &[(PathBuf, PathBuf)]) -> bool {
        self.binds
            .lock()
            .unwrap()
            .insert(ws.key.clone(), binds.to_vec());
        true
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    url: String,
    root: PathBuf,
    runtime: Contained,
    preparer: PlainWorktrees,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let url = source(dir.path());
        let root = dir.path().join("worker");
        Self {
            runtime: Contained {
                host: HostRuntime::new(&root, BTreeMap::new()),
                binds: Mutex::default(),
            },
            preparer: PlainWorktrees::new(&root),
            root,
            url,
            _dir: dir,
        }
    }

    fn app(&self, id: &str) -> PathBuf {
        self.runtime
            .paths(&WorkspaceHandle { key: id.into() })
            .outside
            .join("app")
    }

    fn mirror(&self) -> PathBuf {
        let mut mirrors: Vec<PathBuf> = std::fs::read_dir(self.root.join("repos"))
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .collect();
        assert_eq!(mirrors.len(), 1);
        mirrors.remove(0)
    }

    async fn ready(&self, spec: &v1::WorkspaceSpec, in_use: &[&str]) {
        let in_use: BTreeSet<String> = in_use.iter().map(|s| (*s).to_owned()).collect();
        self.preparer
            .admit(&self.runtime, spec, &in_use)
            .await
            .unwrap();
        self.preparer.prepare(&self.runtime, spec).await.unwrap();
    }
}

/// A clone is a repository of its own on the issue's branch that borrows the mirror's objects:
/// its new commits stay in the workspace, and the container is given the mirror's objects
/// read-only at their own path.
#[tokio::test]
async fn a_clone_borrows_the_mirrors_objects_and_keeps_its_own() {
    let f = Fixture::new();
    f.ready(&spec("ws", &f.url, v1::WorkspaceMode::Clone, 0), &[])
        .await;
    let app = f.app("ws");
    assert!(app.join(".git").is_dir(), "a clone, not a worktree");
    assert_eq!(git(&app, &["branch", "--show-current"]), "gremlet/ws");
    let objects = std::fs::canonicalize(f.mirror().join("objects")).unwrap();
    assert_eq!(
        std::fs::read_to_string(app.join(".git/objects/info/alternates")).unwrap(),
        format!("{}\n", objects.display())
    );
    assert_eq!(
        f.runtime.binds.lock().unwrap()["ws"],
        vec![(objects.clone(), objects)]
    );
    assert_eq!(
        std::fs::read_to_string(app.join("README.md")).unwrap(),
        "readme\n"
    );

    std::fs::write(app.join("README.md"), "changed\n").unwrap();
    git(&app, &["commit", "--quiet", "-am", "change"]);
    let commit = git(&app, &["rev-parse", "HEAD"]);
    assert!(
        std::process::Command::new("git")
            .args(["cat-file", "-e", &commit])
            .current_dir(f.mirror())
            .status()
            .map(|s| !s.success())
            .unwrap(),
        "the commit is in the clone, not in the mirror"
    );
}

/// A parked clone's work, its commits and its uncommitted and untracked files, is kept in the
/// mirror and comes back on its branch.
#[tokio::test]
async fn a_parked_clone_comes_back_with_its_commits_and_files() {
    let f = Fixture::new();
    let first = spec("first", &f.url, v1::WorkspaceMode::Clone, 1);
    f.ready(&first, &[]).await;
    let app = f.app("first");
    std::fs::write(app.join("README.md"), "committed\n").unwrap();
    git(&app, &["commit", "--quiet", "-am", "work"]);
    let commit = git(&app, &["rev-parse", "HEAD"]);
    std::fs::write(app.join("src/lib.rs"), "// half-done\n").unwrap();
    std::fs::write(app.join("notes.txt"), "untracked\n").unwrap();

    f.ready(&spec("second", &f.url, v1::WorkspaceMode::Clone, 1), &[])
        .await;
    assert!(!app.exists(), "the first workspace is parked");
    assert_eq!(
        git(&f.mirror(), &["rev-parse", "refs/heads/gremlet/first"]),
        commit
    );

    f.ready(&first, &[]).await;
    assert_eq!(git(&app, &["rev-parse", "HEAD"]), commit);
    assert_eq!(git(&app, &["branch", "--show-current"]), "gremlet/first");
    assert_eq!(
        std::fs::read_to_string(app.join("README.md")).unwrap(),
        "committed\n"
    );
    assert_eq!(
        std::fs::read_to_string(app.join("src/lib.rs")).unwrap(),
        "// half-done\n"
    );
    assert_eq!(
        std::fs::read_to_string(app.join("notes.txt")).unwrap(),
        "untracked\n"
    );
}

/// US-06.3: a worktree is refused in a container, and a clone on the host.
#[tokio::test]
async fn us_06_3_a_worktree_is_refused_in_a_container_and_a_clone_on_the_host() {
    let f = Fixture::new();
    let error = f
        .preparer
        .prepare(
            &f.runtime,
            &spec("ws", &f.url, v1::WorkspaceMode::Worktree, 0),
        )
        .await
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("a worktree cannot serve a container"),
        "{error}"
    );
    let host = HostRuntime::new(&f.root, BTreeMap::new());
    let error = f
        .preparer
        .prepare(&host, &spec("ws", &f.url, v1::WorkspaceMode::Clone, 0))
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains("needs the container runtime"),
        "{error}"
    );
}

/// A binary of this workspace, built once. `env` names a prebuilt one. Parallel test processes share
/// the target directory, and every cargo build writes the binary it reports again, even with
/// nothing to rebuild, while another process may be starting it. So they build under one lock and
/// start a copy that is replaced, by a rename, only when the binary changed.
fn binary(package: &str, bin: &str, env: &str, cell: &'static OnceLock<PathBuf>) -> &'static Path {
    cell.get_or_init(|| {
        if let Some(path) = std::env::var_os(env) {
            return PathBuf::from(path);
        }
        let shared = Path::new(env!("CARGO_TARGET_TMPDIR"));
        let lock = std::fs::File::create(shared.join("test-binaries.lock")).expect("the lock file");
        lock.lock().expect("the build lock");
        let output = std::process::Command::new(env!("CARGO"))
            .args([
                "build",
                "--locked",
                "-p",
                package,
                "--bin",
                bin,
                "--message-format=json",
            ])
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .stderr(Stdio::inherit())
            .output()
            .expect("cargo build runs");
        assert!(output.status.success(), "cargo build -p {package} failed");
        let built = String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter(|m| m["reason"] == "compiler-artifact" && m["target"]["name"] == bin)
            .find_map(|m| m["executable"].as_str().map(PathBuf::from))
            .expect("cargo reported the executable");
        let copy = shared.join(bin);
        let source = std::fs::metadata(&built).expect("the built binary");
        let modified = source.modified().expect("its modification time");
        let current = std::fs::metadata(&copy).is_ok_and(|meta| {
            meta.len() == source.len() && meta.modified().is_ok_and(|time| time == modified)
        });
        if !current {
            let next = shared.join(format!("{bin}.{}", std::process::id()));
            std::fs::copy(&built, &next).expect("the copy of the binary");
            std::fs::File::options()
                .write(true)
                .open(&next)
                .and_then(|file| file.set_modified(modified))
                .expect("the copy's modification time");
            std::fs::rename(&next, &copy).expect("the copy in place");
        }
        copy
    })
}

fn stub_bin() -> &'static Path {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    binary(
        "gremlet-harness",
        "gremlet-stub-harness",
        "GREMLET_STUB_HARNESS_BIN",
        &BIN,
    )
}

fn gremlet_bin() -> &'static Path {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    binary("gremlet-cli", "gremlet", "GREMLET_BIN", &BIN)
}

/// Whether this machine can start workspace containers; says why not otherwise.
async fn docker(test: &str) -> bool {
    let why = if cfg!(target_os = "linux") {
        match probe_docker(&ContainerConfig::default()).await {
            Ok(()) => return true,
            Err(error) => error.to_string(),
        }
    } else {
        "the container runtime runs on Linux only".to_owned()
    };
    assert!(
        std::env::var("GREMLET_DOCKER_TESTS").as_deref() != Ok("required"),
        "{test} needs Docker: {why}"
    );
    eprintln!("SKIPPED {test}: {why}");
    false
}

const SCRIPT: &str = r#"{
  "lead": [
    {"when": "commit", "steps": [
      {"do": "tool", "name": "shell", "input": {"command": "echo work >> README.md && git -c user.name=Lead -c user.email=lead@example.invalid commit --quiet -am work && git log --format=%s && git status --porcelain && echo clean"}},
      {"do": "say", "text": "committed"}
    ]}
  ],
  "subagents": []
}"#;

/// In a container, the harness's git works in its clone: it commits on the issue's branch,
/// with the history it borrows from the mirror.
#[tokio::test]
async fn the_harness_commits_in_its_clone_inside_a_container() {
    if !docker("the_harness_commits_in_its_clone_inside_a_container").await {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let url = source(dir.path());
    let root = dir.path().join("worker");
    let home = root.join("homes").join("stub");
    std::fs::create_dir_all(&home).unwrap();
    let script = dir.path().join("script.json");
    std::fs::write(&script, SCRIPT).unwrap();
    let mut login = tokio::process::Command::new(stub_bin())
        .args(["login", "--provider", "stub"])
        .env_clear()
        .env("STUB_CONFIG_DIR", &home)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    login
        .stdin
        .take()
        .unwrap()
        .write_all(b"STUB-CODE\n")
        .await
        .unwrap();
    assert!(login.wait().await.unwrap().success());
    let config = SupervisorConfig::container(&root, gremlet_bin(), ContainerConfig::default())
        .with_adapter("stub", Arc::new(StubAdapter::new(stub_bin(), &script)));
    let supervisor = Supervisor::new(config).unwrap();
    let mut rx = supervisor.connected(&v1::Welcome {
        connection_id: "test".into(),
        shared: true,
        ..Default::default()
    });
    let assign = v1::Assign {
        run_id: "run-1".into(),
        attempt: 1,
        issue_id: "issue-1".into(),
        adapter_contract: "1".into(),
        team: Some(v1::TeamSnapshot {
            team_id: "team".into(),
            harness: "stub".into(),
            lead: Some(v1::AgentSpec {
                handle: "lead".into(),
                model: "stub-lead".into(),
                ..Default::default()
            }),
            repo_access: "write".into(),
            ..Default::default()
        }),
        workspace: Some(spec("ws-1", &url, v1::WorkspaceMode::Clone, 0)),
        session: Some(v1::SessionRef {
            session_id: "session-1".into(),
            ..Default::default()
        }),
        accounts: vec![v1::AccountChoice {
            account_id: "acct".into(),
            harness: "stub".into(),
            ..Default::default()
        }],
        input: Some(v1::RunInput {
            items: vec![v1::InputItem {
                source: "trigger".into(),
                text: "commit".into(),
                ..Default::default()
            }],
        }),
        toolset: Some(v1::ToolsetManifest {
            version: "1".into(),
            tools: Vec::new(),
            definitions: Vec::new(),
        }),
        ..Default::default()
    };
    supervisor
        .handle("cmd-1", platform_frame::Frame::Assign(assign))
        .await;
    let deadline = Instant::now() + WAIT;
    let mut outputs = Vec::new();
    let end = loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let Ok(Some(frame)) = tokio::time::timeout(left, rx.recv()).await else {
            panic!("the run did not end; tool results: {outputs:#?}");
        };
        match frame {
            worker_frame::Frame::EventBatch(batch) => {
                for event in &batch.events {
                    if event.kind == "tool.result" {
                        let payload: Value = serde_json::from_slice(&event.payload_json).unwrap();
                        outputs.push(payload["output"].as_str().unwrap_or_default().to_owned());
                    }
                }
                let ack = v1::Ack {
                    runs: vec![v1::RunAck {
                        run_id: batch.run_id.clone(),
                        attempt: batch.attempt,
                        acked_seq: batch.events.last().map_or(0, |e| e.seq),
                        manifest_version: 0,
                    }],
                    signal_ids: Vec::new(),
                };
                supervisor.handle("", platform_frame::Frame::Ack(ack)).await;
            }
            worker_frame::Frame::RunStatus(status) if status.phase() == v1::RunPhase::Ended => {
                break status.end.unwrap_or_default();
            }
            _ => {}
        }
    };
    assert_eq!(end.reason, "completed", "{end:?}");
    assert_eq!(outputs, ["work\nfirst\nclean\n"], "{outputs:#?}");
    let app = root.join("ws").join("ws-1").join("app");
    assert_eq!(git(&app, &["log", "--format=%s"]), "work\nfirst");
    assert_eq!(git(&app, &["branch", "--show-current"]), "gremlet/ws-1");
}
