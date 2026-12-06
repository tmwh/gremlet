//! The run supervisor against the stub harness, the real `gremlet mcp-shim`, and a test double
//! for the platform side of the run frames (proto/gremlet/worker/v1/run.proto). The gateway does
//! not handle run frames yet (WP-07); these tests pin down what the worker sends and expects.
//!
//! Test names carry the story and acceptance test of docs/m1-specification.md section 4 whose
//! worker side they check.

#![allow(clippy::unwrap_used)]

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use gremlet_harness::stub::StubAdapter;
use gremlet_harness::{
    AccountHome, AccountStatus, Bundle, ChildProcess, EmittedIndex, Event, HarnessAdapter,
    HarnessDescriptor, HarnessSession, ImportReport, Input, Installation, IsolationLevel,
    LoginMethod, ProcessSpec, RunCx, SessionCx, SessionLayout, WorkspaceHandle, WorkspacePaths,
    WorkspaceRuntime, WorkspaceSpec,
};
use gremlet_proto::v1::{self, platform_frame, worker_frame};
use gremlet_worker::{PlainWorktrees, Supervisor, SupervisorConfig, WorkspacePreparer as _};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt as _;
use tokio::sync::mpsc;

const WAIT: Duration = Duration::from_secs(30);

const SCRIPT: &str = r#"{
  "lead": [
    {"when": "hello", "steps": [{"do": "say", "text": "Hello from the stub"}]},
    {"when": "slow", "steps": [
      {"do": "say", "text": "one"},
      {"do": "tool", "name": "shell", "input": {"command": "sleep 1"}},
      {"do": "say", "text": "two"},
      {"do": "tool", "name": "shell", "input": {"command": "sleep 0.3"}},
      {"do": "say", "text": "three"}
    ]},
    {"when": "steer me", "steps": [
      {"do": "say", "text": "starting"},
      {"do": "tool", "name": "shell", "input": {"command": "sleep 1"}},
      {"do": "say", "text": "after: {{steers}}"}
    ]},
    {"when": "summarize", "steps": [{"do": "say", "text": "summary"}]},
    {"when": "long", "steps": [
      {"do": "say", "text": "working"},
      {"do": "tool", "name": "shell", "input": {"command": "sleep 30"}},
      {"do": "say", "text": "unreachable"}
    ]},
    {"when": "tools", "steps": [
      {"do": "tool", "name": "issue_get", "server": "gremlet", "input": {"id": "ISS-1"}},
      {"do": "tool", "name": "command_start_background", "server": "gremlet", "input": {"command": "sleep 1; echo built", "name": "build"}},
      {"do": "say", "text": "started"}
    ]},
    {"when": "keep going", "steps": [
      {"do": "tool", "name": "command_start_background", "server": "gremlet", "input": {"command": "sleep 1; echo survived", "name": "server"}},
      {"do": "tool", "name": "shell", "input": {"command": "sleep 30"}}
    ]},
    {"when": "ask platform", "steps": [
      {"do": "tool", "name": "issue_get", "server": "gremlet", "input": {"id": "ISS-2"}},
      {"do": "say", "text": "asked"}
    ]},
    {"when": "first", "steps": [
      {"do": "tool", "name": "write", "input": {"path": "notes.txt", "text": "from run one"}},
      {"do": "say", "text": "wrote"}
    ]},
    {"when": "build in place", "steps": [
      {"do": "tool", "name": "command_start_background", "server": "gremlet", "input": {"command": "echo built > built.txt", "name": "build"}},
      {"do": "say", "text": "started"}
    ]},
    {"when": "second", "steps": [
      {"do": "tool", "name": "read", "input": {"path": "notes.txt"}},
      {"do": "say", "text": "session began with: {{first_prompt}}"}
    ]},
    {"when": "into app", "steps": [
      {"do": "tool", "name": "write", "input": {"path": "app/notes.txt", "text": "from run one"}},
      {"do": "say", "text": "wrote"}
    ]},
    {"when": "from app", "steps": [
      {"do": "tool", "name": "read", "input": {"path": "app/notes.txt"}},
      {"do": "say", "text": "read"}
    ]},
    {"when": "where", "steps": [
      {"do": "subagent", "handle": "helper", "task": "Where am I?"},
      {"do": "say", "text": "lead: {{instructions}}"}
    ]},
    {"when": "ruled", "steps": [
      {"do": "tool", "name": "Bash", "input": {"command": "echo ruled"}, "ask": true},
      {"do": "tool", "name": "Write", "input": {"file_path": "../outside.txt", "content": "x"}, "ask": true},
      {"do": "say", "text": "done"}
    ]},
    {"when": "fetch", "steps": [
      {"do": "tool", "name": "web_fetch", "server": "gremlet", "input": {"url": "http://127.0.0.1:9/"}},
      {"do": "say", "text": "fetched"}
    ]},
    {"when": "read the repository", "steps": [
      {"do": "tool", "name": "repo_tree", "server": "gremlet", "input": {}},
      {"do": "tool", "name": "repo_read", "server": "gremlet", "input": {"path": "src/lib.rs", "lines": "2-3"}},
      {"do": "tool", "name": "repo_search", "server": "gremlet", "input": {"query": "needle", "path_glob": "src/**"}},
      {"do": "tool", "name": "repo_log", "server": "gremlet", "input": {"path": "src/lib.rs"}},
      {"do": "tool", "name": "repo_read", "server": "gremlet", "input": {"path": "deploy.env"}},
      {"do": "tool", "name": "repo_search", "server": "gremlet", "input": {"query": "hay", "path_glob": "many.txt"}},
      {"do": "tool", "name": "repo_read", "server": "gremlet", "input": {"repository": "acme/secret", "path": "README.md"}},
      {"do": "tool", "name": "repo_read", "server": "gremlet", "input": {"repository": "file:///elsewhere/secret.git", "path": "README.md"}},
      {"do": "tool", "name": "repo_read", "server": "gremlet", "input": {"path": "../secret/README.md"}},
      {"do": "tool", "name": "repo_tree", "server": "gremlet", "input": {"ref": "--output=/tmp/x"}},
      {"do": "tool", "name": "repo_read", "server": "gremlet", "input": {"path": "src/lib.rs", "ref": "older"}},
      {"do": "say", "text": "read it"}
    ]},
    {"when": "permission", "steps": [
      {"do": "tool", "name": "shell", "input": {"command": "echo permitted"}, "ask": true},
      {"do": "say", "text": "ran it"}
    ]}
  ],
  "subagents": [
    {"when": "Where am I?", "steps": [{"do": "say", "text": "helper: {{instructions}}"}]}
  ]
}"#;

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

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    script: PathBuf,
}

impl Fixture {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("worker");
        let script = dir.path().join("script.json");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(&script, SCRIPT).unwrap();
        let home = root.join("homes").join("stub");
        std::fs::create_dir_all(&home).unwrap();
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
        Self {
            _dir: dir,
            root,
            script,
        }
    }

    fn config(&self) -> SupervisorConfig {
        let path = std::env::var("PATH").unwrap_or_default();
        SupervisorConfig::host(
            &self.root,
            gremlet_bin(),
            BTreeMap::from([("PATH".to_owned(), path)]),
        )
        .with_adapter("stub", Arc::new(StubAdapter::new(stub_bin(), &self.script)))
    }

    fn supervisor(&self) -> Supervisor {
        Supervisor::new(self.config()).unwrap()
    }
}

fn assign(run_id: &str, workspace_id: &str, prompt: &str) -> v1::Assign {
    v1::Assign {
        run_id: run_id.into(),
        attempt: 1,
        issue_id: format!("issue-{workspace_id}"),
        adapter_contract: "1".into(),
        team: Some(v1::TeamSnapshot {
            team_id: "team".into(),
            harness: "stub".into(),
            lead: Some(v1::AgentSpec {
                handle: "lead".into(),
                model: "stub-lead".into(),
                ..Default::default()
            }),
            ..Default::default()
        }),
        workspace: Some(v1::WorkspaceSpec {
            workspace_id: workspace_id.into(),
            runtime: "host_dir".into(),
            ..Default::default()
        }),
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
            tools: vec!["issue_get".into()],
            definitions: Vec::new(),
        }),
        ..Default::default()
    }
}

fn welcome(runs: Vec<v1::RunReconcile>) -> v1::Welcome {
    v1::Welcome {
        connection_id: "test".into(),
        runs,
        ..Default::default()
    }
}

type Run = (String, u32);

/// The platform side of the run frames: it stores events with the gateway's rules (a batch seen
/// twice is recognised by sequence number), acknowledges what it stored when asked to, and keeps
/// every other frame for the test to look at.
struct Platform {
    supervisor: Supervisor,
    rx: Option<mpsc::Receiver<worker_frame::Frame>>,
    stored: HashMap<Run, Vec<v1::Event>>,
    duplicates: usize,
    frames: Vec<worker_frame::Frame>,
    auto_ack: bool,
}

impl Platform {
    fn new(supervisor: Supervisor) -> Self {
        let mut platform = Self {
            supervisor,
            rx: None,
            stored: HashMap::new(),
            duplicates: 0,
            frames: Vec::new(),
            auto_ack: true,
        };
        platform.connect(Vec::new());
        platform
    }

    fn connect(&mut self, runs: Vec<v1::RunReconcile>) {
        self.rx = Some(self.supervisor.connected(&welcome(runs)));
    }

    fn disconnect(&mut self) {
        self.supervisor.disconnected();
        self.rx = None;
    }

    /// Reconnect, telling the worker to continue every attempt it lists after what is stored.
    fn reconnect(&mut self) {
        self.disconnect();
        let runs = self
            .supervisor
            .resumes()
            .into_iter()
            .map(|r| v1::RunReconcile {
                resume_from_seq: self.events(&r.run_id).len() as u64 + 1,
                run_id: r.run_id,
                attempt: r.attempt,
                action: v1::RunReconcileAction::Continue.into(),
            })
            .collect();
        self.connect(runs);
    }

