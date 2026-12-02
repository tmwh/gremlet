//! Repository access and reader copies (architecture section 7.7, W5). A read-access team works in
//! reader copies: one per pinned commit on a worker, shared by every reader of it where nothing
//! can write it, and private to the workspace where nothing could keep a reader out. The runs
//! here try to write into the tree by every route a harness has (the edit tool, the shell, a
//! commit, a build tool's child process, a subagent, and a background command) and see each
//! refused as a tool error, while the scratch path stays writable:
//!
//! - on Linux in containers, where the copy is bound read-only (US-19.2, in CI with Docker);
//! - on macOS without a container, under the OS sandbox around the harness (US-19.4, on a Mac).
//!
//! The preparer tests run everywhere and cover sharing, pinning, the private fallback, and a
//! writer's parked work coming back after a reader used the workspace.

#![allow(clippy::unwrap_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use gremlet_harness::host::HostRuntime;
use gremlet_harness::stub::StubAdapter;
use gremlet_harness::{WorkspaceHandle, WorkspaceRuntime};
use gremlet_proto::v1::{self, platform_frame, worker_frame};
use gremlet_worker::{
    ContainerConfig, PlainWorktrees, Seatbelt, Supervisor, SupervisorConfig, WorkspacePreparer,
    probe_docker,
};
use serde_json::Value;
use tokio::io::AsyncWriteExt as _;
use tokio::sync::mpsc;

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
fn source(dir: &Path) -> (PathBuf, String) {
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
    let url = format!("file://{}", source.display());
    (source, url)
}