    fn events(&self, run_id: &str) -> &[v1::Event] {
        self.stored
            .get(&(run_id.to_owned(), 1))
            .map_or(&[], Vec::as_slice)
    }

    async fn send(&self, command_id: &str, frame: platform_frame::Frame) {
        assert!(self.supervisor.handle(command_id, frame).await);
    }

    async fn ack(&self, run_id: &str) {
        let ack = v1::Ack {
            runs: vec![v1::RunAck {
                run_id: run_id.into(),
                attempt: 1,
                acked_seq: self.events(run_id).len() as u64,
                manifest_version: 0,
            }],
            signal_ids: Vec::new(),
        };
        self.send("", platform_frame::Frame::Ack(ack)).await;
    }

    async fn next(&mut self, wait: Duration) -> Option<worker_frame::Frame> {
        let frame = tokio::time::timeout(wait, self.rx.as_mut()?.recv())
            .await
            .ok()??;
        match &frame {
            worker_frame::Frame::EventBatch(batch) => {
                let run = (batch.run_id.clone(), batch.attempt);
                let stored = self.stored.entry(run).or_default();
                for event in &batch.events {
                    let next = stored.len() as u64 + 1;
                    assert!(
                        event.seq <= next,
                        "a gap: got {} after {}",
                        event.seq,
                        next - 1
                    );
                    if event.seq < next {
                        self.duplicates += 1;
                    } else {
                        stored.push(event.clone());
                    }
                }
                if self.auto_ack {
                    self.ack(&batch.run_id).await;
                }
            }
            worker_frame::Frame::RunStatus(status)
                if status.phase() == v1::RunPhase::Ended && self.auto_ack =>
            {
                self.ack(&status.run_id).await;
            }
            _ => {}
        }
        self.frames.push(frame.clone());
        Some(frame)
    }

    /// Read frames until `pick` chooses one.
    async fn until<T>(&mut self, mut pick: impl FnMut(&worker_frame::Frame) -> Option<T>) -> T {
        let deadline = Instant::now() + WAIT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let Some(frame) = self.next(left).await else {
                panic!(
                    "the expected frame within {WAIT:?}; what arrived instead: {:?}",
                    self.frames
                        .iter()
                        .map(|frame| match frame {
                            worker_frame::Frame::EventBatch(batch) =>
                                format!("events {} of {}", batch.events.len(), batch.run_id),
                            worker_frame::Frame::RunStatus(status) =>
                                format!("status {:?} of {}", status.phase(), status.run_id),
                            other => format!("{other:?}"),
                        })
                        .collect::<Vec<_>>()
                );
            };
            if let Some(found) = pick(&frame) {
                return found;
            }
        }
    }

    async fn ended(&mut self, run_id: &str) -> v1::EndReport {
        self.until(|frame| match frame {
            worker_frame::Frame::RunStatus(s)
                if s.run_id == run_id && s.phase() == v1::RunPhase::Ended =>
            {
                s.end.clone()
            }
            _ => None,
        })
        .await
    }

    async fn event(
        &mut self,
        run_id: &str,
        mut pick: impl FnMut(&v1::Event, &Value) -> bool,
    ) -> v1::Event {
        let found = |stored: &[v1::Event], pick: &mut dyn FnMut(&v1::Event, &Value) -> bool| {
            stored.iter().find(|e| pick(e, &payload(e))).cloned()
        };
        if let Some(event) = found(self.events(run_id), &mut pick) {
            return event;
        }
        let deadline = Instant::now() + WAIT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            self.next(left)
                .await
                .expect("the expected event within the deadline");
            if let Some(event) = found(self.events(run_id), &mut pick) {
                return event;
            }
        }
    }

    fn statuses(&self, run_id: &str) -> Vec<v1::RunPhase> {
        self.frames
            .iter()
            .filter_map(|f| match f {
                worker_frame::Frame::RunStatus(s) if s.run_id == run_id => Some(s.phase()),
                _ => None,
            })
            .collect()
    }

    async fn acked(&mut self, command_id: &str) {
        if self.acked_commands().iter().any(|c| c == command_id) {
            return;
        }
        self.until(|f| match f {
            worker_frame::Frame::CommandAck(a) if a.command_ids.iter().any(|c| c == command_id) => {
                Some(())
            }
            _ => None,
        })
        .await;
    }

    fn acked_commands(&self) -> Vec<String> {
        self.frames
            .iter()
            .filter_map(|f| match f {
                worker_frame::Frame::CommandAck(a) => Some(a.command_ids.clone()),
                _ => None,
            })
            .flatten()
            .collect()
    }
}

fn payload(event: &v1::Event) -> Value {
    serde_json::from_slice(&event.payload_json).unwrap_or(Value::Null)
}

fn message(text: &'static str) -> impl FnMut(&v1::Event, &Value) -> bool {
    move |e, p| e.kind == "message" && p["text"].as_str().is_some_and(|t| t.contains(text))
}