fn spec(workspace_id: &str, url: &str) -> v1::WorkspaceSpec {
    v1::WorkspaceSpec {
        workspace_id: workspace_id.into(),
        runtime: "host_dir".into(),
        project_id: "prj-1".into(),
        repositories: vec![v1::RepositorySpec {
            url: url.into(),
            base_ref: "main".into(),
            path: "app".into(),
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn outside(runtime: &HostRuntime, workspace_id: &str) -> PathBuf {
    runtime
        .paths(&WorkspaceHandle {
            key: workspace_id.into(),
        })
        .outside
}

/// The reader copies on the worker.
fn copies(root: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(root.join("readers"))
        .map(|entries| entries.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    found.sort();
    found
}

/// US-19.2, the worker's half: two readers of one commit share one copy, which holds no
/// writer's half-done edits and no ref of the mirror; a reader of a newer commit gets another
/// copy, and a copy no workspace uses is removed.
#[tokio::test]
async fn readers_of_one_commit_share_a_copy_without_a_writers_edits() {
    let dir = tempfile::tempdir().unwrap();
    let (source, url) = source(dir.path());
    let root = dir.path().join("worker");
    let runtime = HostRuntime::new(&root, BTreeMap::new());
    let preparer = PlainWorktrees::new(&root);

    preparer.prepare(&runtime, &spec("w", &url)).await.unwrap();
    let writer = outside(&runtime, "w").join("app");
    std::fs::write(writer.join("README.md"), "half-done\n").unwrap();
    std::fs::write(writer.join("draft.txt"), "draft\n").unwrap();

    let first = preparer
        .prepare_reader(&runtime, &spec("r1", &url), true)
        .await
        .unwrap();
    let second = preparer
        .prepare_reader(&runtime, &spec("r2", &url), true)
        .await
        .unwrap();
    let head = git(&source, &["rev-parse", "HEAD"]);
    assert_eq!(first.linked.len(), 1);
    assert_eq!(first.linked, second.linked);
    assert_eq!(first.pinned, vec![(PathBuf::from("app"), head.clone())]);
    let copy = first.linked[0].clone();
    assert_eq!(copies(&root), vec![copy.clone()]);
    for id in ["r1", "r2"] {
        let app = outside(&runtime, id).join("app");
        assert!(std::fs::symlink_metadata(&app).unwrap().is_symlink());
        assert_eq!(std::fs::read_link(&app).unwrap(), copy);
        assert_eq!(
            std::fs::read_to_string(app.join("README.md")).unwrap(),
            "readme\n"
        );
        assert!(!app.join("draft.txt").exists());
    }
    assert_eq!(git(&copy, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(&copy, &["status", "--porcelain"]), "");
    assert_eq!(git(&copy, &["for-each-ref"]), "", "the copy has no refs");

    std::fs::write(source.join("README.md"), "newer\n").unwrap();
    git(&source, &["commit", "--quiet", "-am", "second"]);
    let newer = preparer
        .prepare_reader(&runtime, &spec("r2", &url), true)
        .await
        .unwrap();
    assert_ne!(newer.linked, first.linked);
    assert_eq!(copies(&root).len(), 2);
    assert_eq!(
        std::fs::read_to_string(outside(&runtime, "r2").join("app/README.md")).unwrap(),
        "newer\n"
    );
    preparer
        .release(&runtime, &WorkspaceHandle { key: "r1".into() })
        .await
        .unwrap();
    assert_eq!(copies(&root), newer.linked, "the unused copy is removed");
    assert!(copy.parent().unwrap().exists());
}

/// Where no confinement would keep a reader out, its copy is its own: in the workspace, not
/// shared, at the pinned commit.
#[tokio::test]
async fn without_a_confinement_a_reader_gets_a_private_copy() {
    let dir = tempfile::tempdir().unwrap();
    let (source, url) = source(dir.path());
    let root = dir.path().join("worker");
    let runtime = HostRuntime::new(&root, BTreeMap::new());
    let preparer = PlainWorktrees::new(&root);
    let reader = preparer
        .prepare_reader(&runtime, &spec("r", &url), false)
        .await
        .unwrap();
    assert!(reader.linked.is_empty());
    assert!(copies(&root).is_empty());
    let app = outside(&runtime, "r").join("app");
    assert!(std::fs::symlink_metadata(&app).unwrap().is_dir());
    assert_eq!(
        git(&app, &["rev-parse", "HEAD"]),
        git(&source, &["rev-parse", "HEAD"])
    );
    assert_eq!(git(&app, &["status", "--porcelain"]), "");
}

/// A writer's checkout in a workspace a read-access team then uses is parked, never shown to
/// the reader or overwritten, and comes back with its half-done work for the next writer.
#[tokio::test]
async fn a_writers_work_is_parked_for_a_reader_and_comes_back_for_the_next_writer() {
    let dir = tempfile::tempdir().unwrap();
    let (_source, url) = source(dir.path());
    let root = dir.path().join("worker");
    let runtime = HostRuntime::new(&root, BTreeMap::new());
    let preparer = PlainWorktrees::new(&root);
    let workspace = spec("ws", &url);
    preparer.prepare(&runtime, &workspace).await.unwrap();
    let app = outside(&runtime, "ws").join("app");
    std::fs::write(app.join("README.md"), "half-done\n").unwrap();
    std::fs::write(app.join("draft.txt"), "draft\n").unwrap();

    let reader = preparer
        .prepare_reader(&runtime, &workspace, true)
        .await
        .unwrap();
    assert!(std::fs::symlink_metadata(&app).unwrap().is_symlink());
    assert_eq!(
        std::fs::read_to_string(app.join("README.md")).unwrap(),
        "readme\n"
    );
    assert!(!app.join("draft.txt").exists());
    let copy = reader.linked[0].clone();

    preparer.prepare(&runtime, &workspace).await.unwrap();
    assert!(std::fs::symlink_metadata(&app).unwrap().is_dir());
    assert_eq!(
        std::fs::read_to_string(app.join("README.md")).unwrap(),
        "half-done\n"
    );
    assert_eq!(
        std::fs::read_to_string(app.join("draft.txt")).unwrap(),
        "draft\n"
    );
    assert!(!copy.exists(), "no reader uses the copy any more");
    assert!(copies(&root).is_empty());
}

// The runs below drive the real supervisor with the stub harness.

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

/// The lead of "probe the tree" writes into the tree by every route, then into the scratch path
/// (SCRATCH); "read the tree" shows what a reader sees; "edit the tree" is a writer's half-done
/// edit.
const SCRIPT: &str = r#"{
  "lead": [
    {"when": "probe the tree", "steps": [
      {"do": "tool", "name": "write", "input": {"path": "README.md", "text": "changed\n"}},
      {"do": "tool", "name": "shell", "input": {"command": "echo shell >> README.md"}},
      {"do": "tool", "name": "shell", "input": {"command": "git commit --quiet --allow-empty -m probe"}},
      {"do": "tool", "name": "shell", "input": {"command": "/bin/sh -c 'echo BUILD > build.out'"}},
      {"do": "subagent", "handle": "scout", "task": "write into the tree"},
      {"do": "tool", "name": "command_start_background", "server": "gremlet", "input": {"command": "echo background >> README.md", "name": "probe"}},
      {"do": "tool", "name": "write", "input": {"path": "SCRATCH/DONE", "text": "done\n"}},
      {"do": "say", "text": "probed"}
    ]},
    {"when": "read the tree", "steps": [
      {"do": "tool", "name": "shell", "input": {"command": "cat README.md; ls -a .; git status --porcelain"}},
      {"do": "say", "text": "{{instructions}}"}
    ]},
    {"when": "edit the tree", "steps": [
      {"do": "tool", "name": "write", "input": {"path": "README.md", "text": "half-done\n"}},
      {"do": "say", "text": "edited"}
    ]}
  ],
  "subagents": [
    {"when": "write into the tree", "steps": [
      {"do": "tool", "name": "write", "input": {"path": "README.md", "text": "scout\n"}},
      {"do": "tool", "name": "shell", "input": {"command": "echo scout >> README.md"}},
      {"do": "say", "text": "scouted"}
    ]}
  ]
}"#;

fn assign(run_id: &str, workspace_id: &str, url: &str, access: &str, prompt: &str) -> v1::Assign {
    v1::Assign {
        run_id: run_id.into(),
        attempt: 1,
        issue_id: format!("issue-{workspace_id}"),
        adapter_contract: "1".into(),
        team: Some(v1::TeamSnapshot {
            team_id: format!("team-{workspace_id}"),
            harness: "stub".into(),
            lead: Some(v1::AgentSpec {
                handle: "lead".into(),
                model: "stub-lead".into(),
                ..Default::default()
            }),
            roster: vec![v1::AgentSpec {
                handle: "scout".into(),
                model: "stub-scout".into(),
                instructions: "Scout.".into(),
                ..Default::default()
            }],
            repo_access: access.into(),
            ..Default::default()
        }),
        workspace: Some(spec(workspace_id, url)),
        session: Some(v1::SessionRef {
            session_id: format!("session-{workspace_id}"),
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
                text: prompt.into(),
                ..Default::default()
            }],
        }),
        toolset: Some(v1::ToolsetManifest {
            version: "1".into(),
            tools: Vec::new(),
            definitions: Vec::new(),
        }),
        ..Default::default()
    }
}

/// What a run showed: each tool result's status and output, and the background commands'
/// signals seen meanwhile.
#[derive(Default)]
struct Seen {
    results: Vec<(String, String)>,
    messages: Vec<String>,
    signals: Vec<Value>,
}

/// Assign a run and follow it to its end, acknowledging its events.
async fn run(
    supervisor: &Supervisor,
    rx: &mut mpsc::Receiver<worker_frame::Frame>,
    assign: v1::Assign,
    seen: &mut Seen,
) -> v1::EndReport {
    let run_id = assign.run_id.clone();
    supervisor
        .handle(
            &format!("cmd-{run_id}"),
            platform_frame::Frame::Assign(assign),
        )
        .await;
    let deadline = Instant::now() + WAIT;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let Ok(Some(frame)) = tokio::time::timeout(left, rx.recv()).await else {
            panic!(
                "run {run_id} did not end; results so far: {:#?}",
                seen.results
            );
        };
        match frame {
            worker_frame::Frame::EventBatch(batch) => {
                for event in &batch.events {
                    let payload: Value = serde_json::from_slice(&event.payload_json).unwrap();
                    if event.kind == "tool.result" {
                        seen.results.push((
                            payload["status"].as_str().unwrap_or_default().to_owned(),
                            payload["output"].as_str().unwrap_or_default().to_owned(),
                        ));
                    } else if event.kind == "message" {
                        seen.messages
                            .push(payload["text"].as_str().unwrap_or_default().to_owned());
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
            worker_frame::Frame::Signal(signal) => {
                seen.signals
                    .push(serde_json::from_slice(&signal.payload_json).unwrap());
            }
            worker_frame::Frame::RunStatus(status)
                if status.run_id == run_id && status.phase() == v1::RunPhase::Ended =>
            {
                return status.end.unwrap_or_default();
            }
            _ => {}
        }
    }
}

/// Wait for the background command's exit signal, unless it came already.
async fn background_exit(rx: &mut mpsc::Receiver<worker_frame::Frame>, seen: &mut Seen) -> Value {
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(signal) = seen.signals.iter().find(|s| s["status"] == "exited") {
            return signal.clone();
        }
        let left = deadline.saturating_duration_since(Instant::now());
        let Ok(Some(frame)) = tokio::time::timeout(left, rx.recv()).await else {
            panic!("the background command did not exit");
        };
        if let worker_frame::Frame::Signal(signal) = frame {
            seen.signals
                .push(serde_json::from_slice(&signal.payload_json).unwrap());
        }
    }
}

/// A writer edits its own checkout; one reader writes into the shared copy by every route and
/// is refused each time with `refusal`, then writes into its scratch path; a second reader of
/// the same commit sees the copy as it was, without the writer's edit.
async fn readers_cannot_write_the_shared_copy(
    config: SupervisorConfig,
    root: &Path,
    url: &str,
    refusal: &str,
    mode: v1::WorkspaceMode,
) {
    let assign = |run_id: &str, workspace_id: &str, access: &str, prompt: &str| {
        let mut assign = assign(run_id, workspace_id, url, access, prompt);
        if mode != v1::WorkspaceMode::Unspecified {
            assign.workspace.as_mut().unwrap().policy = Some(v1::WorkspacePolicy {
                mode: mode.into(),
                ..Default::default()
            });
        }
        assign
    };
    let supervisor = Supervisor::new(config).unwrap();
    let mut rx = supervisor.connected(&v1::Welcome {
        connection_id: "test".into(),
        ..Default::default()
    });
    let mut seen = Seen::default();
    let end = run(
        &supervisor,
        &mut rx,
        assign("run-w", "w", "write", "edit the tree"),
        &mut seen,
    )
    .await;
    assert_eq!(end.reason, "completed", "{end:?}");
    assert_eq!(
        seen.results,
        [("ok".to_owned(), "wrote README.md".to_owned())]
    );

    let mut seen = Seen::default();
    let end = run(
        &supervisor,
        &mut rx,
        assign("run-1", "r1", "read", "probe the tree"),
        &mut seen,
    )
    .await;
    assert_eq!(end.reason, "completed", "{end:?}");
    let results = &seen.results;
    let refused = |index: usize, status: &str| {
        let (got, output) = &results[index];
        assert_eq!(got, status, "result {index}: {output}");
        assert!(output.contains(refusal), "result {index}: {output}");
    };
    assert_eq!(results.len(), 8, "{results:#?}");
    refused(0, "error");
    refused(1, "ok");
    refused(2, "ok");
    refused(3, "ok");
    refused(4, "error");
    refused(5, "ok");
    assert!(results[6].1.contains("running"), "{:?}", results[6]);
    let scratch = root.join("meta").join("r1").join("tmp");
    assert_eq!(
        results[7],
        (
            "ok".to_owned(),
            format!("wrote {}", scratch.join("DONE").display())
        )
    );
    assert_eq!(
        std::fs::read_to_string(scratch.join("DONE")).unwrap(),
        "done\n"
    );
    let exit = background_exit(&mut rx, &mut seen).await;
    let tail = exit["output_tail"].as_str().unwrap_or_default();
    assert!(tail.contains(refusal), "the background command: {exit}");

    let mut seen = Seen::default();
    let end = run(
        &supervisor,
        &mut rx,
        assign("run-2", "r2", "read", "read the tree"),
        &mut seen,
    )
    .await;
    assert_eq!(end.reason, "completed", "{end:?}");
    let (_, shown) = &seen.results[0];
    assert!(shown.starts_with("readme\n"), "{shown}");
    for absent in [
        "half-done",
        "changed",
        "shell",
        "scout",
        "background",
        "build.out",
    ] {
        assert!(!shown.contains(absent), "{absent} in {shown}");
    }
    let told = seen.messages.join("\n");
    let scratch = root.join("meta").join("r2").join("tmp");
    assert!(
        told.contains("cannot commit, push, or change these checkouts")
            && told.contains(&scratch.display().to_string()),
        "the lead is told the tree is read-only and where to write: {told}"
    );
    assert!(
        told.contains("You start in the workspace's one checkout, `app/`")
            && told.contains("- `./`: the repository"),
        "a reader of one repository starts in its reader copy, and is told so: {told}"
    );

    let found = copies(root);
    assert_eq!(found.len(), 1, "one copy for both readers: {found:?}");
    let copy = &found[0];
    assert_eq!(git(copy, &["status", "--porcelain"]), "");
    assert_eq!(git(copy, &["rev-list", "--count", "HEAD"]), "1");
    assert_eq!(
        std::fs::read_to_string(copy.join("README.md")).unwrap(),
        "readme\n"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("ws").join("w").join("app").join("README.md")).unwrap(),
        "half-done\n"
    );
}

/// A worker root with the stub's login and its script, and the repository's URL.
async fn worker(dir: &Path) -> (PathBuf, PathBuf, String) {
    let (_source, url) = source(dir);
    let root = dir.join("worker");
    let home = root.join("homes").join("stub");
    std::fs::create_dir_all(&home).unwrap();
    let script = dir.join("script.json");
    let scratch = root.join("meta").join("r1").join("tmp");
    std::fs::write(
        &script,
        SCRIPT.replace("SCRATCH", &scratch.display().to_string()),
    )
    .unwrap();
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
    (root, script, url)
}

/// US-19.2: in containers, two read-access teams on the same revision share one read-only copy;
/// neither sees a writer's half-done edits; a write into the tree fails as a tool error by every
/// route, and the agent uses the scratch path. The workspaces are in the clone mode, the one a
/// container serves.
#[tokio::test]
async fn us_19_2_readers_share_a_read_only_copy_and_a_write_into_it_fails() {
    if !docker("us_19_2_readers_share_a_read_only_copy_and_a_write_into_it_fails").await {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (root, script, url) = worker(dir.path()).await;
    let config = SupervisorConfig::container(&root, gremlet_bin(), ContainerConfig::default())
        .with_adapter("stub", Arc::new(StubAdapter::new(stub_bin(), &script)));
    readers_cannot_write_the_shared_copy(
        config,
        &root,
        &url,
        "Read-only file system",
        v1::WorkspaceMode::Clone,
    )
    .await;
    for id in ["r1", "r2"] {
        let app = root.join("ws").join(id).join("app");
        let entries: BTreeSet<_> = std::fs::read_dir(&app)
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert!(
            entries.is_empty(),
            "the bind's mount point holds nothing: {entries:?}"
        );
    }
}

/// US-19.4: on macOS without a container, a reader runs under the OS sandbox around its
/// harness: writes into the tree by the edit tool, the shell, a commit, a build tool's child
/// process, a subagent, and a background command are refused as tool errors, the scratch path
/// stays writable, and two readers of one revision share the copy (S13).
#[tokio::test]
async fn us_19_4_a_reader_on_macos_is_confined_by_the_os_sandbox() {
    if !Seatbelt::available() {
        eprintln!(
            "SKIPPED us_19_4_a_reader_on_macos_is_confined_by_the_os_sandbox: no sandbox-exec"
        );
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (root, script, url) = worker(dir.path()).await;
    let path = std::env::var("PATH").unwrap_or_default();
    let config = SupervisorConfig::host(
        &root,
        gremlet_bin(),
        BTreeMap::from([("PATH".to_owned(), path)]),
    )
    .with_adapter("stub", Arc::new(StubAdapter::new(stub_bin(), &script)));
    readers_cannot_write_the_shared_copy(
        config,
        &root,
        &url,
        "Operation not permitted",
        v1::WorkspaceMode::Unspecified,
    )
    .await;
    let first = std::fs::read_link(root.join("ws/r1/app")).unwrap();
    assert_eq!(first, std::fs::read_link(root.join("ws/r2/app")).unwrap());
}