async fn wait_for(mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !condition() {
        assert!(
            Instant::now() < deadline,
            "the condition did not hold in time"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn deliver(
    run_id: &str,
    mode: v1::DeliverMode,
    text: &str,
    comment_id: &str,
) -> platform_frame::Frame {
    platform_frame::Frame::Deliver(v1::Deliver {
        run_id: run_id.into(),
        attempt: 1,
        mode: mode.into(),
        text: text.into(),
        attachment_ids: Vec::new(),
        comment_id: comment_id.into(),
    })
}

/// US-13.1, worker side: what the harness emits reaches the platform as numbered events, the
/// assignment is acknowledged, and the end is reported after the last event.
#[tokio::test]
async fn us_13_1_a_run_streams_its_events_and_reports_its_end_last() {
    let fixture = Fixture::new().await;
    let mut platform = Platform::new(fixture.supervisor());
    platform
        .send(
            "cmd-1",
            platform_frame::Frame::Assign(assign("run-1", "ws-1", "hello")),
        )
        .await;
    let end = platform.ended("run-1").await;
    assert_eq!(end.reason, "completed", "{end:?}");
    assert!(!end.harness_session_id.is_empty());
    let events = platform.events("run-1");
    let seqs: Vec<u64> = events.iter().map(|e| e.seq).collect();
    assert_eq!(seqs, (1..=events.len() as u64).collect::<Vec<_>>());
    let last = events
        .iter()
        .find(|e| e.kind == "message")
        .expect("a message");
    assert_eq!(payload(last)["text"], "Hello from the stub");
    assert_eq!(payload(last)["final"], true);
    assert_eq!(last.agent_id, "lead");
    platform.acked("cmd-1").await;
    let ended_at = platform
        .frames
        .iter()
        .position(
            |f| matches!(f, worker_frame::Frame::RunStatus(s) if s.phase() == v1::RunPhase::Ended),
        )
        .unwrap();
    assert!(
        !platform.frames[ended_at..]
            .iter()
            .any(|f| matches!(f, worker_frame::Frame::EventBatch(_))),
        "no event after the end"
    );
    assert!(
        platform.statuses("run-1").contains(&v1::RunPhase::Running)
            || platform
                .statuses("run-1")
                .contains(&v1::RunPhase::Launching)
    );
    wait_for(|| platform.supervisor.resumes().is_empty()).await;
}

/// US-26.1: a worker that loses its connection mid-run keeps working and spooling; on reconnect
/// it resends from the platform's resume point, and nothing is lost or duplicated.
#[tokio::test]
async fn us_26_1_a_disconnected_worker_keeps_working_and_replays_without_loss_or_duplicates() {
    let fixture = Fixture::new().await;
    let mut platform = Platform::new(fixture.supervisor());
    platform.auto_ack = false;
    platform
        .send(
            "cmd-1",
            platform_frame::Frame::Assign(assign("run-1", "ws-1", "slow")),
        )
        .await;
    platform.event("run-1", message("one")).await;
    // The platform stored only the first event; whatever else was in flight is lost with the
    // connection.
    platform
        .stored
        .get_mut(&("run-1".to_owned(), 1))
        .unwrap()
        .truncate(1);
    platform.disconnect();
    platform.auto_ack = true;
    wait_for(|| platform.supervisor.active() == 0).await;
    assert_eq!(
        platform.supervisor.resumes().len(),
        1,
        "the ended attempt waits for the platform"
    );

    platform.reconnect();
    let end = platform.ended("run-1").await;
    assert_eq!(end.reason, "completed");
    let texts: Vec<String> = platform
        .events("run-1")
        .iter()
        .filter(|e| e.kind == "message")
        .map(|e| payload(e)["text"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(texts, ["one", "two", "three"]);
    assert_eq!(platform.duplicates, 0);
    wait_for(|| platform.supervisor.resumes().is_empty()).await;
    let spool = std::fs::read_dir(fixture.root.join("spool"))
        .unwrap()
        .count();
    assert_eq!(spool, 0, "the acknowledged attempt's spool is deleted");
}

/// US-24.1: a worker that is disconnected from the platform stops an attempt once it used the
/// allowance its assignment carried, so a budget still stops a run the platform cannot reach.
#[tokio::test]
async fn us_24_1_a_disconnected_worker_stops_a_run_at_its_budget_allowance() {
    let fixture = Fixture::new().await;
    let mut platform = Platform::new(fixture.supervisor());
    let mut assignment = assign("run-1", "ws-1", "long");
    assignment.allowance = Some(v1::Allowance {
        tokens: Some(1),
        run_seconds: None,
    });
    platform.disconnect();
    let started = std::time::Instant::now();
    platform
        .send("cmd-1", platform_frame::Frame::Assign(assignment))
        .await;
    wait_for(|| platform.supervisor.active() == 0).await;
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "the attempt stopped at its allowance, not at the end of its 30-second command"
    );

    platform.reconnect();
    platform.ended("run-1").await;
    let codes: Vec<String> = platform
        .events("run-1")
        .iter()
        .filter(|e| e.kind == "notice")
        .map(|e| payload(e)["code"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert!(
        codes.iter().any(|code| code == "budget_allowance"),
        "the transcript says why: {codes:?}"
    );
}

/// A connected worker leaves budgets to the platform: its allowance does not stop the run.
#[tokio::test]
async fn a_connected_worker_does_not_stop_a_run_at_its_allowance() {
    let fixture = Fixture::new().await;
    let mut platform = Platform::new(fixture.supervisor());
    let mut assignment = assign("run-1", "ws-1", "slow");
    assignment.allowance = Some(v1::Allowance {
        tokens: Some(1),
        run_seconds: None,
    });
    platform
        .send("cmd-1", platform_frame::Frame::Assign(assignment))
        .await;
    let end = platform.ended("run-1").await;
    assert_eq!(end.reason, "completed");
}

/// US-26.1: spooled events survive a restart of the worker; the attempt whose harness went with
/// it is reported ended, retryable, after its events.
#[test]
fn us_26_1_spooled_events_survive_a_worker_restart() {
    let first = tokio::runtime::Runtime::new().unwrap();
    let (fixture, stored) = first.block_on(async {
        let fixture = Fixture::new().await;
        let mut platform = Platform::new(fixture.supervisor());
        platform
            .send(
                "cmd-1",
                platform_frame::Frame::Assign(assign("run-1", "ws-1", "slow")),
            )
            .await;
        platform.event("run-1", message("one")).await;
        platform.disconnect();
        tokio::time::sleep(Duration::from_millis(300)).await;
        let stored = platform.events("run-1").to_vec();
        (fixture, stored)
    });
    first.shutdown_timeout(Duration::from_secs(2));

    let second = tokio::runtime::Runtime::new().unwrap();
    second.block_on(async {
        let supervisor = fixture.supervisor();
        let resumes = supervisor.resumes();
        assert_eq!(resumes.len(), 1);
        assert!(resumes[0].last_seq >= stored.len() as u64);
        let mut platform = Platform::new(supervisor);
        platform
            .stored
            .insert(("run-1".to_owned(), 1), stored.clone());
        platform.reconnect();
        let end = platform.ended("run-1").await;
        assert_eq!(
            (end.reason.as_str(), end.error_code.as_str(), end.retryable),
            ("harness_error", "worker_restarted", true)
        );
        assert_eq!(platform.events("run-1").len() as u64, resumes[0].last_seq);
        assert_eq!(platform.duplicates, 0);
        wait_for(|| platform.supervisor.resumes().is_empty()).await;
    });
}

/// US-14.1: a steer is delivered after the current step and acknowledged with its comment, and
/// the Deliver command gets its receipt.
#[tokio::test]
async fn us_14_1_a_steer_is_delivered_after_the_current_step_and_acknowledged() {
    let fixture = Fixture::new().await;
    let mut platform = Platform::new(fixture.supervisor());
    platform
        .send(
            "cmd-1",
            platform_frame::Frame::Assign(assign("run-1", "ws-1", "steer me")),
        )
        .await;
    platform
        .event("run-1", |e, p| {
            e.kind == "tool.call" && p["name"] == "shell"
        })
        .await;
    platform
        .send(
            "cmd-2",
            deliver(
                "run-1",
                v1::DeliverMode::Steer,
                "use the other branch",
                "comment-7",
            ),
        )
        .await;
    let accepted = platform
        .event("run-1", |e, _| e.kind == "steer.accepted")
        .await;
    assert_eq!(payload(&accepted)["comment_id"], "comment-7");
    let shell_result = platform
        .event("run-1", |e, _| e.kind == "tool.result")
        .await;
    assert!(
        shell_result.seq < accepted.seq,
        "the running step finished first"
    );
    platform
        .event("run-1", message("after: use the other branch"))
        .await;
    platform.acked("cmd-2").await;
    assert_eq!(platform.ended("run-1").await.reason, "completed");
}

/// US-14.1: an interrupt stops the running step within two seconds, and its text is what the
/// harness reads next.
#[tokio::test]
async fn us_14_1_an_interrupt_stops_the_step_within_two_seconds() {
    let fixture = Fixture::new().await;
    let mut platform = Platform::new(fixture.supervisor());
    platform
        .send(
            "cmd-1",
            platform_frame::Frame::Assign(assign("run-1", "ws-1", "long")),
        )
        .await;
    platform
        .event("run-1", |e, p| {
            e.kind == "tool.call" && p["name"] == "shell"
        })
        .await;
    let sent = Instant::now();
    platform
        .send(
            "cmd-2",
            deliver(
                "run-1",
                v1::DeliverMode::Interrupt,
                "stop and summarize",
                "comment-8",
            ),
        )
        .await;
    platform
        .event("run-1", |e, p| {
            e.kind == "tool.result" && p["status"] == "interrupted"
        })
        .await;
    assert!(
        sent.elapsed() < Duration::from_secs(2),
        "stopped in {:?}",
        sent.elapsed()
    );
    let input = platform
        .event("run-1", |e, p| {
            e.kind == "input" && p["source"] == "interrupt"
        })
        .await;
    assert_eq!(payload(&input)["comment_id"], "comment-8");
    platform.event("run-1", message("summary")).await;
    assert!(
        !platform
            .events("run-1")
            .iter()
            .any(|e| payload(e)["text"] == "unreachable")
    );
    assert_eq!(platform.ended("run-1").await.reason, "completed");
}

/// Platform tools go out as ToolCall with the run's identity and come back as the tool's result;
/// US-15.5, worker side: a background command outlives the run, and its exit is a Signal that is
/// sent again on every connection until the platform acknowledges it.
#[tokio::test]
async fn us_15_5_a_background_command_outlives_the_run_and_its_exit_is_a_signal() {
    let fixture = Fixture::new().await;
    let mut platform = Platform::new(fixture.supervisor());
    platform
        .send(
            "cmd-1",
            platform_frame::Frame::Assign(assign("run-1", "ws-1", "tools")),
        )
        .await;
    let call = platform
        .until(|f| match f {
            worker_frame::Frame::ToolCall(call) => Some(call.clone()),
            _ => None,
        })
        .await;
    assert_eq!(
        (call.run_id.as_str(), call.attempt, call.tool.as_str()),
        ("run-1", 1, "issue_get")
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&call.arguments_json).unwrap(),
        json!({"id": "ISS-1"})
    );
    let reply = v1::ToolResult {
        run_id: call.run_id.clone(),
        attempt: 1,
        call_id: call.call_id.clone(),
        is_error: false,
        content_json: serde_json::to_vec(&json!([{"type": "text", "text": "ISS-1 is open"}]))
            .unwrap(),
        retryable: false,
    };
    platform
        .send("", platform_frame::Frame::ToolResult(reply))
        .await;
    platform
        .event("run-1", |e, p| {
            e.kind == "tool.result" && p["output"] == "ISS-1 is open"
        })
        .await;
    let started = platform
        .event("run-1", |e, p| {
            e.kind == "tool.result" && p["output"].as_str().is_some_and(|o| o.contains("cmd_"))
        })
        .await;
    assert_eq!(payload(&started)["status"], "ok");
    let end = platform.ended("run-1").await;
    assert_eq!(end.reason, "completed");

    let signal = platform
        .until(|f| match f {
            worker_frame::Frame::Signal(s) => Some(s.clone()),
            _ => None,
        })
        .await;
    let body: Value = serde_json::from_slice(&signal.payload_json).unwrap();
    assert_eq!(
        (signal.run_id.as_str(), signal.kind.as_str()),
        ("run-1", "command_exit")
    );
    assert_eq!(body["status"], "exited");
    assert_eq!(body["exit_code"], 0);
    assert_eq!(body["name"], "build");
    assert!(body["output_tail"].as_str().unwrap().contains("built"));

    platform.reconnect();
    let again = platform
        .until(|f| match f {
            worker_frame::Frame::Signal(s) => Some(s.signal_id.clone()),
            _ => None,
        })
        .await;
    assert_eq!(
        again, signal.signal_id,
        "an unacknowledged signal is sent again"
    );
    let ack = v1::Ack {
        runs: Vec::new(),
        signal_ids: vec![signal.signal_id.clone()],
    };
    platform.send("", platform_frame::Frame::Ack(ack)).await;
    platform.reconnect();
    while let Some(frame) = platform.next(Duration::from_millis(500)).await {
        assert!(
            !matches!(frame, worker_frame::Frame::Signal(_)),
            "an acknowledged signal is not sent again"
        );
    }
}

/// MCP-10, section 9.9: for a harness without a fetch of its own, the worker lists and answers
/// `web_fetch` itself, with its address checks; for a harness with one it lists none.
#[tokio::test]
async fn us_15_7_the_worker_answers_web_fetch_only_for_a_harness_without_one() {
    let fixture = Fixture::new().await;
    let mut platform = Platform::new(fixture.supervisor());
    platform
        .send(
            "cmd-1",
            platform_frame::Frame::Assign(assign("run-1", "ws-1", "fetch")),
        )
        .await;
    platform
        .event("run-1", |e, p| {
            e.kind == "tool.result"
                && p["output"]
                    .as_str()
                    .is_some_and(|o| o.contains("127.0.0.1 is a loopback address, and web_fetch does not reach private networks"))
        })
        .await;
    assert_eq!(platform.ended("run-1").await.reason, "completed");

    let native = SupervisorConfig {
        adapters: BTreeMap::new(),
        ..fixture.config()
    }
    .with_adapter(
        "stub",
        Arc::new(StubAdapter::new(stub_bin(), &fixture.script).with_native_fetch()),
    );
    let mut platform = Platform::new(Supervisor::new(native).unwrap());
    platform
        .send(
            "cmd-2",
            platform_frame::Frame::Assign(assign("run-2", "ws-2", "fetch")),
        )
        .await;
    platform
        .event("run-2", |e, p| {
            e.kind == "tool.result"
                && p["output"]
                    .as_str()
                    .is_some_and(|o| o.contains("There is no tool web_fetch for this team."))
        })
        .await;
}

/// RUN-9: a background command runs outside the harness's process group, so killing that group
/// leaves it running to its own exit.
#[tokio::test]
async fn us_15_5_killing_the_harness_leaves_a_background_command_running() {
    let fixture = Fixture::new().await;
    let mut platform = Platform::new(fixture.supervisor());
    platform
        .send(
            "cmd-1",
            platform_frame::Frame::Assign(assign("run-1", "ws-1", "keep going")),
        )
        .await;
    platform
        .event("run-1", |e, p| {
            e.kind == "tool.call" && p["name"] == "shell"
        })
        .await;
    let cancel = v1::Cancel {
        run_id: "run-1".into(),
        attempt: 1,
        reason: v1::CancelReason::Stopped.into(),
        grace: Some(prost_types::Duration {
            seconds: 0,
            nanos: 0,
        }),
    };
    platform
        .send("cmd-2", platform_frame::Frame::Cancel(cancel))
        .await;
    let end = platform.ended("run-1").await;
    assert_eq!(end.error_code, "process_exited", "{end:?}");
    let signal = platform
        .until(|f| match f {
            worker_frame::Frame::Signal(s) => Some(s.clone()),
            _ => None,
        })
        .await;
    let body: Value = serde_json::from_slice(&signal.payload_json).unwrap();
    assert_eq!(body["status"], "exited");
    assert_eq!(body["exit_code"], 0);
    assert!(body["output_tail"].as_str().unwrap().contains("survived"));
}

/// Section 4.6: a toolset call made while the connection is down waits, is sent again with the
/// same call id after the reconnect, and its answer reaches the harness.
#[tokio::test]
async fn us_26_1_a_tool_call_waits_across_a_reconnect() {
    let fixture = Fixture::new().await;
    let mut platform = Platform::new(fixture.supervisor());
    platform
        .send(
            "cmd-1",
            platform_frame::Frame::Assign(assign("run-1", "ws-1", "ask platform")),
        )
        .await;
    let first = platform
        .until(|f| match f {
            worker_frame::Frame::ToolCall(call) => Some(call.clone()),
            _ => None,
        })
        .await;
    platform.reconnect();
    let again = platform
        .until(|f| match f {
            worker_frame::Frame::ToolCall(call) => Some(call.clone()),
            _ => None,
        })
        .await;
    assert_eq!(again.call_id, first.call_id);
    let reply = v1::ToolResult {
        run_id: "run-1".into(),
        attempt: 1,
        call_id: again.call_id,
        is_error: false,
        content_json: serde_json::to_vec(&json!([{"type": "text", "text": "ISS-2 is closed"}]))
            .unwrap(),
        retryable: false,
    };
    platform
        .send("", platform_frame::Frame::ToolResult(reply))
        .await;
    platform
        .event("run-1", |e, p| {
            e.kind == "tool.result" && p["output"] == "ISS-2 is closed"
        })
        .await;
    assert_eq!(platform.ended("run-1").await.reason, "completed");
}

fn git(dir: &Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.test")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.test")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// Architecture section 7.7 (W6): a prefetch fetches a project's repositories into the worker's
/// mirrors without making a workspace, and is acknowledged once they are fetched. One that fails
/// is not acknowledged, so the platform sends it again. A later prefetch brings the mirror up to
/// the remote's new commits, and the heartbeat reports when it was fetched.
#[tokio::test]
async fn a_prefetch_fills_the_mirror_and_is_acknowledged_once_fetched() {
    let fixture = Fixture::new().await;
    let parent = fixture.root.parent().unwrap().to_path_buf();
    let seed = parent.join("seed");
    std::fs::create_dir_all(&seed).unwrap();
    git(&seed, &["init", "--quiet", "--initial-branch=main"]);
    std::fs::write(seed.join("README.md"), "hello\n").unwrap();
    git(&seed, &["add", "README.md"]);
    git(&seed, &["commit", "--quiet", "-m", "Seed"]);
    git(
        &parent,
        &["clone", "--quiet", "--bare", "seed", "origin.git"],
    );
    let origin = parent.join("origin.git").display().to_string();
    let prefetch = |url: &str| {
        platform_frame::Frame::WorkspaceCommand(v1::WorkspaceCommand {
            workspace_id: String::new(),
            action: v1::WorkspaceAction::Prefetch.into(),
            spec: Some(v1::WorkspaceSpec {
                project_id: "prj-1".into(),
                repositories: vec![v1::RepositorySpec {
                    url: url.into(),
                    base_ref: "main".into(),
                    fetch: v1::FetchShape::Blobless.into(),
                    ..Default::default()
                }],
                ..Default::default()
            }),
            checkpoint_id: String::new(),
        })
    };
    let mut platform = Platform::new(fixture.supervisor());
    let missing = parent.join("missing.git").display().to_string();
    platform.send("cmd-1", prefetch(&missing)).await;
    platform.send("cmd-2", prefetch(&origin)).await;
    platform.acked("cmd-2").await;

    let mirrors: Vec<PathBuf> = std::fs::read_dir(fixture.root.join("repos"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(mirrors.len(), 1, "one mirror, none for the missing remote");
    let mirror = &mirrors[0];
    let seeded = git(&seed, &["rev-parse", "HEAD"]);
    assert_eq!(
        git(mirror, &["rev-parse", "refs/remotes/origin/main"]),
        seeded
    );
    assert_eq!(
        git(mirror, &["config", "remote.origin.partialclonefilter"]),
        "blob:none"
    );
    assert!(
        !fixture.root.join("ws").exists(),
        "no workspace is made by a prefetch"
    );
    let report = PlainWorktrees::new(&fixture.root)
        .report(&BTreeSet::new())
        .await;
    let holding = report
        .repositories
        .iter()
        .find(|r| r.url == origin)
        .expect("the heartbeat reports the mirror");
    assert_eq!(holding.fetch(), v1::FetchShape::Blobless);
    let first_fetch = holding.last_fetch_at.unwrap();
    assert!(holding.size_bytes > 0);

    std::fs::write(seed.join("README.md"), "hello again\n").unwrap();
    git(&seed, &["commit", "--quiet", "-am", "Second"]);
    git(&seed, &["push", "--quiet", "../origin.git", "main"]);
    platform.send("cmd-3", prefetch(&origin)).await;
    platform.acked("cmd-3").await;
    assert_eq!(
        git(mirror, &["rev-parse", "refs/remotes/origin/main"]),
        git(&seed, &["rev-parse", "HEAD"])
    );
    let report = PlainWorktrees::new(&fixture.root)
        .report(&BTreeSet::new())
        .await;
    let fetched = report.repositories[0].last_fetch_at.unwrap();
    assert!(
        (fetched.seconds, fetched.nanos) >= (first_fetch.seconds, first_fetch.nanos),
        "the second fetch is reported"
    );
    assert!(
        !platform.acked_commands().iter().any(|c| c == "cmd-1"),
        "a prefetch that failed is not acknowledged"
    );
    assert_eq!(
        std::fs::read_dir(fixture.root.join("prefetch"))
            .unwrap()
            .count(),
        0,
        "nothing is left where the clones were made"
    );
}

/// US-15.4: every run of the team on the issue resumes the same session in the same workspace, a
/// git worktree on the issue's branch; the workspace is released when the platform destroys it.
#[tokio::test]
async fn us_15_4_every_run_resumes_the_same_session_and_workspace() {
    let fixture = Fixture::new().await;
    let origin = fixture.root.parent().unwrap().join("origin.git");
    let seed = fixture.root.parent().unwrap().join("seed");
    std::fs::create_dir_all(&seed).unwrap();
    git(&seed, &["init", "--quiet", "--initial-branch=main"]);
    std::fs::write(seed.join("README.md"), "hello\n").unwrap();
    git(&seed, &["add", "README.md"]);
    git(&seed, &["commit", "--quiet", "-m", "Seed"]);
    git(
        seed.parent().unwrap(),
        &["clone", "--quiet", "--bare", "seed", "origin.git"],
    );

    let with_repo = |run_id: &str, prompt: &str, session: &str| {
        let mut assign = assign(run_id, "ws-1", prompt);
        if let Some(workspace) = assign.workspace.as_mut() {
            workspace.repositories = vec![v1::RepositorySpec {
                url: origin.display().to_string(),
                base_ref: "main".into(),
                branch: "gremlet/iss-1".into(),
                path: "app".into(),
                ..Default::default()
            }];
        }
        if let Some(reference) = assign.session.as_mut() {
            reference.harness_session_id = session.into();
        }
        assign
    };
    let mut platform = Platform::new(fixture.supervisor());
    platform
        .send(
            "cmd-1",
            platform_frame::Frame::Assign(with_repo("run-1", "first", "")),
        )
        .await;
    let first = platform.ended("run-1").await;
    assert_eq!(first.reason, "completed");
    let checkout = fixture.root.join("ws").join("ws-1").join("app");
    assert!(checkout.join("README.md").exists());
    assert_eq!(
        std::fs::read_to_string(checkout.join("notes.txt")).unwrap(),
        "from run one",
        "TMW-116: a new session in a workspace with one checkout starts in that checkout"
    );
    let wrote = platform
        .event("run-1", |e, _| e.kind == "tool.result")
        .await;
    assert_eq!(
        payload(&wrote)["changes"],
        json!([{"path": "notes.txt", "kind": "add", "diff": "from run one"}]),
        "a tool result carries the change its harness made"
    );
    let mut left: Vec<_> = std::fs::read_dir(fixture.root.join("ws").join("ws-1"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    left.sort();
    assert_eq!(left, ["app"], "nothing is left in the workspace root");
    assert_eq!(
        git(&checkout, &["rev-parse", "--abbrev-ref", "HEAD"]),
        "gremlet/iss-1"
    );

    platform
        .send(
            "cmd-bg",
            platform_frame::Frame::Assign(with_repo(
                "run-bg",
                "build in place",
                &first.harness_session_id,
            )),
        )
        .await;
    assert_eq!(platform.ended("run-bg").await.reason, "completed");
    let exited = |f: &worker_frame::Frame| matches!(f, worker_frame::Frame::Signal(s) if s.run_id == "run-bg" && s.kind == "command_exit");
    if !platform.frames.iter().any(exited) {
        platform.until(|f| exited(f).then_some(())).await;
    }
    assert_eq!(
        std::fs::read_to_string(checkout.join("built.txt")).unwrap(),
        "built\n",
        "a background command starts where its session starts"
    );
    assert!(
        !fixture
            .root
            .join("ws")
            .join("ws-1")
            .join("built.txt")
            .exists()
    );

    platform
        .send(
            "cmd-2",
            platform_frame::Frame::Assign(with_repo("run-2", "second", &first.harness_session_id)),
        )
        .await;
    let second = platform.ended("run-2").await;
    assert_eq!(second.harness_session_id, first.harness_session_id);
    platform
        .event("run-2", |e, p| {
            e.kind == "tool.result" && p["output"] == "from run one"
        })
        .await;
    platform
        .event("run-2", message("session began with: first"))
        .await;

    let destroy = v1::WorkspaceCommand {
        workspace_id: "ws-1".into(),
        action: v1::WorkspaceAction::Destroy.into(),
        spec: None,
        checkpoint_id: String::new(),
    };
    platform
        .send("cmd-3", platform_frame::Frame::WorkspaceCommand(destroy))
        .await;
    platform.acked("cmd-3").await;
    assert!(!fixture.root.join("ws").join("ws-1").exists());
    let mirror = std::fs::read_dir(fixture.root.join("repos"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert_eq!(
        git(&mirror, &["worktree", "list"]).lines().count(),
        1,
        "the worktree is pruned"
    );
}

/// TMW-116: a session that began in the workspace root before a session's start was kept resumes
/// there, even once the workspace has one checkout, so that no existing session moves.
#[tokio::test]
async fn a_session_that_began_in_the_workspace_root_stays_there() {
    let fixture = Fixture::new().await;
    let seed = fixture.root.parent().unwrap().join("seed");
    std::fs::create_dir_all(&seed).unwrap();
    git(&seed, &["init", "--quiet", "--initial-branch=main"]);
    std::fs::write(seed.join("README.md"), "hello\n").unwrap();
    git(&seed, &["add", "README.md"]);
    git(&seed, &["commit", "--quiet", "-m", "Seed"]);
    git(
        seed.parent().unwrap(),
        &["clone", "--quiet", "--bare", "seed", "origin.git"],
    );
    let origin = fixture.root.parent().unwrap().join("origin.git");

    let mut platform = Platform::new(fixture.supervisor());
    platform
        .send(
            "cmd-1",
            platform_frame::Frame::Assign(assign("run-1", "ws-1", "first")),
        )
        .await;
    let first = platform.ended("run-1").await;
    assert_eq!(first.reason, "completed");
    let root = fixture.root.join("ws").join("ws-1");
    assert!(root.join("notes.txt").exists());
    let starts = fixture.root.join("meta").join("ws-1").join("starts");
    assert_eq!(
        std::fs::read_to_string(starts.join("session-ws-1")).unwrap(),
        ""
    );
    std::fs::remove_dir_all(&starts).unwrap();

    let mut resumed = assign("run-2", "ws-1", "second");
    if let Some(workspace) = resumed.workspace.as_mut() {
        workspace.repositories = vec![v1::RepositorySpec {
            url: origin.display().to_string(),
            base_ref: "main".into(),
            path: "app".into(),
            ..Default::default()
        }];
    }
    if let Some(reference) = resumed.session.as_mut() {
        reference.harness_session_id = first.harness_session_id.clone();
    }
    platform
        .send("cmd-2", platform_frame::Frame::Assign(resumed))
        .await;
    let second = platform.ended("run-2").await;
    assert_eq!(second.harness_session_id, first.harness_session_id);
    assert!(root.join("app").join("README.md").exists());
    platform
        .event("run-2", |e, p| {
            e.kind == "tool.result" && p["output"] == "from run one"
        })
        .await;
    assert!(
        !platform.events("run-2").iter().any(|e| {
            let payload: Value = serde_json::from_slice(&e.payload_json).unwrap_or_default();
            payload["code"] == "relocated"
        }),
        "the session did not move"
    );
    assert_eq!(
        std::fs::read_to_string(starts.join("session-ws-1")).unwrap(),
        ""
    );
}

/// Section 3.8: a permission prompt goes to the platform, and its decision back to the harness;
/// the decision is recorded on the run like a rule's, with who decided and the approval.
#[tokio::test]
async fn a_permission_prompt_is_answered_by_the_platform() {
    let fixture = Fixture::new().await;
    let mut platform = Platform::new(fixture.supervisor());
    platform
        .send(
            "cmd-1",
            platform_frame::Frame::Assign(assign("run-1", "ws-1", "permission")),
        )
        .await;
    let request = platform
        .until(|f| match f {
            worker_frame::Frame::PermissionRequest(r) => Some(r.clone()),
            _ => None,
        })
        .await;
    assert_eq!(request.tool, "shell");
    let decision = v1::PermissionDecision {
        run_id: "run-1".into(),
        attempt: 1,
        request_id: request.request_id,
        allow: true,
        message: String::new(),
        decided_by: "mbr_019ad6a0c3e47b2a9f1d5e8c4b7a6d30".into(),
        rule: String::new(),
        approval_id: "apr_019ad6a0c3e47b2a9f1d5e8c4b7a6d30".into(),
    };
    platform
        .send("cmd-2", platform_frame::Frame::PermissionDecision(decision))
        .await;
    platform
        .event("run-1", |e, p| {
            e.kind == "permission.decided"
                && p["decided_by"] == "mbr_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"
                && p["approval_id"] == "apr_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"
                && p["decision"]["decision"] == "allow"
                && p.get("rule").is_none()
                && p["tool"] == "shell"
                && p["agent"] == "lead"
        })
        .await;
    platform
        .event("run-1", |e, p| {
            e.kind == "tool.result"
                && p["output"]
                    .as_str()
                    .is_some_and(|o| o.contains("permitted"))
        })
        .await;
    assert_eq!(platform.ended("run-1").await.reason, "completed");
}

/// Section 7.2: every agent of a run is told where its checkouts are, on which branch, and whether
/// the team may change them.
#[tokio::test]
async fn every_agent_is_told_where_its_checkouts_are() {
    let fixture = Fixture::new().await;
    let seed = fixture.root.parent().unwrap().join("seed");
    std::fs::create_dir_all(&seed).unwrap();
    git(&seed, &["init", "--quiet", "--initial-branch=main"]);
    std::fs::write(seed.join("README.md"), "hello\n").unwrap();
    git(&seed, &["add", "README.md"]);
    git(&seed, &["commit", "--quiet", "-m", "Seed"]);
    git(
        seed.parent().unwrap(),
        &["clone", "--quiet", "--bare", "seed", "product.git"],
    );
    let origin = seed.parent().unwrap().join("product.git");
    let mut where_am_i = assign("run-1", "ws-1", "where");
    if let Some(team) = where_am_i.team.as_mut() {
        team.repo_access = "write".into();
        team.roster = vec![v1::AgentSpec {
            handle: "helper".into(),
            model: "stub-helper".into(),
            instructions: "Help.".into(),
            ..Default::default()
        }];
    }
    if let Some(workspace) = where_am_i.workspace.as_mut() {
        workspace.repositories = vec![v1::RepositorySpec {
            url: origin.display().to_string(),
            base_ref: "main".into(),
            ..Default::default()
        }];
    }
    let mut platform = Platform::new(fixture.supervisor());
    platform
        .send("cmd-1", platform_frame::Frame::Assign(where_am_i))
        .await;
    assert_eq!(platform.ended("run-1").await.reason, "completed");
    let line =
        "- `./`: the repository product, on the branch `gremlet/ws-1`; this team may commit to it.";
    for speaker in ["lead: ", "helper: Help.\n\n# Workspace"] {
        assert!(
            platform.events("run-1").iter().any(|e| {
                let payload: Value = serde_json::from_slice(&e.payload_json).unwrap_or_default();
                e.kind == "message"
                    && payload["text"]
                        .as_str()
                        .is_some_and(|text| text.starts_with(speaker) && text.contains(line))
            }),
            "{speaker}"
        );
    }
}

/// Section 3.8: the worker's rules answer the prompts they cover without asking the platform, and
/// each answer is recorded on the run with the rule that gave it.
#[tokio::test]
async fn the_workers_rules_answer_a_prompt_and_record_the_rule() {
    let fixture = Fixture::new().await;
    let config = fixture.config().with_adapter(
        "claude-code",
        Arc::new(StubAdapter::new(stub_bin(), &fixture.script)),
    );
    let mut platform = Platform::new(Supervisor::new(config).unwrap());
    let mut ruled = assign("run-1", "ws-1", "ruled");
    if let Some(team) = ruled.team.as_mut() {
        team.harness = "claude-code".into();
    }
    ruled.accounts[0].harness = "claude-code".into();
    ruled.accounts[0].provider = "stub".into();
    platform
        .send("cmd-1", platform_frame::Frame::Assign(ruled))
        .await;
    platform
        .event("run-1", |e, p| {
            e.kind == "permission.decided"
                && p["decided_by"] == "rule"
                && p["rule"] == "shell_on_personal_worker"
                && p["decision"]["decision"] == "allow"
                && p["tool"] == "Bash"
                && p["agent"] == "lead"
                && p["target"] == json!({"command": "echo ruled"})
        })
        .await;
    platform
        .event("run-1", |e, p| {
            e.kind == "permission.decided"
                && p["decided_by"] == "rule"
                && p["rule"] == "outside_workspace"
                && p["decision"]["decision"] == "deny"
                && p["target"] == json!({"paths": ["../outside.txt"]})
        })
        .await;
    assert_eq!(platform.ended("run-1").await.reason, "completed");
    assert!(
        !platform
            .frames
            .iter()
            .any(|f| matches!(f, worker_frame::Frame::PermissionRequest(_))),
        "no prompt reached the platform"
    );
}

/// Cancel stops the harness within its grace period, and the attempt reports its end.
#[tokio::test]
async fn a_cancelled_attempt_stops_and_reports_its_end() {
    let fixture = Fixture::new().await;
    let mut platform = Platform::new(fixture.supervisor());
    platform
        .send(
            "cmd-1",
            platform_frame::Frame::Assign(assign("run-1", "ws-1", "long")),
        )
        .await;
    platform
        .event("run-1", |e, p| {
            e.kind == "tool.call" && p["name"] == "shell"
        })
        .await;
    let sent = Instant::now();
    let cancel = v1::Cancel {
        run_id: "run-1".into(),
        attempt: 1,
        reason: v1::CancelReason::Stopped.into(),
        grace: Some(prost_types::Duration {
            seconds: 1,
            nanos: 0,
        }),
    };
    platform
        .send("cmd-2", platform_frame::Frame::Cancel(cancel))
        .await;
    let end = platform.ended("run-1").await;
    assert!(
        sent.elapsed() < Duration::from_secs(5),
        "ended in {:?}",
        sent.elapsed()
    );
    assert_ne!(end.reason, "completed");
}

/// Section 4.6: an attempt the platform fenced is stopped and forgotten without a report; its
/// workspace stays.
#[tokio::test]
async fn a_fenced_attempt_is_stopped_and_forgotten() {
    let fixture = Fixture::new().await;
    let mut platform = Platform::new(fixture.supervisor());
    platform
        .send(
            "cmd-1",
            platform_frame::Frame::Assign(assign("run-1", "ws-1", "long")),
        )
        .await;
    platform
        .event("run-1", |e, p| {
            e.kind == "tool.call" && p["name"] == "shell"
        })
        .await;
    platform.disconnect();
    platform.connect(vec![v1::RunReconcile {
        run_id: "run-1".into(),
        attempt: 1,
        action: v1::RunReconcileAction::Fenced.into(),
        resume_from_seq: 0,
    }]);
    wait_for(|| platform.supervisor.resumes().is_empty()).await;
    assert!(!platform.statuses("run-1").contains(&v1::RunPhase::Ended));
    assert!(fixture.root.join("ws").join("ws-1").exists());
}

/// G6 (AGT-19): an attempt the platform fenced while the worker was cut off still sends what it
/// spent, its usage events and nothing else, before the worker forgets it.
#[tokio::test]
async fn a_fenced_attempt_still_sends_its_usage_and_nothing_else() {
    let fixture = Fixture::new().await;
    let mut platform = Platform::new(fixture.supervisor());
    platform.disconnect();
    platform
        .send(
            "cmd-1",
            platform_frame::Frame::Assign(assign("run-1", "ws-1", "slow")),
        )
        .await;
    wait_for(|| platform.supervisor.active() == 0).await;
    platform.connect(vec![v1::RunReconcile {
        run_id: "run-1".into(),
        attempt: 1,
        action: v1::RunReconcileAction::Fenced.into(),
        resume_from_seq: 0,
    }]);
    let mut rx = platform.rx.take().unwrap();
    let batch = loop {
        let frame = tokio::time::timeout(Duration::from_secs(10), rx.recv())
            .await
            .expect("the usage arrives")
            .expect("the link is open");
        match frame {
            worker_frame::Frame::EventBatch(batch) => break batch,
            worker_frame::Frame::RunStatus(status) => {
                assert_ne!(status.phase(), v1::RunPhase::Ended, "no end is reported");
            }
            _ => {}
        }
    };
    assert_eq!((batch.run_id.as_str(), batch.attempt), ("run-1", 1));
    assert!(!batch.events.is_empty());
    assert!(
        batch.events.iter().all(|event| event.kind == "usage"),
        "only usage: {:?}",
        batch
            .events
            .iter()
            .map(|event| &event.kind)
            .collect::<Vec<_>>()
    );
    wait_for(|| platform.supervisor.resumes().is_empty()).await;
}

/// Commands are applied once (section 4.5), and a worker that is paused or lacks the harness
/// rejects an assignment instead of taking it.
#[tokio::test]
async fn assignments_are_applied_once_and_rejected_when_they_cannot_run() {
    let fixture = Fixture::new().await;
    let mut platform = Platform::new(fixture.supervisor());
    let first = assign("run-1", "ws-1", "hello");
    platform
        .send("cmd-1", platform_frame::Frame::Assign(first.clone()))
        .await;
    platform
        .send("cmd-1", platform_frame::Frame::Assign(first))
        .await;
    platform.ended("run-1").await;
    let preparing = platform
        .frames
        .iter()
        .filter(|f| matches!(f, worker_frame::Frame::RunStatus(s) if s.run_id == "run-1" && s.phase() == v1::RunPhase::Ended))
        .count();
    assert_eq!(preparing, 1);
    platform.acked("cmd-1").await;
    while platform
        .acked_commands()
        .iter()
        .filter(|c| *c == "cmd-1")
        .count()
        < 2
    {
        platform.next(WAIT).await.expect("the second receipt");
    }

    let mut other = assign("run-2", "ws-2", "hello");
    if let Some(team) = other.team.as_mut() {
        team.harness = "nonesuch".into();
    }
    platform
        .send("cmd-2", platform_frame::Frame::Assign(other))
        .await;
    let reason = platform
        .until(|f| match f {
            worker_frame::Frame::RunStatus(s)
                if s.run_id == "run-2" && s.phase() == v1::RunPhase::Rejected =>
            {
                Some(s.reason.clone())
            }
            _ => None,
        })
        .await;
    assert!(reason.contains("nonesuch"), "{reason}");

    platform.supervisor.set_accepting(false);
    platform
        .send(
            "cmd-3",
            platform_frame::Frame::Assign(assign("run-3", "ws-3", "hello")),
        )
        .await;
    platform
        .until(|f| match f {
            worker_frame::Frame::RunStatus(s)
                if s.run_id == "run-3" && s.phase() == v1::RunPhase::Rejected =>
            {
                Some(())
            }
            _ => None,
        })
        .await;
}

/// US-08.4, worker side: with a limit of one workspace for the project and that workspace
/// running, a second issue's assignment is refused with a named blocked reason and the running
/// workspace is left alone.
#[tokio::test]
async fn us_08_4_a_project_at_its_limit_refuses_with_a_named_cause() {
    let fixture = Fixture::new().await;
    let mut platform = Platform::new(fixture.supervisor());
    let limited = |run_id: &str, workspace_id: &str, prompt: &str| {
        let mut assign = assign(run_id, workspace_id, prompt);
        if let Some(workspace) = assign.workspace.as_mut() {
            workspace.project_id = "prj-1".into();
            workspace.policy = Some(v1::WorkspacePolicy {
                max_workspaces: 1,
                ..Default::default()
            });
        }
        assign
    };
    platform
        .send(
            "cmd-1",
            platform_frame::Frame::Assign(limited("run-1", "ws-1", "long")),
        )
        .await;
    platform
        .event("run-1", |e, p| {
            e.kind == "tool.call" && p["name"] == "shell"
        })
        .await;
    platform
        .send(
            "cmd-2",
            platform_frame::Frame::Assign(limited("run-2", "ws-2", "hello")),
        )
        .await;
    let refused = platform
        .until(|f| match f {
            worker_frame::Frame::RunStatus(s)
                if s.run_id == "run-2" && s.phase() == v1::RunPhase::Rejected =>
            {
                Some(s.clone())
            }
            _ => None,
        })
        .await;
    assert_eq!(refused.blocked_reason(), v1::BlockedReason::WorkspaceLimit);
    assert!(
        refused.reason.contains("workspace_limit"),
        "{}",
        refused.reason
    );
    assert!(fixture.root.join("ws").join("ws-1").exists());
    assert!(!fixture.root.join("ws").join("ws-2").exists());
    platform
        .send(
            "cmd-3",
            platform_frame::Frame::Cancel(v1::Cancel {
                run_id: "run-1".into(),
                attempt: 1,
                ..Default::default()
            }),
        )
        .await;
    platform.ended("run-1").await;
}

/// W4, existing mode, through a whole run: the team works in a member's own checkout on the
/// issue's branch, and once the run ends the member's branch, ignored files, and stash are as
/// they were. A later assignment while the member has an uncommitted change is refused with a
/// named cause and the change survives; once the member is done, the issue's work comes back.
#[tokio::test]
async fn a_members_existing_checkout_survives_a_full_run_and_a_refused_run() {
    let fixture = Fixture::new().await;
    let base = fixture.root.parent().unwrap();
    let seed = base.join("seed");
    std::fs::create_dir_all(&seed).unwrap();
    git(&seed, &["init", "--quiet", "--initial-branch=main"]);
    std::fs::write(seed.join("README.md"), "hello\n").unwrap();
    std::fs::write(seed.join(".gitignore"), ".env\n").unwrap();
    git(&seed, &["add", "--all"]);
    git(&seed, &["commit", "--quiet", "-m", "Seed"]);
    git(base, &["clone", "--quiet", "--bare", "seed", "origin.git"]);
    let origin = base.join("origin.git").display().to_string();
    git(base, &["clone", "--quiet", &origin, "member"]);
    let member = std::fs::canonicalize(base.join("member")).unwrap();
    git(&member, &["switch", "--quiet", "-c", "feature"]);
    std::fs::write(member.join(".env"), "TOKEN=local\n").unwrap();
    std::fs::write(member.join("README.md"), "stashed\n").unwrap();
    git(&member, &["stash", "--quiet"]);
    gremlet_worker::register_checkout(&fixture.root, &member, Some(&origin))
        .await
        .unwrap();

    let in_member = |run_id: &str, prompt: &str| {
        let mut assign = assign(run_id, "ws-1", prompt);
        if let Some(workspace) = assign.workspace.as_mut() {
            workspace.project_id = "prj-1".into();
            workspace.policy = Some(v1::WorkspacePolicy {
                mode: v1::WorkspaceMode::Existing.into(),
                ..Default::default()
            });
            workspace.repositories = vec![v1::RepositorySpec {
                url: origin.clone(),
                base_ref: "main".into(),
                branch: "gremlet/iss-1".into(),
                path: "app".into(),
                ..Default::default()
            }];
        }
        assign
    };
    let on_feature = || git(&member, &["branch", "--show-current"]) == "feature";
    let mut platform = Platform::new(fixture.supervisor());
    platform
        .send(
            "cmd-1",
            platform_frame::Frame::Assign(in_member("run-1", "into app")),
        )
        .await;
    assert_eq!(platform.ended("run-1").await.reason, "completed");
    wait_for(on_feature).await;
    assert!(!member.join("notes.txt").exists());
    assert_eq!(
        std::fs::read_to_string(member.join(".env")).unwrap(),
        "TOKEN=local\n"
    );
    assert_eq!(git(&member, &["stash", "list"]).lines().count(), 1);
    assert_eq!(git(&member, &["status", "--porcelain"]), "");
    assert_eq!(
        std::fs::read_to_string(member.join("README.md")).unwrap(),
        "hello\n"
    );

    std::fs::write(member.join("README.md"), "the member's own edit\n").unwrap();
    platform
        .send(
            "cmd-2",
            platform_frame::Frame::Assign(in_member("run-2", "from app")),
        )
        .await;
    let refused = platform
        .until(|f| match f {
            worker_frame::Frame::RunStatus(s)
                if s.run_id == "run-2" && s.phase() == v1::RunPhase::Rejected =>
            {
                Some(s.clone())
            }
            _ => None,
        })
        .await;
    assert_eq!(refused.blocked_reason(), v1::BlockedReason::CheckoutDirty);
    assert!(on_feature());
    assert_eq!(
        std::fs::read_to_string(member.join("README.md")).unwrap(),
        "the member's own edit\n"
    );

    git(&member, &["checkout", "--quiet", "--", "README.md"]);
    let mut retry = in_member("run-3", "from app");
    retry.attempt = 1;
    platform
        .send("cmd-3", platform_frame::Frame::Assign(retry))
        .await;
    assert_eq!(platform.ended("run-3").await.reason, "completed");
    platform
        .event("run-3", |e, p| {
            e.kind == "tool.result" && p["output"] == "from run one"
        })
        .await;
    wait_for(on_feature).await;
    assert_eq!(git(&member, &["status", "--porcelain"]), "");
    assert_eq!(
        std::fs::read_to_string(member.join(".env")).unwrap(),
        "TOKEN=local\n"
    );
}

/// A run that resumes the team's session backfills only what its own stream missed: the items of
/// the session's earlier runs are in the index the backfill skips.
#[tokio::test]
async fn a_resumed_session_backfills_only_what_its_stream_missed() {
    let fixture = Fixture::new().await;
    let mut platform = Platform::new(fixture.supervisor());
    platform
        .send(
            "cmd-1",
            platform_frame::Frame::Assign(assign("run-1", "ws-1", "first")),
        )
        .await;
    let first = platform.ended("run-1").await;
    let mut resumed = assign("run-2", "ws-1", "second");
    if let Some(reference) = resumed.session.as_mut() {
        reference.harness_session_id = first.harness_session_id.clone();
    }
    platform
        .send("cmd-2", platform_frame::Frame::Assign(resumed))
        .await;
    platform.ended("run-2").await;
    let earlier: BTreeSet<&str> = platform
        .events("run-1")
        .iter()
        .map(|event| event.item_id.as_str())
        .filter(|item| !item.is_empty())
        .collect();
    assert!(!earlier.is_empty(), "the first run carried items");
    let repeated: Vec<&v1::Event> = platform
        .events("run-2")
        .iter()
        .filter(|event| earlier.contains(event.item_id.as_str()))
        .collect();
    assert!(
        repeated.is_empty(),
        "the second run repeated the first run's items: {repeated:?}"
    );
}

/// The host runtime reporting itself as a container runtime: what the worker decides before an
/// attempt depends only on the isolation its runtime reports.
struct Contained(Arc<dyn WorkspaceRuntime>);

#[async_trait]
impl WorkspaceRuntime for Contained {
    async fn ensure(&self, spec: &WorkspaceSpec) -> gremlet_harness::Result<WorkspaceHandle> {
        self.0.ensure(spec).await
    }

    async fn spawn(
        &self,
        ws: &WorkspaceHandle,
        cmd: ProcessSpec,
    ) -> gremlet_harness::Result<Box<dyn ChildProcess>> {
        self.0.spawn(ws, cmd).await
    }

    fn paths(&self, ws: &WorkspaceHandle) -> WorkspacePaths {
        self.0.paths(ws)
    }

    async fn suspend(&self, ws: &WorkspaceHandle) -> gremlet_harness::Result<()> {
        self.0.suspend(ws).await
    }

    async fn destroy(&self, ws: &WorkspaceHandle) -> gremlet_harness::Result<()> {
        self.0.destroy(ws).await
    }

    fn isolation(&self) -> IsolationLevel {
        IsolationLevel::Container
    }
}

/// The stub, with a login that cannot serve a run in a container, as oh-my-pi's.
struct NoLoginInContainer(StubAdapter);

#[async_trait]
impl HarnessAdapter for NoLoginInContainer {
    fn descriptor(&self) -> HarnessDescriptor {
        self.0.descriptor()
    }

    async fn probe(&self, rt: &dyn WorkspaceRuntime) -> gremlet_harness::Result<Installation> {
        self.0.probe(rt).await
    }

    fn login_in_container(&self) -> bool {
        false
    }

    fn login_home(&self, worker_root: &Path) -> gremlet_harness::Result<PathBuf> {
        self.0.login_home(worker_root)
    }

    async fn account_status(&self, home: &AccountHome) -> gremlet_harness::Result<AccountStatus> {
        self.0.account_status(home).await
    }

    fn login_command(&self, home: &AccountHome, method: LoginMethod) -> ProcessSpec {
        self.0.login_command(home, method)
    }

    fn session_layout(&self, cx: &SessionCx) -> gremlet_harness::Result<SessionLayout> {
        self.0.session_layout(cx)
    }

    async fn import_session(
        &self,
        cx: &SessionCx,
        bundle: &Bundle,
    ) -> gremlet_harness::Result<ImportReport> {
        self.0.import_session(cx, bundle).await
    }

    async fn start(
        &self,
        cx: &RunCx,
        input: Input,
    ) -> gremlet_harness::Result<Box<dyn HarnessSession>> {
        self.0.start(cx, input).await
    }

    async fn backfill(
        &self,
        cx: &SessionCx,
        emitted: &EmittedIndex,
    ) -> gremlet_harness::Result<Vec<Event>> {
        self.0.backfill(cx, emitted).await
    }
}

/// Section 7.3, worker side: a worker in containers refuses a run that would use the worker's
/// own login of a harness whose login cannot serve a container (oh-my-pi's), with
/// `container_login_unsupported` and before anything is prepared; the same run on the
/// organization's key starts and completes.
#[tokio::test]
async fn a_worker_in_containers_refuses_a_login_that_cannot_serve_it_and_runs_on_the_key() {
    let fixture = Fixture::new().await;
    let mut config = fixture.config().with_adapter(
        "stub",
        Arc::new(NoLoginInContainer(StubAdapter::new(
            stub_bin(),
            &fixture.script,
        ))),
    );
    config.runtime = Arc::new(Contained(config.runtime.clone()));
    let mut platform = Platform::new(Supervisor::new(config).unwrap());
    assert!(platform.supervisor.runs_in_containers());
    platform
        .send(
            "cmd-1",
            platform_frame::Frame::Assign(assign("run-1", "ws-1", "hello")),
        )
        .await;
    let refused = platform
        .until(|f| match f {
            worker_frame::Frame::RunStatus(s)
                if s.run_id == "run-1" && s.phase() == v1::RunPhase::Rejected =>
            {
                Some(s.clone())
            }
            _ => None,
        })
        .await;
    assert_eq!(
        refused.blocked_reason(),
        v1::BlockedReason::ContainerLoginUnsupported,
        "{refused:?}"
    );
    assert!(
        refused.reason.contains("add an organization key"),
        "the refusal says what to do: {refused:?}"
    );
    assert!(
        !fixture.root.join("ws").join("ws-1").exists(),
        "nothing was prepared"
    );

    let mut keyed = assign("run-2", "ws-2", "hello");
    keyed.accounts = vec![v1::AccountChoice {
        account_id: "key".into(),
        harness: "stub".into(),
        kind: "api_key".into(),
        provider: "stub".into(),
        api_key: "STUB-KEY".into(),
    }];
    platform
        .send("cmd-2", platform_frame::Frame::Assign(keyed))
        .await;
    assert_eq!(platform.ended("run-2").await.reason, "completed");
}

/// Section 7.2, worker side: once a Welcome says the worker is shared, a worker that runs
/// attempts on the host refuses them with `host_runtime_shared`, and remembers it across a
/// restart; a later Welcome that says personal clears what it remembered.
#[test]
fn a_shared_worker_refuses_host_runs_until_a_welcome_says_personal() {
    let first = tokio::runtime::Runtime::new().unwrap();
    let fixture = first.block_on(async {
        let fixture = Fixture::new().await;
        let mut platform = Platform::new(fixture.supervisor());
        assert!(
            !platform.supervisor.shared(),
            "personal until a Welcome says shared"
        );
        assert!(!platform.supervisor.runs_in_containers());
        platform.rx = Some(platform.supervisor.connected(&v1::Welcome {
            connection_id: "shared".into(),
            shared: true,
            ..Default::default()
        }));
        assert!(platform.supervisor.shared());
        platform
            .send(
                "cmd-1",
                platform_frame::Frame::Assign(assign("run-1", "ws-1", "hello")),
            )
            .await;
        let refused = platform
            .until(|f| match f {
                worker_frame::Frame::RunStatus(s)
                    if s.run_id == "run-1" && s.phase() == v1::RunPhase::Rejected =>
                {
                    Some(s.clone())
                }
                _ => None,
            })
            .await;
        assert_eq!(
            refused.blocked_reason(),
            v1::BlockedReason::HostRuntimeShared,
            "{refused:?}"
        );
        assert!(
            !fixture.root.join("ws").join("ws-1").exists(),
            "nothing was prepared on the host"
        );
        fixture
    });
    first.shutdown_timeout(Duration::from_secs(2));

    let second = tokio::runtime::Runtime::new().unwrap();
    second.block_on(async {
        let supervisor = fixture.supervisor();
        assert!(supervisor.shared(), "remembered across a restart");
        let mut platform = Platform::new(supervisor);
        assert!(
            !platform.supervisor.shared(),
            "a Welcome that says personal clears it"
        );
        platform
            .send(
                "cmd-2",
                platform_frame::Frame::Assign(assign("run-2", "ws-2", "hello")),
            )
            .await;
        assert_eq!(platform.ended("run-2").await.reason, "completed");
    });
    let third = tokio::runtime::Runtime::new().unwrap();
    third.block_on(async {
        assert!(
            !fixture.supervisor().shared(),
            "and the cleared value is remembered"
        );
    });
}

/// Section 4.5: a supervisor starting on a root whose spool is being cleaned up by the process
/// that ran before it does not refuse to start. A restart asks what the last process left while
/// that process's own cleanup is still running, so an attempt directory can be gone by the time
/// it is opened; that attempt has nothing left to recover, and the others do.
#[test]
fn a_restart_tolerates_an_attempt_whose_spool_is_cleaned_up_under_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("worker");
    let spool = root.join("spool");
    std::fs::create_dir_all(&spool).unwrap();
    let record = serde_json::to_vec(&serde_json::json!({ "run_id": "run-9", "attempt": 1,
        "issue_id": "issue-9", "workspace_id": "ws-9", "phase": "running", "end": null }))
    .unwrap();
    let stopping = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let cleaner = {
        let spool = spool.clone();
        let record = record.clone();
        let stopping = stopping.clone();
        std::thread::spawn(move || {
            while !stopping.load(std::sync::atomic::Ordering::Relaxed) {
                let dir = spool.join("run-9.1");
                if std::fs::create_dir_all(&dir).is_ok()
                    && std::fs::write(dir.join("attempt.json"), &record).is_ok()
                {
                    std::fs::remove_dir_all(&dir).ok();
                }
                let other = spool.join("run-8.1");
                if std::fs::create_dir_all(&other).is_ok() {
                    std::fs::write(other.join("attempt.json"), &record).ok();
                }
            }
        })
    };
    for _ in 0..200 {
        let config = SupervisorConfig::host(&root, gremlet_bin(), BTreeMap::new());
        let supervisor = Supervisor::new(config).expect("a supervisor that starts");
        drop(supervisor);
    }
    stopping.store(true, std::sync::atomic::Ordering::Relaxed);
    cleaner.join().unwrap();
}

/// WP-19, sections 9.8 and 20.8: a team without a checkout reads its project's repository
/// through the worker's repository tools, answered from a blobless mirror outside every
/// workspace. A read and a search fetch the blobs they need; each result names the repository
/// as its provenance, is cut with a reason at its bound, and has the attempt's secrets
/// scrubbed. A repository the assignment does not list is refused whatever its spelling, and so
/// are a path out of the repository and a ref git would read as an option. An assignment that
/// lists no repository has no repository tools.
#[tokio::test]
async fn wp_19_a_team_without_a_checkout_reads_only_the_listed_repository_from_the_mirror() {
    let fixture = Fixture::new().await;
    let parent = fixture.root.parent().unwrap().to_path_buf();
    let seed = parent.join("seed");
    std::fs::create_dir_all(seed.join("src")).unwrap();
    git(&seed, &["init", "--quiet", "--initial-branch=main"]);
    std::fs::write(
        seed.join("src/lib.rs"),
        "fn one() {}\n// a needle here\nfn three() {}\n",
    )
    .unwrap();
    git(&seed, &["add", "."]);
    git(&seed, &["commit", "--quiet", "-m", "First"]);
    git(&seed, &["branch", "older"]);
    std::fs::write(
        seed.join("src/lib.rs"),
        "fn one() {}\n// a needle here\nfn three() {}\nfn four() {}\n",
    )
    .unwrap();
    std::fs::write(seed.join("deploy.env"), "TOKEN=s3cr3t-value-0042\n").unwrap();
    std::fs::write(seed.join("many.txt"), "hay\n".repeat(300)).unwrap();
    git(&seed, &["add", "."]);
    git(&seed, &["commit", "--quiet", "-m", "Second"]);
    git(
        &parent,
        &["clone", "--quiet", "--bare", "seed", "origin.git"],
    );
    let origin = parent.join("origin.git");
    git(&origin, &["config", "uploadpack.allowFilter", "true"]);
    git(
        &origin,
        &["config", "uploadpack.allowAnySHA1InWant", "true"],
    );
    let url = format!("file://{}", origin.display());

    let mut reading = assign("run-1", "ws-1", "read the repository");
    reading.readable_repositories = vec![v1::RepositorySpec {
        repository_id: "repo-1".into(),
        name: "acme/app".into(),
        url: url.clone(),
        base_ref: "main".into(),
        fetch: v1::FetchShape::Blobless.into(),
        ..Default::default()
    }];
    reading.environment =
        HashMap::from([("DEPLOY_TOKEN".to_owned(), "s3cr3t-value-0042".to_owned())]);
    let mut platform = Platform::new(fixture.supervisor());
    platform
        .send("cmd-1", platform_frame::Frame::Assign(reading))
        .await;
    assert_eq!(platform.ended("run-1").await.reason, "completed");
    let outputs: Vec<String> = platform
        .events("run-1")
        .iter()
        .filter(|e| e.kind == "tool.result")
        .map(|e| payload(e)["output"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(outputs.len(), 11, "{outputs:#?}");
    let result = |n: usize| -> Value {
        serde_json::from_str(&outputs[n]).unwrap_or_else(|_| panic!("call {n}: {}", outputs[n]))
    };
    let head = git(&seed, &["rev-parse", "HEAD"]);

    let tree = result(0);
    assert_eq!(tree["repository"], "acme/app");
    assert_eq!(tree["ref"], "main");
    assert_eq!(tree["commit"], head);
    assert_eq!(tree["provenance"], "repository");
    assert_eq!(tree["truncated"], false);
    let entries: Vec<(String, String)> = tree["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["path"].as_str().unwrap().to_owned(),
                e["type"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert!(
        entries.contains(&("src".to_owned(), "dir".to_owned())),
        "{entries:?}"
    );
    assert!(
        entries.contains(&("many.txt".to_owned(), "file".to_owned())),
        "{entries:?}"
    );

    let read = result(1);
    assert_eq!(read["text"], "// a needle here\nfn three() {}\n");
    assert_eq!(
        (read["start_line"].clone(), read["end_line"].clone()),
        (json!(2), json!(3))
    );
    assert_eq!(read["provenance"], "repository");

    let search = result(2);
    assert_eq!(
        search["matches"],
        json!([{"path": "src/lib.rs", "line": 2, "text": "// a needle here"}])
    );
    assert_eq!(search["truncated"], false);

    let log = result(3);
    let subjects: Vec<&str> = log["commits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["subject"].as_str().unwrap())
        .collect();
    assert_eq!(subjects, ["Second", "First"]);

    let scrubbed = result(4);
    assert_eq!(scrubbed["text"], "TOKEN=[secret DEPLOY_TOKEN]\n");
    assert!(!outputs[4].contains("s3cr3t-value-0042"));

    let cut = result(5);
    assert_eq!(cut["matches"].as_array().unwrap().len(), 200);
    assert_eq!(cut["truncated"], true);
    assert_eq!(cut["truncated_by"], "matches");

    for n in [6, 7] {
        assert!(
            outputs[n].contains("is not a repository this team may read. It may read acme/app."),
            "{}",
            outputs[n]
        );
    }
    assert!(
        outputs[8].contains("is not a path from the repository's root"),
        "{}",
        outputs[8]
    );
    assert!(
        outputs[9].contains("is not a branch or commit name"),
        "{}",
        outputs[9]
    );
    let older = result(10);
    assert_eq!(older["ref"], "older");
    assert_eq!(
        older["text"],
        "fn one() {}\n// a needle here\nfn three() {}\n"
    );

    let mirrors: Vec<PathBuf> = std::fs::read_dir(fixture.root.join("repos"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(mirrors.len(), 1, "one mirror, outside every workspace");
    assert_eq!(
        git(&mirrors[0], &["config", "remote.origin.partialclonefilter"]),
        "blob:none"
    );
    let workspace = fixture.root.join("ws").join("ws-1");
    assert!(
        !workspace.join(".git").exists() && !workspace.join("src").exists(),
        "the workspace holds no checkout"
    );

    let mut checkout = assign("run-2", "ws-2", "read the repository");
    checkout.readable_repositories = Vec::new();
    platform
        .send("cmd-2", platform_frame::Frame::Assign(checkout))
        .await;
    platform
        .event("run-2", |e, p| {
            e.kind == "tool.result"
                && p["output"]
                    .as_str()
                    .is_some_and(|o| o.contains("There is no tool repo_tree for this team."))
        })
        .await;
}
