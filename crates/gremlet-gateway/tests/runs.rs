//! Run frames end to end: the orchestrator places runs through the run service's channel, a
//! gateway over Postgres serves the run frames, and the real worker with its supervisor drives
//! the stub harness. Raw WebSocket clients cover what
//! the worker never does on purpose: send a batch twice or skip sequence numbers.
//!
//! Test names carry the story and acceptance test of docs/m1-specification.md section 4 whose
//! platform side they check.

#![allow(clippy::unwrap_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use ed25519_dalek::{Signer as _, SigningKey};
use futures_util::{SinkExt as _, StreamExt as _};
use prost::Message as _;
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt as _;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_util::sync::CancellationToken;

use gremlet_core::context::LEAD;
use gremlet_core::id::{IssueId, RunId, TeamId, WorkerId};
use gremlet_core::model::{Via, WaitKind};
use gremlet_gateway::{Gateway, GatewayConfig};
use gremlet_harness::HarnessAdapter;
use gremlet_harness::stub::StubAdapter;
use gremlet_ops::runs::{CancelReason, EndReport, ReportedPhase, StatusReport};
use gremlet_ops::testing::{TestOrganization, TestPlatform};
use gremlet_ops::{
    AnyOnlineWorker, Keyring, Placement, PlacementRequest, Platform, Registry, WaitSpec,
    WorkerChooser,
};
use gremlet_proto::v1::{
    self, CloseCode, EnrollRequest, Hello, PlatformFrame, TokenRequest, WorkerFrame,
    platform_frame, worker_frame,
};
use gremlet_proto::{PROTOCOL_VERSION, auth_message, paths};
use gremlet_worker::{
    Accounts, Api, ApiRemote, ContainerConfig, KeyStore, RunOptions, StateDir, Supervisor,
    SupervisorConfig, Worker, enroll, pair,
};

#[path = "runs/w7.rs"]
mod w7;

/// How long any condition may take. Generous: CI runners are small and busy.
const WAIT: Duration = Duration::from_secs(60);

const SCRIPT: &str = r#"{
  "lead": [
    {"when": "slow", "steps": [
      {"do": "say", "text": "one"},
      {"do": "tool", "name": "shell", "input": {"command": "sleep 2"}},
      {"do": "say", "text": "two"},
      {"do": "tool", "name": "shell", "input": {"command": "sleep 0.3"}},
      {"do": "say", "text": "three"}
    ]},
    {"when": "steer me", "steps": [
      {"do": "say", "text": "starting"},
      {"do": "tool", "name": "shell", "input": {"command": "sleep 4"}},
      {"do": "say", "text": "after: {{steers}}"}
    ]},
    {"when": "long", "steps": [
      {"do": "say", "text": "working"},
      {"do": "tool", "name": "shell", "input": {"command": "sleep 30"}},
      {"do": "say", "text": "unreachable"}
    ]},
    {"when": "hold the checkout", "steps": [
      {"do": "tool", "name": "shell", "input": {"command": "echo held > a-notes.txt; echo changed > README.md; sleep 3"}},
      {"do": "say", "text": "held"}
    ]},
    {"when": "take the checkout next", "steps": [
      {"do": "tool", "name": "shell", "input": {"command": "git branch --show-current; echo b > b-notes.txt"}},
      {"do": "say", "text": "took"}
    ]},
    {"when": "W7 hold", "steps": [
      {"do": "tool", "name": "shell", "input": {"command": "touch .w7-ready; while test ! -f .w7-release; do sleep 0.1; done; rm .w7-ready .w7-release"}},
      {"do": "say", "text": "held"}
    ]},
    {"when": "W7 carry", "steps": [
      {"do": "say", "text": "carried: {{first_prompt}}"},
      {"do": "say", "text": "w7-ready"},
      {"do": "tool", "name": "shell", "input": {"command": "touch .w7-ready; while test ! -f .w7-release; do sleep 0.1; done; rm .w7-ready .w7-release"}},
      {"do": "say", "text": "held"}
    ]},
    {"when": "W7 inspect", "steps": [{"do": "say", "text": "w7-ready"}]},
    {"when": "summarize", "steps": [{"do": "say", "text": "summary"}]},
    {"when": "look around", "steps": [
      {"do": "tool", "name": "shell", "input": {"command": "ls -A"}},
      {"do": "say", "text": "looked"}
    ]},
    {"when": "show the context", "steps": [
      {"do": "say", "text": "{{instructions}}"},
      {"do": "tool", "name": "rule_read", "server": "gremlet", "input": {"key": "deploy"}},
      {"do": "say", "text": "{{canaries}}"}
    ]},
    {"when": "compaction check", "steps": [
      {"do": "say", "text": "before"},
      {"do": "tool", "name": "shell", "input": {"command": "sleep 0.3"}},
      {"do": "compact", "drop_system": true},
      {"do": "tool", "name": "shell", "input": {"command": "sleep 1"}},
      {"do": "say", "text": "{{steers}}"}
    ]},
    {"when": "CACHE_PASSWORD", "steps": [
      {"do": "tool", "name": "shell", "input": {"command": "echo password=$CACHE_PASSWORD length=${#CACHE_PASSWORD}"}},
      {"do": "say", "text": "the password is ask-marker-0123456789, so the cache opens"}
    ]},
    {"when": "needs the cache password", "steps": [
      {"do": "tool", "name": "ask_secret", "server": "gremlet", "input": {"prompt": "The cache password", "name": "CACHE_PASSWORD"}},
      {"do": "say", "text": "asked"}
    ]},
    {"when": "reach for the owner's project", "steps": [
      {"do": "tool", "name": "issue_get", "server": "gremlet", "input": {"issue": "VLT-1"}},
      {"do": "say", "text": "reached"}
    ]},
    {"when": "show the secret", "steps": [
      {"do": "tool", "name": "shell", "input": {"command": "echo token=$DEPLOY_TOKEN length=${#DEPLOY_TOKEN}; echo key=$STUB_API_KEY; env"}},
      {"do": "say", "text": "shown"}
    ]},
    {"when": "where am i", "steps": [
      {"do": "tool", "name": "shell", "input": {"command": "echo home=$HOME; echo pwd=$(pwd); test -e /var/run/docker.sock && echo docker-socket || echo no-docker-socket"}},
      {"do": "say", "text": "contained"}
    ]}
  ],
  "subagents": []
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

async fn eventually<T, F, Fut>(what: &str, mut check: F) -> T
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Option<T>>,
{
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(value) = check().await {
            return value;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// A gateway serving run frames, on its own listener.
struct Served {
    gateway: Gateway,
    task: tokio::task::JoinHandle<()>,
}

impl Served {
    /// Stop as a process stops: every connection closed, the listener gone.
    async fn stop(self) {
        self.gateway.shutdown();
        tokio::time::sleep(Duration::from_millis(200)).await;
        self.task.abort();
        let _ = self.task.await;
    }
}

async fn serve(platform: &Arc<Platform>, addr: SocketAddr) -> Served {
    serve_gateway(platform, addr, false).await
}

async fn serve_gateway(platform: &Arc<Platform>, addr: SocketAddr, sessions: bool) -> Served {
    let instance = platform.instance_id().await.unwrap().to_string();
    let mut config = GatewayConfig::new(instance, Some(format!("http://{addr}")));
    config.heartbeat_interval = Duration::from_millis(200);
    config.command_poll_interval = Duration::from_millis(200);
    config.pairing_poll_interval = Duration::from_millis(20);
    let gateway = if sessions {
        Gateway::with_sessions(
            config,
            platform.worker_store(),
            platform.sessions().unwrap().clone(),
        )
    } else {
        Gateway::new(config, platform.worker_store())
    }
    .with_runs(platform.clone());
    let listener = eventually("the address to be free", || async {
        tokio::net::TcpListener::bind(addr).await.ok()
    })
    .await;
    let router = gateway.router();
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    Served { gateway, task }
}

/// A platform restarted on the same database: nothing in memory survives.
fn restarted(test: &TestPlatform) -> Arc<Platform> {
    Arc::new(Platform::new(
        test.database().clone(),
        Registry::standard(),
        Keyring::new(gremlet_ops::testing::master_key()),
    ))
}

/// An organization with a project, a team on the codex harness, and an issue titled with what
/// the stub harness's script reacts to.
struct Company {
    org: TestOrganization,
    team: TeamId,
    issue: IssueId,
}

async fn call(platform: &Platform, org: &TestOrganization, name: &str, input: Value) -> Value {
    platform
        .call(org.principal.clone(), Via::Api, name, input)
        .await
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

async fn company(test: &TestPlatform, slug: &str, prefix: &str, prompt: &str) -> Company {
    let org = test.organization(slug, prefix).await;
    let platform = &test.platform;
    let project = call(
        platform,
        &org,
        "project.create",
        json!({ "name": "Runs", "key": "RUN" }),
    )
    .await;
    let team = call(
        platform,
        &org,
        "team.create",
        json!({
            "project_id": project["id"],
            "name": "Development",
            "harness": "codex",
            "lead": { "name": "Pip", "role_description": "Leads the team.", "model": "stub-lead" },
        }),
    )
    .await;
    call(
        platform,
        &org,
        "organization_key.set",
        json!({ "harness": "codex", "api_key": "sk-test-not-a-real-key" }),
    )
    .await;
    let issue = call(
        platform,
        &org,
        "issue.create",
        json!({ "title": prompt, "project_id": project["id"] }),
    )
    .await;
    Company {
        org,
        team: team["id"].as_str().unwrap().parse().unwrap(),
        issue: issue["id"].as_str().unwrap().parse().unwrap(),
    }
}

async fn enrollment_token(platform: &Platform, org: &TestOrganization) -> String {
    let issued = call(platform, org, "enrollment_token.create", json!({})).await;
    issued["token"].as_str().unwrap().to_owned()
}

/// A real worker with the stub harness serving runs of the codex harness.
struct RealWorker {
    dir: tempfile::TempDir,
    id: WorkerId,
    stop: CancellationToken,
    supervisor: Supervisor,
}

impl Drop for RealWorker {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

/// A personal worker of the organization's owner, paired and confirmed, running attempts on the
/// host.
async fn real_worker(platform: &Platform, org: &TestOrganization, origin: &str) -> RealWorker {
    real_worker_with_sessions(platform, org, origin, false, SCRIPT).await
}

async fn real_worker_with_sessions(
    platform: &Platform,
    org: &TestOrganization,
    origin: &str,
    sessions: bool,
    script: &str,
) -> RealWorker {
    let dir = tempfile::tempdir().unwrap();
    let state = StateDir::new(dir.path().join("state"));
    let (code_tx, code_rx) = tokio::sync::oneshot::channel();
    let pairing = tokio::spawn({
        let (origin, state) = (origin.to_owned(), state.clone());
        async move {
            pair(&origin, &state, KeyStore::File, |code| {
                let _ = code_tx.send(code.code.clone());
            })
            .await
        }
    });
    let code = code_rx.await.unwrap();
    let confirmed = call(
        platform,
        org,
        "worker_pairing.confirm",
        json!({ "code": code }),
    )
    .await;
    assert!(confirmed["owner_member_id"].is_string(), "{confirmed}");
    let registration = pairing.await.unwrap().unwrap();
    start_worker(
        dir,
        state,
        registration.worker_id.parse().unwrap(),
        None,
        sessions,
        script,
    )
    .await
}

/// A shared worker of the organization, enrolled with a token, running every process in a
/// container (section 7.3).
async fn container_worker(token: &str, origin: &str, container: ContainerConfig) -> RealWorker {
    let dir = tempfile::tempdir().unwrap();
    let state = StateDir::new(dir.path().join("state"));
    let registration = enroll(origin, &state, KeyStore::File, token).await.unwrap();
    start_worker(
        dir,
        state,
        registration.worker_id.parse().unwrap(),
        Some(container),
        false,
        SCRIPT,
    )
    .await
}

async fn start_worker(
    dir: tempfile::TempDir,
    state: StateDir,
    id: WorkerId,
    container: Option<ContainerConfig>,
    sessions: bool,
    script: &str,
) -> RealWorker {
    let root = dir.path().join("runs");
    let script_path = dir.path().join("script.json");
    let account = root.join("homes").join("stub");
    std::fs::create_dir_all(&account).unwrap();
    std::fs::write(&script_path, script).unwrap();
    let mut login = tokio::process::Command::new(stub_bin())
        .args(["login", "--provider", "stub"])
        .env_clear()
        .env("STUB_CONFIG_DIR", &account)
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
    let path = std::env::var("PATH").unwrap_or_default();
    let mut config = match container {
        Some(container) => SupervisorConfig::container(&root, gremlet_bin(), container),
        None => SupervisorConfig::host(
            &root,
            gremlet_bin(),
            BTreeMap::from([("PATH".to_owned(), path)]),
        ),
    }
    .with_adapter(
        "codex",
        Arc::new(StubAdapter::new(stub_bin(), &script_path)),
    )
    .with_adapter(
        "claude-code",
        Arc::new(StubAdapter::new(stub_bin(), &script_path)),
    )
    .with_adapter("omp", Arc::new(StubAdapter::new(stub_bin(), &script_path)));
    if sessions {
        let registration = state.load().unwrap().unwrap();
        let key = state.load_key(registration.key_store).unwrap();
        let api = Api::new(&registration.server_url).unwrap();
        config = config.with_sessions(Arc::new(ApiRemote::signed(api, registration, key)));
    }
    let supervisor = Supervisor::new(config).unwrap();
    // The worker's accounts, as its adapters report them: a worker that reports no harnesses is
    // never placed a run by a move, which reads the same inventory the dispatcher does.
    let adapters: BTreeMap<String, Arc<dyn HarnessAdapter>> = BTreeMap::from([
        (
            "codex".to_owned(),
            Arc::new(StubAdapter::new(stub_bin(), &script_path)) as Arc<dyn HarnessAdapter>,
        ),
        (
            "claude-code".to_owned(),
            Arc::new(StubAdapter::new(stub_bin(), &script_path)) as Arc<dyn HarnessAdapter>,
        ),
        (
            "omp".to_owned(),
            Arc::new(StubAdapter::new(stub_bin(), &script_path)) as Arc<dyn HarnessAdapter>,
        ),
    ]);
    let accounts =
        Accounts::new(root.clone(), adapters).with_workspaces(Arc::new(supervisor.clone()));
    let options = RunOptions {
        reconnect_min: Duration::from_millis(50),
        reconnect_max: Duration::from_millis(300),
    };
    let worker = Worker::load(state, options)
        .unwrap()
        .with_accounts(accounts)
        .with_supervisor(supervisor.clone());
    let stop = CancellationToken::new();
    tokio::spawn(worker.run(stop.clone()));
    RealWorker {
        dir,
        id,
        stop,
        supervisor,
    }
}

/// Every checkout under `root`: each `.git` a worker left in the directories it made.
fn checkouts(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            if path.file_name().is_some_and(|name| name == ".git") {
                found.push(path);
            } else {
                stack.push(path);
            }
        }
    }
    found
}

/// Assigns the issue to the team and runs one orchestration pass: the dispatcher starts a run on
/// the assignment trigger and placement sends it through the run service's channel.
async fn start(platform: &Platform, company: &Company, chooser: &dyn WorkerChooser) -> RunId {
    call(
        platform,
        &company.org,
        "issue.assign",
        json!({ "issue": company.issue.to_string(), "team_id": company.team }),
    )
    .await;
    orchestrate(platform, company, chooser).await;
    let run = session(platform, company).await["runs"][0]["id"].clone();
    run.as_str().unwrap().parse().unwrap()
}

async fn orchestrate(platform: &Platform, company: &Company, chooser: &dyn WorkerChooser) {
    platform
        .orchestrate(company.org.id, chooser, platform.runs())
        .await
        .unwrap();
}

/// A scheduler that always places on one worker, connected or not.
struct On(WorkerId);

#[async_trait]
impl WorkerChooser for On {
    async fn choose(&self, _: &Platform, _: &PlacementRequest) -> gremlet_ops::Result<Placement> {
        Ok(Placement::Worker(self.0))
    }
}

/// Waits until the worker's connection is recorded, as placement sees it.
async fn connected(test: &TestPlatform, company: &Company, worker: WorkerId) {
    eventually("the worker to be online", || async {
        let mut tenant = test
            .database()
            .begin_tenant(company.org.id.uuid())
            .await
            .unwrap();
        let status: Option<String> = sqlx::query_scalar("SELECT status FROM worker WHERE id = $1")
            .bind(worker.uuid())
            .fetch_optional(tenant.connection())
            .await
            .unwrap();
        (status.as_deref() == Some("online")).then_some(())
    })
    .await;
}

async fn transcript(platform: &Platform, company: &Company) -> Vec<Value> {
    let page = call(
        platform,
        &company.org,
        "issue.transcript",
        json!({ "issue": company.issue.to_string(), "limit": 1000 }),
    )
    .await;
    page["items"].as_array().unwrap().clone()
}

async fn session(platform: &Platform, company: &Company) -> Value {
    call(
        platform,
        &company.org,
        "issue.session",
        json!({ "issue": company.issue.to_string() }),
    )
    .await
}

fn said(events: &[Value]) -> Vec<String> {
    events
        .iter()
        .filter(|e| e["kind"] == "message")
        .map(|e| e["payload"]["text"].as_str().unwrap_or_default().to_owned())
        .collect()
}

/// Every event once: issue sequence numbers 1..=n, and each attempt's own numbers consecutive.
fn assert_complete(events: &[Value]) {
    for (index, event) in events.iter().enumerate() {
        assert_eq!(
            event["seq"],
            index as i64 + 1,
            "issue sequence numbers have no gap"
        );
    }
    let mut by_attempt: BTreeMap<(String, i64), Vec<i64>> = BTreeMap::new();
    for event in events.iter().filter(|e| !e["attempt"].is_null()) {
        by_attempt
            .entry((
                event["run_id"].as_str().unwrap().to_owned(),
                event["attempt"].as_i64().unwrap(),
            ))
            .or_default()
            .push(event["attempt_seq"].as_i64().unwrap());
    }
    for (attempt, seqs) in by_attempt {
        let expected: Vec<i64> = (1..=seqs.len() as i64).collect();
        assert_eq!(
            seqs, expected,
            "attempt {attempt:?} stored each event once, in order"
        );
    }
}

async fn ended(platform: &Platform, company: &Company) -> Value {
    eventually("the run to end", || async {
        let session = session(platform, company).await;
        let run = session["runs"][0].clone();
        (run["state"] == "ended").then_some(run)
    })
    .await
}

async fn wait_for_event(
    platform: &Platform,
    company: &Company,
    what: &str,
    check: impl Fn(&Value) -> bool,
) -> Value {
    eventually(what, || async {
        transcript(platform, company)
            .await
            .into_iter()
            .find(|e| check(e))
    })
    .await
}

/// US-13.1 and US-14.1: a run the orchestrator places on a connected worker runs on the stub
/// harness through the real supervisor; its events are stored in order exactly once; a steer comment reaches it
/// as a Deliver frame, and the worker's receipt and the harness's acceptance move the comment
/// from pending to accepted, after which it is too late to change.
#[tokio::test(flavor = "multi_thread")]
async fn us_14_1_a_steer_reaches_the_run_and_its_receipt_updates_the_comment() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let company = company(&test, "alpha", "ALP", "steer me").await;
    let platform = test.platform.clone();
    let addr = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    let served = serve(&platform, addr).await;
    let worker = real_worker(&platform, &company.org, &format!("http://{addr}")).await;
    connected(&test, &company, worker.id).await;

    let run_id = start(&platform, &company, &AnyOnlineWorker).await;
    wait_for_event(&platform, &company, "the shell step", |e| {
        e["kind"] == "tool.call" && e["payload"]["name"] == "shell"
    })
    .await;
    let added = call(
        &platform,
        &company.org,
        "comment.add",
        json!({ "issue": company.issue.to_string(), "body": "use the other branch", "delivery": "steer" }),
    )
    .await;
    let comment_id = added["comment"]["id"].as_str().unwrap().to_owned();
    wait_for_event(&platform, &company, "the steered message", |e| {
        e["kind"] == "message" && e["payload"]["text"] == "after: use the other branch"
    })
    .await;
    let run = ended(&platform, &company).await;
    assert_eq!(run["id"], run_id.to_string());
    assert_eq!(run["outcome"], "finished");
    assert_eq!(run["attempts"][0]["phase"], "ended");

    let events = transcript(&platform, &company).await;
    assert_complete(&events);
    assert_eq!(events.first().unwrap()["kind"], "run.started");
    assert_eq!(events.last().unwrap()["kind"], "run.ended");
    let accepted = events
        .iter()
        .find(|e| e["kind"] == "steer.accepted")
        .unwrap();
    assert_eq!(accepted["payload"]["comment_id"], comment_id.as_str());
    assert_eq!(said(&events), ["starting", "after: use the other branch"]);

    let comments = call(
        &platform,
        &company.org,
        "comment.list",
        json!({ "issue": company.issue.to_string() }),
    )
    .await;
    let comment = comments["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == comment_id.as_str())
        .unwrap()
        .clone();
    assert_eq!(comment["delivery_state"], "accepted");
    let too_late = platform
        .call(
            company.org.principal.clone(),
            Via::Api,
            "comment.update",
            json!({ "comment_id": comment_id, "body": "changed my mind" }),
        )
        .await
        .unwrap_err();
    assert!(too_late.to_string().contains("too late"), "{too_late}");

    let session = session(&platform, &company).await;
    assert_eq!(session["sessions"][0]["harness"], "codex");
    assert_eq!(session["sessions"][0]["agents"][0]["kind"], "lead");
    assert!(
        !platform
            .runs()
            .cancel_attempt(
                company.org.id,
                run_id,
                1,
                CancelReason::Stopped,
                Duration::from_secs(1)
            )
            .await
            .unwrap(),
        "an ended run has nothing to cancel"
    );
    drop(worker);
    served.stop().await;
    test.drop().await;
}

/// Cancel reaches the run as a Cancel frame with a command id, once: the orchestrator sends it
/// for a stopped run through the channel, a second cancel queues nothing, and the run ends
/// stopped.
#[tokio::test(flavor = "multi_thread")]
async fn us_14_1_a_cancel_is_idempotent_and_stops_the_run() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let company = company(&test, "alpha", "ALP", "long").await;
    let platform = test.platform.clone();
    let addr = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    let served = serve(&platform, addr).await;
    let worker = real_worker(&platform, &company.org, &format!("http://{addr}")).await;
    connected(&test, &company, worker.id).await;

    let run_id = start(&platform, &company, &AnyOnlineWorker).await;
    wait_for_event(&platform, &company, "the long step", |e| {
        e["kind"] == "tool.call" && e["payload"]["name"] == "shell"
    })
    .await;
    call(
        &platform,
        &company.org,
        "run.stop",
        json!({ "run_id": run_id.to_string() }),
    )
    .await;
    orchestrate(&platform, &company, &AnyOnlineWorker).await;
    assert!(
        !platform
            .runs()
            .cancel_attempt(
                company.org.id,
                run_id,
                1,
                CancelReason::Stopped,
                Duration::from_secs(1)
            )
            .await
            .unwrap(),
        "the orchestrator's cancel is already queued"
    );
    let run = ended(&platform, &company).await;
    assert_eq!(run["outcome"], "stopped");
    let events = transcript(&platform, &company).await;
    assert_complete(&events);
    assert!(!said(&events).iter().any(|text| text == "unreachable"));
    drop(worker);
    served.stop().await;
    test.drop().await;
}

/// US-13.1: a batch the store fails to take once is not acknowledged and is sent again, and the
/// worker reports the end only once every event of the attempt is acknowledged, so the run's end
/// is still the last event of its transcript and no event is lost.
#[tokio::test(flavor = "multi_thread")]
async fn us_13_1_the_end_comes_after_a_last_batch_the_store_failed_once() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let company = company(&test, "alpha", "ALP", "summarize").await;
    sqlx::raw_sql(
        "CREATE SEQUENCE fail_usage_once;
         CREATE FUNCTION fail_usage_once() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER AS $$
         BEGIN
             IF NEW.kind = 'usage' AND nextval('fail_usage_once') = 1 THEN
                 RAISE EXCEPTION 'the store fails this batch once';
             END IF;
             RETURN NEW;
         END $$;
         CREATE TRIGGER fail_usage_once BEFORE INSERT ON transcript_event
             FOR EACH ROW EXECUTE FUNCTION fail_usage_once();",
    )
    .execute(test.database().pool())
    .await
    .unwrap();
    let platform = test.platform.clone();
    let addr = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    let served = serve(&platform, addr).await;
    let worker = real_worker(&platform, &company.org, &format!("http://{addr}")).await;
    connected(&test, &company, worker.id).await;

    start(&platform, &company, &AnyOnlineWorker).await;
    let run = ended(&platform, &company).await;
    assert_eq!(run["outcome"], "finished");
    let failed: i64 = sqlx::query_scalar("SELECT last_value FROM fail_usage_once")
        .fetch_one(test.database().pool())
        .await
        .unwrap();
    assert!(
        failed >= 1,
        "the store failed the batch with the usage once"
    );

    let events = transcript(&platform, &company).await;
    let kinds: Vec<&str> = events.iter().map(|e| e["kind"].as_str().unwrap()).collect();
    assert_complete(&events);
    assert!(
        kinds.contains(&"usage"),
        "the failed batch was sent again: {kinds:?}"
    );
    assert_eq!(kinds.last(), Some(&"run.ended"), "{kinds:?}");
    assert_eq!(said(&events), ["summary"]);
    drop(worker);
    served.stop().await;
    test.drop().await;
}

/// US-13.1: the run's end and its `run.ended` event are stored in one transaction, so a client
/// that sees the run ended finds the event last in its transcript. A trigger makes writing the
/// event slow, which leaves a window between the two if they are stored apart.
#[tokio::test(flavor = "multi_thread")]
async fn us_13_1_a_run_reads_as_ended_only_with_its_end_event() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let company = company(&test, "alpha", "ALP", "summarize").await;
    sqlx::raw_sql(
        "CREATE FUNCTION slow_run_ended() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             IF NEW.kind = 'run.ended' THEN
                 PERFORM pg_sleep(1.5);
             END IF;
             RETURN NEW;
         END $$;
         CREATE TRIGGER slow_run_ended BEFORE INSERT ON transcript_event
             FOR EACH ROW EXECUTE FUNCTION slow_run_ended();",
    )
    .execute(test.database().pool())
    .await
    .unwrap();
    let platform = test.platform.clone();
    let addr = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    let served = serve(&platform, addr).await;
    let worker = real_worker(&platform, &company.org, &format!("http://{addr}")).await;
    connected(&test, &company, worker.id).await;

    start(&platform, &company, &AnyOnlineWorker).await;
    let run = ended(&platform, &company).await;
    assert_eq!(run["outcome"], "finished");
    let events = transcript(&platform, &company).await;
    let kinds: Vec<&str> = events.iter().map(|e| e["kind"].as_str().unwrap()).collect();
    assert_complete(&events);
    assert_eq!(kinds.last(), Some(&"run.ended"), "{kinds:?}");
    assert_eq!(events.last().unwrap()["payload"]["outcome"], "finished");
    drop(worker);
    served.stop().await;
    test.drop().await;
}

/// US-26.1 and US-26.2: the platform goes away mid-run. The run keeps its state and its current
/// attempt's worker link goes offline, which is what the scheduler acts on; the worker keeps working and spooling; a
/// restarted platform reconciles the attempt at Welcome and the spool replays without loss or
/// duplicates.
#[tokio::test(flavor = "multi_thread")]
async fn us_26_1_a_worker_that_loses_the_platform_mid_run_replays_without_loss_or_duplicates() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let company = company(&test, "alpha", "ALP", "slow").await;
    let platform = test.platform.clone();
    let addr = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    let served = serve(&platform, addr).await;
    let worker = real_worker(&platform, &company.org, &format!("http://{addr}")).await;
    connected(&test, &company, worker.id).await;

    start(&platform, &company, &AnyOnlineWorker).await;
    wait_for_event(&platform, &company, "the first message", |e| {
        e["kind"] == "message" && e["payload"]["text"] == "one"
    })
    .await;
    served.stop().await;
    let run = eventually("the run's worker link to go offline", || async {
        let run = session(&platform, &company).await["runs"][0].clone();
        (run["attempts"][0]["worker_link"] == "offline").then_some(run)
    })
    .await;
    assert_ne!(run["state"], "ended");
    assert!(!run["attempts"][0]["worker_offline_since"].is_null());

    let platform = restarted(&test);
    let served = serve(&platform, addr).await;
    let run = ended(&platform, &company).await;
    assert_eq!(run["outcome"], "finished");
    assert_eq!(run["attempts"][0]["worker_link"], "online");
    assert_eq!(
        run["attempts"].as_array().unwrap().len(),
        1,
        "the same attempt continued"
    );
    let events = transcript(&platform, &company).await;
    assert_complete(&events);
    assert_eq!(said(&events), ["one", "two", "three"]);
    drop(worker);
    served.stop().await;
    test.drop().await;
}

type Raw =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// A worker played by hand over the WebSocket.
struct HandWorker {
    id: WorkerId,
    key: SigningKey,
    api: Api,
    instance: String,
    addr: SocketAddr,
}

impl HandWorker {
    async fn enroll(
        platform: &Platform,
        org: &TestOrganization,
        addr: SocketAddr,
        seed: u8,
    ) -> Self {
        let key = SigningKey::from_bytes(&[seed; 32]);
        let api = Api::new(&format!("http://{addr}")).unwrap();
        let enrolled = api
            .enroll(&EnrollRequest {
                enrollment_token: enrollment_token(platform, org).await,
                public_key: key.verifying_key().to_bytes().to_vec(),
                hostname: format!("hand-{seed}"),
                os: "linux".into(),
                arch: "x86_64".into(),
                worker_version: "0.0.0".into(),
            })
            .await
            .unwrap();
        Self {
            id: enrolled.worker_id.parse().unwrap(),
            key,
            api,
            instance: platform.instance_id().await.unwrap().to_string(),
            addr,
        }
    }

    async fn connect(&self, runs: Vec<v1::RunResume>) -> (Raw, v1::Welcome) {
        let challenge = self.api.challenge(&self.id.to_string()).await.unwrap();
        let signature = self
            .key
            .sign(&auth_message(&self.instance, &challenge.nonce));
        let token = self
            .api
            .token(&TokenRequest {
                worker_id: self.id.to_string(),
                nonce: challenge.nonce,
                signature: signature.to_bytes().to_vec(),
            })
            .await
            .unwrap()
            .access_token;
        let mut request = format!("ws://{}{}", self.addr, paths::CONNECT)
            .into_client_request()
            .unwrap();
        request
            .headers_mut()
            .insert("authorization", format!("Bearer {token}").parse().unwrap());
        let (mut socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
        send(
            &mut socket,
            worker_frame::Frame::Hello(Hello {
                worker_id: self.id.to_string(),
                protocol: Some(PROTOCOL_VERSION),
                worker_version: gremlet_worker::VERSION.to_owned(),
                runs,
                ..Hello::default()
            }),
        )
        .await;
        match next(&mut socket).await {
            Some((_, platform_frame::Frame::Welcome(welcome))) => (socket, welcome),
            other => panic!("expected Welcome, got {other:?}"),
        }
    }
}

async fn send(socket: &mut Raw, frame: worker_frame::Frame) {
    socket
        .send(Message::Binary(
            WorkerFrame::from(frame).encode_to_vec().into(),
        ))
        .await
        .unwrap();
}

/// The next platform frame with its command id, skipping pings. None when the socket closed.
async fn next(socket: &mut Raw) -> Option<(String, platform_frame::Frame)> {
    loop {
        match tokio::time::timeout(WAIT, socket.next())
            .await
            .expect("a frame within the wait")?
        {
            Ok(Message::Binary(bytes)) => {
                let frame = PlatformFrame::decode(bytes).unwrap();
                return Some((frame.command_id, frame.frame?));
            }
            Ok(Message::Ping(_) | Message::Pong(_)) => {}
            _ => return None,
        }
    }
}

/// Frames until one matches, skipping token refreshes and acknowledgements it was not asked for.
async fn expect(
    socket: &mut Raw,
    what: &str,
    mut matches: impl FnMut(&platform_frame::Frame) -> bool,
) -> (String, platform_frame::Frame) {
    loop {
        let Some((id, frame)) = next(socket).await else {
            panic!("the socket closed while waiting for {what}");
        };
        if matches(&frame) {
            return (id, frame);
        }
    }
}

fn event(seq: u64, text: &str) -> v1::Event {
    v1::Event {
        seq,
        agent_id: "lead".to_owned(),
        kind: "message".to_owned(),
        item_id: format!("item-{seq}"),
        payload_json: serde_json::to_vec(&json!({ "text": text })).unwrap(),
        ..v1::Event::default()
    }
}

fn acked(frame: &platform_frame::Frame) -> Option<u64> {
    match frame {
        platform_frame::Frame::Ack(ack) => ack.runs.first().map(|run| run.acked_seq),
        _ => None,
    }
}

/// The gateway's side of the event protocol (section 4.5): an assignment carries the input of
/// its triggers and the workspace policy; an attempt the worker received and then lost goes back
/// to the queue, and the next one is attempt 2; a batch is stored and acknowledged; the same batch again stores nothing and is
/// acknowledged again; a batch after a gap is not stored, the contiguous mark is acknowledged and
/// the connection is closed so that the worker resends from the mark after Welcome; signals are
/// stored once and acknowledged, and a background command's exit resolves its wait once; a toolset call and a permission prompt are stored pending and
/// answered by the default handlers.
#[tokio::test(flavor = "multi_thread")]
async fn us_26_1_a_replayed_batch_is_stored_once_and_a_gap_is_sent_again() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let company = company(&test, "alpha", "ALP", "hello").await;
    let platform = test.platform.clone();
    let addr = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    let served = serve(&platform, addr).await;
    let hand = HandWorker::enroll(&platform, &company.org, addr, 7).await;
    let (mut socket, _) = hand.connect(Vec::new()).await;
    connected(&test, &company, hand.id).await;
    let run_id = start(&platform, &company, &AnyOnlineWorker)
        .await
        .to_string();

    let (_, frame) = expect(&mut socket, "the assignment", |f| {
        matches!(f, platform_frame::Frame::Assign(_))
    })
    .await;
    let platform_frame::Frame::Assign(assign) = frame else {
        unreachable!()
    };
    assert_eq!(assign.run_id, run_id);
    assert_eq!(assign.attempt, 1);
    assert_eq!(assign.issue_id, company.issue.to_string());
    assert_eq!(assign.team.unwrap().harness, "codex");
    let input = assign.input.unwrap();
    assert_eq!(input.items.len(), 1);
    assert_eq!(input.items[0].source, "assignment");
    assert!(input.items[0].text.starts_with("hello"));
    let workspace = assign.workspace.unwrap();
    assert_eq!(workspace.workspace_id, company.issue.to_string());
    assert!(workspace.project_id.starts_with("prj_"));
    assert_eq!(
        workspace.policy.unwrap().mode(),
        v1::WorkspaceMode::Worktree
    );
    assert!(assign.environment.is_empty(), "no secrets are set");
    let _ = socket.close(None).await;

    let (mut socket, welcome) = hand.connect(Vec::new()).await;
    assert!(
        welcome.runs.is_empty() && welcome.lost_runs.is_empty(),
        "an assignment the worker never acknowledged is not lost"
    );
    let (command_id, _) = expect(&mut socket, "the assignment again", |f| {
        matches!(f, platform_frame::Frame::Assign(_))
    })
    .await;
    send(
        &mut socket,
        worker_frame::Frame::CommandAck(v1::CommandAck {
            command_ids: vec![command_id],
        }),
    )
    .await;
    let _ = socket.close(None).await;

    let (mut socket, welcome) = eventually("a reconnect after the close", || async {
        let (socket, welcome) = hand.connect(Vec::new()).await;
        (!welcome.lost_runs.is_empty()).then_some((socket, welcome))
    })
    .await;
    assert_eq!(
        welcome.lost_runs,
        std::slice::from_ref(&run_id),
        "a received attempt it no longer lists is lost"
    );
    let lost = session(&platform, &company).await;
    assert_eq!(lost["runs"][0]["attempts"][0]["phase"], "lost");
    assert_eq!(
        lost["runs"][0]["state"], "queued",
        "the orchestrator heard it was refused"
    );
    assert_eq!(lost["runs"][0]["blocked_reason"], "worker_offline");

    orchestrate(&platform, &company, &AnyOnlineWorker).await;
    let (command_id, frame) = expect(&mut socket, "the second assignment", |f| {
        matches!(f, platform_frame::Frame::Assign(_))
    })
    .await;
    let platform_frame::Frame::Assign(assign) = frame else {
        unreachable!()
    };
    assert_eq!(assign.attempt, 2);
    send(
        &mut socket,
        worker_frame::Frame::CommandAck(v1::CommandAck {
            command_ids: vec![command_id],
        }),
    )
    .await;
    let current = test
        .database()
        .begin_tenant(company.org.id.uuid())
        .await
        .unwrap()
        .current_attempt(run_id.parse::<RunId>().unwrap().uuid())
        .await
        .unwrap()
        .unwrap();
    assert_eq!((current.attempt, current.worker_id), (2, hand.id.uuid()));

    let batch2 = |events| {
        worker_frame::Frame::EventBatch(v1::EventBatch {
            run_id: run_id.clone(),
            attempt: 2,
            events,
        })
    };
    send(&mut socket, batch2(vec![event(1, "a"), event(2, "b")])).await;
    assert_eq!(
        acked(
            &expect(&mut socket, "an ack", |f| acked(f).is_some())
                .await
                .1
        ),
        Some(2)
    );
    send(&mut socket, batch2(vec![event(1, "a"), event(2, "b")])).await;
    assert_eq!(
        acked(
            &expect(&mut socket, "an ack", |f| acked(f).is_some())
                .await
                .1
        ),
        Some(2)
    );
    send(&mut socket, batch2(vec![event(5, "e")])).await;
    assert_eq!(
        acked(
            &expect(&mut socket, "an ack", |f| acked(f).is_some())
                .await
                .1
        ),
        Some(2)
    );
    let (_, close) = expect(&mut socket, "the close", |f| {
        matches!(f, platform_frame::Frame::Close(_))
    })
    .await;
    let platform_frame::Frame::Close(close) = close else {
        unreachable!()
    };
    assert_eq!(close.code(), CloseCode::ProtocolError);

    let (mut socket, welcome) = hand
        .connect(vec![v1::RunResume {
            run_id: run_id.clone(),
            attempt: 2,
            last_seq: 5,
        }])
        .await;
    assert_eq!(welcome.runs.len(), 1);
    assert_eq!(welcome.runs[0].action(), v1::RunReconcileAction::Continue);
    assert_eq!(welcome.runs[0].resume_from_seq, 3);
    send(
        &mut socket,
        batch2(vec![event(3, "c"), event(4, "d"), event(5, "e")]),
    )
    .await;
    assert_eq!(
        acked(
            &expect(&mut socket, "an ack", |f| acked(f).is_some())
                .await
                .1
        ),
        Some(5)
    );

    platform
        .add_wait(
            company.org.id,
            WaitSpec {
                issue_id: company.issue,
                kind: WaitKind::Command,
                created_by_run_id: Some(run_id.parse().unwrap()),
                waited_issue_id: None,
                reference: Some("cmd-1".to_owned()),
                note: None,
                due_at: None,
                max_age: None,
            },
        )
        .await
        .unwrap();
    let signal = || {
        worker_frame::Frame::Signal(v1::Signal {
            run_id: run_id.clone(),
            attempt: 2,
            signal_id: "sig-1".to_owned(),
            kind: "command_exit".to_owned(),
            payload_json: br#"{"command_id": "cmd-1", "exit_code": 0}"#.to_vec(),
            ..v1::Signal::default()
        })
    };
    for _ in 0..2 {
        send(&mut socket, signal()).await;
        let (_, ack) = expect(
            &mut socket,
            "the signal's ack",
            |f| matches!(f, platform_frame::Frame::Ack(a) if !a.signal_ids.is_empty()),
        )
        .await;
        let platform_frame::Frame::Ack(ack) = ack else {
            unreachable!()
        };
        assert_eq!(ack.signal_ids, ["sig-1"]);
    }

    send(
        &mut socket,
        worker_frame::Frame::ToolCall(v1::ToolCall {
            run_id: run_id.clone(),
            attempt: 2,
            call_id: "call-1".to_owned(),
            agent_id: "lead".to_owned(),
            tool: "issue_get".to_owned(),
            arguments_json: b"{}".to_vec(),
        }),
    )
    .await;
    let (result_id, result) = expect(&mut socket, "the tool result", |f| {
        matches!(f, platform_frame::Frame::ToolResult(_))
    })
    .await;
    let platform_frame::Frame::ToolResult(result) = result else {
        unreachable!()
    };
    assert_eq!(result.call_id, "call-1");
    assert!(
        result.is_error && !result.retryable,
        "a call without the issue it names is refused, not retried"
    );
    send(
        &mut socket,
        worker_frame::Frame::CommandAck(v1::CommandAck {
            command_ids: vec![result_id],
        }),
    )
    .await;

    send(
        &mut socket,
        worker_frame::Frame::PermissionRequest(v1::PermissionRequest {
            run_id: run_id.clone(),
            attempt: 2,
            request_id: "perm-1".to_owned(),
            agent_id: "lead".to_owned(),
            tool: "shell".to_owned(),
            input_json: b"{\"command\": \"rm -rf /\"}".to_vec(),
        }),
    )
    .await;
    let (_, decision) = expect(&mut socket, "the permission decision", |f| {
        matches!(f, platform_frame::Frame::PermissionDecision(_))
    })
    .await;
    let platform_frame::Frame::PermissionDecision(decision) = decision else {
        unreachable!()
    };
    assert_eq!(decision.request_id, "perm-1");
    assert!(!decision.allow);
    assert!(
        decision.message.contains("must approve"),
        "{}",
        decision.message
    );

    let events = transcript(&platform, &company).await;
    assert_complete(&events);
    let texts: Vec<String> = events
        .iter()
        .filter(|e| e["attempt"] == 2 && e["kind"] == "message")
        .map(|e| e["payload"]["text"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(texts, ["a", "b", "c", "d", "e"]);
    let mut tenant = test
        .database()
        .begin_tenant(company.org.id.uuid())
        .await
        .unwrap();
    let rows: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT 'permission', state, decided_by FROM run_permission_request UNION ALL SELECT 'tool', state, NULL FROM run_tool_call ORDER BY 1",
    )
    .fetch_all(tenant.connection())
    .await
    .unwrap();
    assert_eq!(
        rows,
        [
            (
                "permission".to_owned(),
                "decided".to_owned(),
                Some("gate".to_owned())
            ),
            ("tool".to_owned(), "answered".to_owned(), None),
        ],
        "both were stored, and answered"
    );
    let woken: Vec<(String, i64)> = sqlx::query_as(
        "SELECT w.resolution, (SELECT count(*) FROM trigger WHERE kind = 'command_exit') FROM wait w WHERE w.kind = 'command'",
    )
    .fetch_all(tenant.connection())
    .await
    .unwrap();
    assert_eq!(
        woken,
        [("done".to_owned(), 1)],
        "the command's exit resolved its wait once, though the signal came twice"
    );
    drop(tenant);
    served.stop().await;
    test.drop().await;
}

/// An assignment to a worker without a connection is not sent: the channel answers that the
/// worker is not connected, the run goes back to the queue as worker_offline with no attempt
/// spent, and once the worker connects the run's first attempt reaches it.
#[tokio::test(flavor = "multi_thread")]
async fn us_26_1_an_assignment_to_a_worker_without_a_connection_goes_back_to_the_queue() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let company = company(&test, "alpha", "ALP", "hello").await;
    let platform = test.platform.clone();
    let addr = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    let served = serve(&platform, addr).await;
    let hand = HandWorker::enroll(&platform, &company.org, addr, 9).await;
    let away = On(hand.id);
    start(&platform, &company, &away).await;
    let run = session(&platform, &company).await["runs"][0].clone();
    assert_eq!(run["state"], "queued");
    assert_eq!(run["blocked_reason"], "worker_offline");
    assert_eq!(run["attempts"], json!([]), "nothing was sent");

    let (mut socket, _) = hand.connect(Vec::new()).await;
    connected(&test, &company, hand.id).await;
    orchestrate(&platform, &company, &away).await;
    let (_, frame) = expect(&mut socket, "the assignment", |f| {
        matches!(f, platform_frame::Frame::Assign(_))
    })
    .await;
    let platform_frame::Frame::Assign(assign) = frame else {
        unreachable!()
    };
    assert_eq!(assign.attempt, 1, "the refused placement spent no attempt");
    served.stop().await;
    test.drop().await;
}

/// US-05.3: removing a worker closes its connection at once. This worker never sends a
/// heartbeat, so the close comes from the removal and not from the next frame. The platform then
/// refuses the machine's challenge, so it cannot connect again.
#[tokio::test(flavor = "multi_thread")]
async fn us_05_3_a_removed_worker_is_closed_at_once_and_refused_when_it_returns() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let company = company(&test, "alpha", "ALP", "hello").await;
    let platform = test.platform.clone();
    let addr = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    let served = serve(&platform, addr).await;
    let hand = HandWorker::enroll(&platform, &company.org, addr, 11).await;
    let (mut socket, _) = hand.connect(Vec::new()).await;
    connected(&test, &company, hand.id).await;

    call(
        &platform,
        &company.org,
        "worker.remove",
        json!({ "id": hand.id }),
    )
    .await;
    let (_, close) = expect(&mut socket, "the close", |f| {
        matches!(f, platform_frame::Frame::Close(_))
    })
    .await;
    let platform_frame::Frame::Close(close) = close else {
        unreachable!()
    };
    assert_eq!(close.code(), CloseCode::Revoked);

    let refused = hand
        .api
        .challenge(&hand.id.to_string())
        .await
        .expect_err("a removed worker gets no challenge");
    assert!(
        matches!(
            refused,
            gremlet_worker::ApiError::Status { status: 403, .. }
        ),
        "{refused}"
    );
    served.stop().await;
    test.drop().await;
}

/// US-05.3: a removed worker's run is left to the rules for a worker that went away. On a shared
/// worker of a replaceable pool, once the grace period is over, the attempt ends as lost and the
/// run goes back to the queue for another worker. A shared worker runs attempts in containers, so
/// the test needs Docker (section 7.3).
#[tokio::test(flavor = "multi_thread")]
async fn us_05_3_a_removed_workers_run_is_left_to_the_rules_for_a_lost_worker() {
    if !docker("us_05_3_a_removed_workers_run_is_left_to_the_rules_for_a_lost_worker").await {
        return;
    }
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let company = company(&test, "alpha", "ALP", "long").await;
    let platform = test.platform.clone();
    call(
        &platform,
        &company.org,
        "worker_pool.set",
        json!({ "name": "spare", "replaceable": true, "grace_seconds": 0 }),
    )
    .await;
    let token = call(
        &platform,
        &company.org,
        "enrollment_token.create",
        json!({ "pool": "spare" }),
    )
    .await;
    let addr = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    let served = serve(&platform, addr).await;
    let worker = container_worker(
        token["token"].as_str().unwrap(),
        &format!("http://{addr}"),
        ContainerConfig::default(),
    )
    .await;
    connected(&test, &company, worker.id).await;
    start(&platform, &company, &AnyOnlineWorker).await;
    wait_for_event(&platform, &company, "the run to work", |e| {
        e["kind"] == "message" && e["payload"]["text"] == "working"
    })
    .await;

    call(
        &platform,
        &company.org,
        "worker.remove",
        json!({ "id": worker.id }),
    )
    .await;
    eventually("the worker to be offline", || async {
        let workers = call(&platform, &company.org, "worker.list", json!({})).await;
        let mut tenant = test
            .database()
            .begin_tenant(company.org.id.uuid())
            .await
            .unwrap();
        let status: String = sqlx::query_scalar("SELECT status FROM worker WHERE id = $1")
            .bind(worker.id.uuid())
            .fetch_one(tenant.connection())
            .await
            .unwrap();
        (workers["items"][0]["status"] == "revoked" && status == "offline").then_some(())
    })
    .await;
    let run = eventually("the attempt to be lost", || async {
        orchestrate(&platform, &company, &AnyOnlineWorker).await;
        let run = session(&platform, &company).await["runs"][0].clone();
        (run["attempts"][0]["phase"] == "lost").then_some(run)
    })
    .await;
    assert_eq!(run["state"], "queued", "the run waits for another worker");
    assert_eq!(run["attempts"].as_array().unwrap().len(), 1);
    drop(worker);
    served.stop().await;
    test.drop().await;
}

/// The run reads enforce visibility: another organization's member finds neither the issue's
/// transcript nor its session.
#[tokio::test]
async fn us_13_3_the_full_session_is_not_found_from_another_organization() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = company(&test, "alpha", "ALP", "hello").await;
    let bravo = test.organization("bravo", "BRV").await;
    for name in ["issue.transcript", "issue.session"] {
        let error = test
            .platform
            .call(
                bravo.principal.clone(),
                Via::Api,
                name,
                json!({ "issue": alpha.issue.to_string() }),
            )
            .await
            .unwrap_err();
        assert_eq!(
            error.code,
            gremlet_core::ErrorCode::NotFound,
            "{name}: {error}"
        );
    }
    let own = call(
        &test.platform,
        &alpha.org,
        "issue.session",
        json!({ "issue": alpha.issue.to_string() }),
    )
    .await;
    assert_eq!(own["runs"], json!([]));
    test.drop().await;
}

fn git(dir: &Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// The run of an issue, as `run.list` shows it.
async fn run_of(platform: &Platform, org: &TestOrganization, issue: &str) -> Value {
    call(platform, org, "run.list", json!({ "issue": issue })).await["items"][0].clone()
}

/// US-19.3 through the gateway: with the shared-checkout mode, the orchestrator places the first
/// writing team's run on the real worker, and the second team's run waits as `checkout_busy`
/// naming the first issue while it holds the lease. When the first run ends, the second is
/// placed; at the hand-over the worker checkpoints the first team's tracked and untracked work
/// and cleans the tree, and the second runs on its own branch with nothing of the first visible.
#[tokio::test(flavor = "multi_thread")]
async fn us_19_3_writing_teams_take_turns_on_the_shared_checkout_through_the_gateway() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let platform = test.platform.clone();
    let org = test.organization("alpha", "ALP").await;
    let scratch = tempfile::tempdir().unwrap();
    let source = scratch.path().join("app");
    std::fs::create_dir_all(&source).unwrap();
    git(&source, &["init", "--quiet", "-b", "main"]);
    std::fs::write(source.join("README.md"), "readme\n").unwrap();
    git(&source, &["add", "--all"]);
    git(&source, &["commit", "--quiet", "-m", "first"]);
    let project = call(
        &platform,
        &org,
        "project.create",
        json!({ "name": "Runs", "key": "RUN", "repository": {
            "provider": "git", "remote_url": format!("file://{}", source.display()),
            "default_branch": "main" } }),
    )
    .await;
    let team = |name: &'static str| {
        let platform = platform.clone();
        let org = &org;
        let project = project["id"].clone();
        async move {
            call(
                &platform,
                org,
                "team.create",
                json!({ "project_id": project, "name": name, "harness": "codex",
                    "repo_access": "write",
                    "lead": { "name": format!("{name} lead"), "model": "stub-lead" } }),
            )
            .await["id"]
                .clone()
        }
    };
    let core = team("Core").await;
    let web = team("Web").await;
    call(
        &platform,
        &org,
        "organization_key.set",
        json!({ "harness": "codex", "api_key": "sk-test-not-a-real-key" }),
    )
    .await;

    let addr = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    let served = serve(&platform, addr).await;
    let worker = real_worker(&platform, &org, &format!("http://{addr}")).await;
    eventually("the worker to be online", || async {
        let workers = call(&platform, &org, "worker.list", json!({})).await;
        let online = workers["items"].as_array().unwrap().iter().any(|w| {
            w["id"] == worker.id.to_string()
                && w["status"] == "online"
                && w["workspace_modes"]
                    .as_array()
                    .is_some_and(|modes| modes.iter().any(|m| m == "shared"))
        });
        online.then_some(())
    })
    .await;
    call(
        &platform,
        &org,
        "workspace_policy.set",
        json!({ "project_id": project["id"], "worker_id": worker.id, "mode": "shared" }),
    )
    .await;
    let chooser = On(worker.id);
    let first = call(
        &platform,
        &org,
        "issue.create",
        json!({ "title": "hold the checkout", "project_id": project["id"], "assignee_team_id": core }),
    )
    .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let second = call(
        &platform,
        &org,
        "issue.create",
        json!({ "title": "take the checkout next", "project_id": project["id"], "assignee_team_id": web }),
    )
    .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    platform
        .orchestrate(org.id, &chooser, platform.runs())
        .await
        .unwrap();

    let waiting = run_of(&platform, &org, &second).await;
    assert_eq!(waiting["state"], "queued");
    assert_eq!(waiting["blocked_reason"], "checkout_busy");
    assert_eq!(waiting["blocked_by_issue_id"], first.as_str());
    let checkout = eventually("the first run to write in the checkout", || async {
        let workspaces = worker.dir.path().join("runs").join("ws");
        let shared = std::fs::read_dir(&workspaces)
            .ok()?
            .flatten()
            .find(|e| e.file_name().to_string_lossy().starts_with("shared-"))?;
        let app = std::fs::read_dir(shared.path())
            .ok()?
            .flatten()
            .next()?
            .path();
        app.join("a-notes.txt").exists().then_some(app)
    })
    .await;
    assert_eq!(
        git(&checkout, &["branch", "--show-current"]),
        format!("gremlet/{first}")
    );
    platform
        .orchestrate(org.id, &chooser, platform.runs())
        .await
        .unwrap();
    assert_eq!(
        run_of(&platform, &org, &second).await["blocked_reason"],
        "checkout_busy",
        "the holder still runs"
    );

    eventually("the second run to start after the first ends", || async {
        platform
            .orchestrate(org.id, &chooser, platform.runs())
            .await
            .unwrap();
        let run = run_of(&platform, &org, &second).await;
        (run["state"] == "ended").then_some(())
    })
    .await;
    assert_eq!(run_of(&platform, &org, &first).await["outcome"], "finished");
    assert_eq!(
        run_of(&platform, &org, &second).await["outcome"],
        "finished"
    );
    assert_eq!(
        git(&checkout, &["branch", "--show-current"]),
        format!("gremlet/{second}"),
        "the second team runs on its own branch"
    );
    assert!(checkout.join("b-notes.txt").exists());
    assert!(!checkout.join("a-notes.txt").exists());
    assert_eq!(
        std::fs::read_to_string(checkout.join("README.md")).unwrap(),
        "readme\n"
    );
    let parked = format!("refs/gremlet/parked/{first}/0");
    assert_eq!(
        git(&checkout, &["show", &format!("{parked}:a-notes.txt")]),
        "held"
    );
    assert_eq!(
        git(&checkout, &["show", &format!("{parked}:README.md")]),
        "changed"
    );
    served.stop().await;
    test.drop().await;
}

/// A later run resumes the team's session, and the backfill at its end adds only what neither
/// run's stream carried: every item is in the issue's transcript once, under the run that made it.
#[tokio::test(flavor = "multi_thread")]
async fn a_resumed_session_backfills_only_what_its_stream_missed() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let company = company(&test, "alpha", "ALP", "slow").await;
    let platform = test.platform.clone();
    let addr = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    let served = serve(&platform, addr).await;
    let worker = real_worker(&platform, &company.org, &format!("http://{addr}")).await;
    connected(&test, &company, worker.id).await;

    let first = start(&platform, &company, &AnyOnlineWorker).await;
    ended(&platform, &company).await;
    call(
        &platform,
        &company.org,
        "comment.add",
        json!({ "issue": company.issue.to_string(), "body": "summarize" }),
    )
    .await;
    orchestrate(&platform, &company, &AnyOnlineWorker).await;
    let runs = eventually("the second run to end", || async {
        let runs = session(&platform, &company).await["runs"].clone();
        let runs = runs.as_array().unwrap().clone();
        (runs.len() == 2 && runs.iter().all(|run| run["state"] == "ended")).then_some(runs)
    })
    .await;
    let second = runs
        .iter()
        .map(|run| run["id"].as_str().unwrap().to_owned())
        .find(|id| *id != first.to_string())
        .unwrap();

    let events = transcript(&platform, &company).await;
    let mut items = BTreeSet::new();
    for event in events.iter().filter(|e| e["item_id"] != "") {
        assert!(
            items.insert((event["item_id"].to_string(), event["kind"].to_string())),
            "an item is stored twice: {event}"
        );
    }
    let by_run = |run: &str| -> Vec<String> {
        said(
            &events
                .iter()
                .filter(|e| e["run_id"] == run)
                .cloned()
                .collect::<Vec<_>>(),
        )
    };
    assert_eq!(by_run(&first.to_string()), ["one", "two", "three"]);
    assert_eq!(by_run(&second), ["summary"]);
    drop(worker);
    served.stop().await;
    test.drop().await;
}

/// A worker that backfills an item the transcript already holds, such as an older worker or one
/// that lost its index, stores nothing for it: the platform refuses a backfilled event whose item
/// is stored for the issue with the same agent and kind, acknowledges it, and keeps what is new.
#[tokio::test(flavor = "multi_thread")]
async fn a_backfilled_event_for_a_stored_item_is_not_stored_again() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let company = company(&test, "alpha", "ALP", "hello").await;
    let platform = test.platform.clone();
    let addr = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    let served = serve(&platform, addr).await;
    let hand = HandWorker::enroll(&platform, &company.org, addr, 9).await;
    let (mut socket, _) = hand.connect(Vec::new()).await;
    connected(&test, &company, hand.id).await;
    let run_id = start(&platform, &company, &AnyOnlineWorker)
        .await
        .to_string();
    let (command_id, _) = expect(&mut socket, "the assignment", |f| {
        matches!(f, platform_frame::Frame::Assign(_))
    })
    .await;
    send(
        &mut socket,
        worker_frame::Frame::CommandAck(v1::CommandAck {
            command_ids: vec![command_id],
        }),
    )
    .await;

    let backfilled = |seq, item: &str, kind: &str, text: &str| v1::Event {
        seq,
        agent_id: "lead".to_owned(),
        kind: kind.to_owned(),
        item_id: item.to_owned(),
        payload_json: serde_json::to_vec(&json!({ "text": text })).unwrap(),
        backfilled: true,
        ..v1::Event::default()
    };
    send(
        &mut socket,
        worker_frame::Frame::EventBatch(v1::EventBatch {
            run_id: run_id.clone(),
            attempt: 1,
            events: vec![event(1, "live")],
        }),
    )
    .await;
    assert_eq!(
        acked(
            &expect(&mut socket, "an ack", |f| acked(f).is_some())
                .await
                .1
        ),
        Some(1)
    );
    send(
        &mut socket,
        worker_frame::Frame::EventBatch(v1::EventBatch {
            run_id: run_id.clone(),
            attempt: 1,
            events: vec![
                backfilled(2, "item-1", "message", "live again"),
                backfilled(3, "item-9", "message", "missed"),
                backfilled(4, "item-9", "message", "missed again"),
            ],
        }),
    )
    .await;
    assert_eq!(
        acked(
            &expect(&mut socket, "an ack", |f| acked(f).is_some())
                .await
                .1
        ),
        Some(4),
        "refused events are acknowledged"
    );
    let events = transcript(&platform, &company).await;
    assert_eq!(said(&events), ["live", "missed"]);
    served.stop().await;
    test.drop().await;
}

/// US-20.1, platform side of WP-23: the run assignment compiles the run's context and records it
/// on the attempt, the bundle travels to the worker byte for byte, the lead's instructions are
/// exactly the lead's delivered text (always rules, then the index naming `rule_read`), and an
/// index rule's text is served on demand by the worker's `rule_read` from the same bundle.
#[tokio::test(flavor = "multi_thread")]
async fn us_20_1_the_lead_receives_exactly_the_compiled_context() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let company = company(&test, "delta", "DLT", "show the context").await;
    let platform = test.platform.clone();
    for (key, mode, body) in [
        ("style", "always", "CANARY-ALWAYS-STYLE: write plainly."),
        ("deploy", "index", "CANARY-INDEX-DEPLOY: deploy with care."),
    ] {
        call(
            &platform,
            &company.org,
            "rule.upsert",
            json!({ "owner_type": "team", "team_id": company.team, "key": key,
                "description": format!("How to {key}"), "load_mode": mode, "body": body }),
        )
        .await;
    }
    let addr = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    let served = serve(&platform, addr).await;
    let worker = real_worker(&platform, &company.org, &format!("http://{addr}")).await;
    connected(&test, &company, worker.id).await;

    let run = start(&platform, &company, &AnyOnlineWorker).await;
    ended(&platform, &company).await;
    let mut tenant = test
        .database()
        .begin_tenant(company.org.id.uuid())
        .await
        .unwrap();
    let recorded = gremlet_ops::context::recorded_context(&mut tenant, run, 1)
        .await
        .unwrap()
        .expect("the attempt records its context");
    drop(tenant);
    let lead = recorded.bundle.agent(LEAD).unwrap();
    let said = said(&transcript(&platform, &company).await);
    assert_eq!(
        said[0],
        lead.delivered_text(),
        "the lead received the compiled text"
    );
    assert!(said[0].contains("CANARY-ALWAYS-STYLE"));
    assert!(said[0].contains("- `deploy`: How to deploy"));
    assert!(!said[0].contains("CANARY-INDEX-DEPLOY"));
    assert!(
        said[1].contains("CANARY-INDEX-DEPLOY: deploy with care."),
        "rule_read served the index rule: {}",
        said[1]
    );
    drop(worker);
    served.stop().await;
    test.drop().await;
}

/// US-20.5 (D69, AGT-22, RUN-18), and the platform side of US-20.4: the stub harness compacts
/// the session and drops the standing context. The transcript records the compaction with the
/// sizes the harness reported and counts it on the run; the adapter finds the always text gone,
/// steers it again with the restore text, and records `context.restored` naming the bundle's
/// hash; the lead's next turn has both, and the restore text points it to the issue's plan and
/// the team's memory.
#[tokio::test(flavor = "multi_thread")]
async fn us_20_5_after_a_compaction_the_standing_context_is_delivered_again() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let company = company(&test, "omega", "OMG", "compaction check").await;
    let platform = test.platform.clone();
    let addr = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    let served = serve(&platform, addr).await;
    let worker = real_worker(&platform, &company.org, &format!("http://{addr}")).await;
    connected(&test, &company, worker.id).await;

    let run = start(&platform, &company, &AnyOnlineWorker).await;
    ended(&platform, &company).await;
    let mut tenant = test
        .database()
        .begin_tenant(company.org.id.uuid())
        .await
        .unwrap();
    let recorded = gremlet_ops::context::recorded_context(&mut tenant, run, 1)
        .await
        .unwrap()
        .expect("the attempt records its context");
    drop(tenant);
    let hash: String = recorded.hash.iter().map(|b| format!("{b:02x}")).collect();
    let events = transcript(&platform, &company).await;
    let compactions: Vec<&Value> = events
        .iter()
        .filter(|e| e["kind"] == "compaction")
        .collect();
    assert_eq!(compactions.len(), 1, "{events:#?}");
    assert_eq!(compactions[0]["payload"]["trigger"], "auto");
    assert!(compactions[0]["payload"]["tokens_before"].as_u64().unwrap() > 0);
    let restored: Vec<&Value> = events
        .iter()
        .filter(|e| e["kind"] == "context.restored")
        .collect();
    assert_eq!(restored.len(), 1, "{events:#?}");
    assert_eq!(restored[0]["payload"]["hash"], hash.as_str());
    assert_eq!(restored[0]["payload"]["outcome"], "redelivered");
    let said = said(&events);
    let after = said.last().unwrap();
    let lead = recorded.bundle.agent(LEAD).unwrap();
    assert!(
        after.contains(&lead.always_text),
        "the always text is in force again: {after}"
    );
    assert!(
        after.contains(gremlet_core::context::COMPACTED_NOTICE),
        "the restore text points to the plan and the memory: {after}"
    );
    assert_eq!(
        run_of(&platform, &company.org, &company.issue.to_string()).await["compactions"],
        1
    );
    drop(worker);
    served.stop().await;
    test.drop().await;
}

/// Sends a deploy prompt for attempt 1 of a run and returns the platform's decision on it.
async fn deploy_prompt(socket: &mut Raw, run_id: &str, request: &str) -> v1::PermissionDecision {
    send(
        socket,
        worker_frame::Frame::PermissionRequest(v1::PermissionRequest {
            run_id: run_id.to_owned(),
            attempt: 1,
            request_id: request.to_owned(),
            agent_id: "lead".to_owned(),
            tool: "shell".to_owned(),
            input_json: br#"{"command": "./deploy.sh production"}"#.to_vec(),
        }),
    )
    .await;
    let (_, frame) = expect(
        socket,
        "the permission decision",
        |f| matches!(f, platform_frame::Frame::PermissionDecision(d) if d.request_id == request),
    )
    .await;
    let platform_frame::Frame::PermissionDecision(decision) = frame else {
        unreachable!()
    };
    decision
}

/// US-17.4: a harness prompt that reaches the platform, here an external deploy, is stored as a
/// pending approval and denied with what to do; the same prompt again adds no second card.
/// Approved, the identical call is allowed exactly once, and each prompt records who decided it.
#[tokio::test]
async fn us_17_4_an_external_action_waits_for_approval_and_is_then_allowed_once() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let company = company(&test, "alpha", "ALP", "Ship it").await;
    let platform = test.platform.clone();
    let addr = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    let served = serve(&platform, addr).await;
    let hand = HandWorker::enroll(&platform, &company.org, addr, 7).await;
    let (mut socket, _) = hand.connect(Vec::new()).await;
    connected(&test, &company, hand.id).await;
    let run_id = start(&platform, &company, &AnyOnlineWorker)
        .await
        .to_string();
    let (command_id, _) = expect(&mut socket, "the assignment", |f| {
        matches!(f, platform_frame::Frame::Assign(_))
    })
    .await;
    send(
        &mut socket,
        worker_frame::Frame::CommandAck(v1::CommandAck {
            command_ids: vec![command_id],
        }),
    )
    .await;
    let issue = json!({ "issue": company.issue.to_string() });

    let first = deploy_prompt(&mut socket, &run_id, "perm-1").await;
    assert!(!first.allow);
    for says in [
        "./deploy.sh production",
        "must approve",
        "Do not try another",
        "End your turn",
    ] {
        assert!(first.message.contains(says), "{says}: {}", first.message);
    }
    let second = deploy_prompt(&mut socket, &run_id, "perm-2").await;
    assert!(!second.allow, "still waiting");
    let pending = call(&platform, &company.org, "approval.list", issue.clone()).await;
    let pending = pending["items"].as_array().unwrap();
    assert_eq!(
        pending.len(),
        1,
        "the same prompt adds no second card: {pending:?}"
    );
    assert_eq!(pending[0]["gate"], "harness_permission");
    assert_eq!(pending[0]["operation"], "shell");
    assert_eq!(
        pending[0]["arguments"],
        json!({ "command": "./deploy.sh production" })
    );
    let waits = call(&platform, &company.org, "wait.list", issue.clone()).await;
    assert_eq!(waits["items"][0]["kind"], "approval");

    let approved = call(
        &platform,
        &company.org,
        "approval.decide",
        json!({ "id": pending[0]["id"], "decision": "approve" }),
    )
    .await;
    assert_eq!(approved["state"], "approved");
    let allowed = deploy_prompt(&mut socket, &run_id, "perm-3").await;
    assert!(allowed.allow, "{}", allowed.message);
    assert!(
        allowed.message.contains("Allowed once"),
        "{}",
        allowed.message
    );
    let again = deploy_prompt(&mut socket, &run_id, "perm-4").await;
    assert!(!again.allow, "an approval allows one call");
    let listed = call(&platform, &company.org, "approval.list", issue).await;
    let states: Vec<Value> = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|approval| approval["state"].clone())
        .collect();
    assert_eq!(states, [json!("pending"), json!("executed")]);

    let mut tenant = test
        .database()
        .begin_tenant(company.org.id.uuid())
        .await
        .unwrap();
    let decided: Vec<(String, bool, String)> = sqlx::query_as(
        "SELECT request_id, allow, decided_by FROM run_permission_request ORDER BY request_id",
    )
    .fetch_all(tenant.connection())
    .await
    .unwrap();
    let owner = company.org.principal.member_id().to_string();
    assert_eq!(
        decided,
        [
            ("perm-1".to_owned(), false, "gate".to_owned()),
            ("perm-2".to_owned(), false, "gate".to_owned()),
            ("perm-3".to_owned(), true, owner),
            ("perm-4".to_owned(), false, "gate".to_owned()),
        ],
        "every prompt is recorded with who decided it"
    );
    drop(tenant);
    let _ = socket.close(None).await;
    served.stop().await;
}

/// Whether this machine can start workspace containers: Linux with Docker and the workspace
/// image. Without them the test says it was skipped, and fails where `GREMLET_DOCKER_TESTS` is
/// `required` (`just test` sets it on Linux with Docker).
async fn docker(test: &str) -> bool {
    let why = if cfg!(target_os = "linux") {
        match gremlet_worker::probe_docker(&ContainerConfig::default()).await {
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

/// US-06.3 and section 7.3: a run on a shared worker goes through the real orchestrator, gateway,
/// and worker with the stub harness in a container, and ends finished. The worker announces
/// `runtime.container.v1`, the platform tells it it is shared, and the harness's shell sees the
/// workspace at `/workspace`, its own home, and no Docker socket.
#[tokio::test(flavor = "multi_thread")]
async fn us_06_3_a_run_on_a_shared_worker_runs_in_a_container_and_finishes() {
    if !docker("us_06_3_a_run_on_a_shared_worker_runs_in_a_container_and_finishes").await {
        return;
    }
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let company = company(&test, "contained", "CON", "where am i").await;
    let platform = test.platform.clone();
    let addr = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    let _served = serve(&platform, addr).await;
    let worker = container_worker(
        &enrollment_token(&platform, &company.org).await,
        &format!("http://{addr}"),
        ContainerConfig::default(),
    )
    .await;
    connected(&test, &company, worker.id).await;
    let mut tenant = test
        .database()
        .begin_tenant(company.org.id.uuid())
        .await
        .unwrap();
    let (owner, features): (Option<uuid::Uuid>, Vec<String>) =
        sqlx::query_as("SELECT owner_member_id, features FROM worker WHERE id = $1")
            .bind(worker.id.uuid())
            .fetch_one(tenant.connection())
            .await
            .unwrap();
    drop(tenant);
    assert_eq!(owner, None, "an enrolled worker is shared");
    assert!(
        features.iter().any(|f| f == "runtime.container.v1"),
        "{features:?}"
    );

    start(&platform, &company, &AnyOnlineWorker).await;
    let run = ended(&platform, &company).await;
    assert_eq!(run["outcome"], "finished", "{run}");
    let events = transcript(&platform, &company).await;
    assert_complete(&events);
    assert_eq!(said(&events), ["contained"]);
    let output = events
        .iter()
        .find(|e| e["kind"] == "tool.result")
        .map(|e| {
            e["payload"]["output"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .unwrap();
    assert!(output.contains("home=/home/gremlet"), "{output}");
    assert!(output.contains("pwd=/workspace"), "{output}");
    assert!(output.contains("no-docker-socket"), "{output}");
    assert!(
        worker.dir.path().join("runs").join("shared").exists(),
        "the worker remembers it is shared"
    );
}

/// US-15.4, the release: once its issue closes, the issue's workspace is released on the worker
/// that holds it, through the real orchestrator, gateway, and worker.
#[tokio::test(flavor = "multi_thread")]
async fn us_15_4_a_closed_issue_s_workspace_is_released_on_its_worker() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let company = company(&test, "echo", "ECH", "Do the work").await;
    let platform = test.platform.clone();
    let addr = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    let served = serve(&platform, addr).await;
    let worker = real_worker(&platform, &company.org, &format!("http://{addr}")).await;
    connected(&test, &company, worker.id).await;

    start(&platform, &company, &AnyOnlineWorker).await;
    ended(&platform, &company).await;
    let workspace = worker
        .dir
        .path()
        .join("runs")
        .join("ws")
        .join(company.issue.to_string());
    assert!(
        workspace.exists(),
        "the run's workspace stays while the issue is open"
    );

    call(
        &platform,
        &company.org,
        "issue.update",
        json!({ "issue": company.issue.to_string(), "status": "done" }),
    )
    .await;
    eventually("the workspace to be released", || async {
        (!workspace.exists()).then_some(())
    })
    .await;
    drop(worker);
    served.stop().await;
    test.drop().await;
}

/// US-15.4, the release while a run is live: closing the issue stops the run, and the workspace
/// is released only once the run has ended, never under it.
#[tokio::test]
async fn us_15_4_a_workspace_is_released_after_the_closed_issue_s_run_ends() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let company = company(&test, "foxtrot", "FOX", "Keep working").await;
    let platform = test.platform.clone();
    let addr = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    let served = serve(&platform, addr).await;
    let hand = HandWorker::enroll(&platform, &company.org, addr, 7).await;
    let (mut socket, _) = hand.connect(Vec::new()).await;
    connected(&test, &company, hand.id).await;
    let run_id = start(&platform, &company, &AnyOnlineWorker)
        .await
        .to_string();
    expect(&mut socket, "the assignment", |f| {
        matches!(f, platform_frame::Frame::Assign(_))
    })
    .await;

    call(
        &platform,
        &company.org,
        "issue.update",
        json!({ "issue": company.issue.to_string(), "status": "canceled" }),
    )
    .await;
    orchestrate(&platform, &company, &AnyOnlineWorker).await;
    let (_, cancel) = expect(&mut socket, "the cancel", |f| {
        matches!(
            f,
            platform_frame::Frame::Cancel(_) | platform_frame::Frame::WorkspaceCommand(_)
        )
    })
    .await;
    assert!(
        matches!(cancel, platform_frame::Frame::Cancel(_)),
        "the run is stopped before its workspace is released: {cancel:?}"
    );

    let credential = platform
        .worker_store()
        .credential(hand.id)
        .await
        .unwrap()
        .unwrap();
    platform
        .worker_status(
            &credential,
            &StatusReport {
                run_id,
                attempt: 1,
                phase: ReportedPhase::Ended,
                end: Some(EndReport {
                    reason: "interrupted".to_owned(),
                    ..EndReport::default()
                }),
                reason: String::new(),
                blocked_reason: None,
                disk: Value::Null,
            },
        )
        .await
        .unwrap();
    orchestrate(&platform, &company, &AnyOnlineWorker).await;
    let (_, release) = expect(&mut socket, "the release", |f| {
        matches!(f, platform_frame::Frame::WorkspaceCommand(_))
    })
    .await;
    let platform_frame::Frame::WorkspaceCommand(release) = release else {
        unreachable!()
    };
    assert_eq!(release.workspace_id, company.issue.to_string());
    assert_eq!(release.action(), v1::WorkspaceAction::Destroy);
    let _ = socket.close(None).await;
    served.stop().await;
    test.drop().await;
}

/// US-11.3, through the gateway: a team outside the addressee of the repository's own
/// instruction files gets a workspace without a checkout, and the run's start says why. The
/// repository's remote does not exist, so a checkout would fail the run.
#[tokio::test(flavor = "multi_thread")]
async fn us_11_3_a_team_outside_the_native_files_addressee_runs_without_a_checkout() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let company = company(&test, "echo", "ECH", "look around").await;
    let platform = test.platform.clone();
    let team = call(
        &platform,
        &company.org,
        "team.get",
        json!({ "team_id": company.team }),
    )
    .await;
    call(
        &platform,
        &company.org,
        "project_repository.add",
        json!({ "project_id": team["project_id"], "provider": "git",
            "remote_url": "https://git.invalid/never-cloned.git" }),
    )
    .await;
    call(
        &platform,
        &company.org,
        "team.update",
        json!({ "team_id": company.team, "disciplines": ["management"] }),
    )
    .await;
    let addr = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    let served = serve(&platform, addr).await;
    let worker = real_worker(&platform, &company.org, &format!("http://{addr}")).await;
    connected(&test, &company, worker.id).await;

    start(&platform, &company, &AnyOnlineWorker).await;
    ended(&platform, &company).await;
    let events = transcript(&platform, &company).await;
    let started = events
        .iter()
        .find(|e| e["kind"] == "run.started")
        .expect("the run started");
    let notice = started["payload"]["without_checkout"]
        .as_str()
        .unwrap_or_default();
    assert!(notice.contains("without a checkout"), "{started}");
    assert_eq!(
        said(&events),
        ["looked"],
        "the run worked in a plain directory"
    );
    drop(worker);
    served.stop().await;
    test.drop().await;
}

/// US-09.2: the development team the built-in template creates has write access to the
/// project's repository and the management team has none, so the management team's run gets no
/// checkout and no copy of the repository to read — whatever the project's instruction addressee
/// says. The workspace the worker makes for that run is not a checkout.
#[tokio::test(flavor = "multi_thread")]
async fn us_09_2_the_built_in_templates_management_team_works_without_a_checkout() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("hotel", "HTL").await;
    let platform = test.platform.clone();
    let project = call(
        &platform,
        &org,
        "project.create",
        json!({ "name": "Runs", "key": "RUN" }),
    )
    .await;
    call(
        &platform,
        &org,
        "project_repository.add",
        json!({ "project_id": project["id"], "provider": "git",
            "remote_url": "https://git.invalid/never-cloned.git" }),
    )
    .await;
    let placement = json!({ "template": "gremlet", "project_id": project["id"] });
    let preview = call(
        &platform,
        &org,
        "template.instantiate_preview",
        placement.clone(),
    )
    .await;
    let mut instantiate = placement;
    instantiate["preview_hash"] = preview["hash"].clone();
    let made = call(&platform, &org, "template.instantiate", instantiate).await;
    assert_eq!(
        made["teams"][0]["repo_access"], "none",
        "the template's management team reads none of the repository: {made}"
    );
    assert_eq!(
        made["teams"][1]["repo_access"], "write",
        "the template's development team writes to it: {made}"
    );
    for harness in ["claude_code", "codex"] {
        call(
            &platform,
            &org,
            "organization_key.set",
            json!({ "harness": harness, "api_key": "sk-test-not-a-real-key" }),
        )
        .await;
    }
    let issue = call(
        &platform,
        &org,
        "issue.create",
        json!({ "title": "look around", "project_id": project["id"] }),
    )
    .await;
    let company = Company {
        org,
        team: made["teams"][0]["id"].as_str().unwrap().parse().unwrap(),
        issue: issue["id"].as_str().unwrap().parse().unwrap(),
    };
    let addr = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    let served = serve(&platform, addr).await;
    let worker = real_worker(&platform, &company.org, &format!("http://{addr}")).await;
    connected(&test, &company, worker.id).await;

    start(&platform, &company, &AnyOnlineWorker).await;
    ended(&platform, &company).await;
    let events = transcript(&platform, &company).await;
    let started = events
        .iter()
        .find(|e| e["kind"] == "run.started")
        .expect("the run started");
    let notice = started["payload"]["without_checkout"]
        .as_str()
        .unwrap_or_default();
    assert!(notice.contains("no repository access"), "{started}");
    assert_eq!(
        said(&events),
        ["looked"],
        "the run worked in a plain directory"
    );
    let runs = worker.dir.path().join("runs");
    let made = std::fs::read_dir(&runs)
        .map(|entries| entries.flatten().count())
        .unwrap_or_default();
    assert!(
        made > 0,
        "the worker made its run directories under {runs:?}"
    );
    assert!(
        checkouts(&runs).is_empty(),
        "the workspace the worker made is not a checkout"
    );

    drop(worker);
    served.stop().await;
    test.drop().await;
}

/// Architecture section 7.7 (W6) through the gateway: before a move, the target worker is asked
/// to fetch the project's repository. The real worker fetches it into its mirror in the shape the
/// policy names, without making a workspace, and acknowledges the command; its heartbeat reports
/// the copy, and the prefetch reads as current, so a move can cut over to it.
#[tokio::test(flavor = "multi_thread")]
async fn a_target_worker_fetches_the_projects_repository_before_a_move() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let platform = test.platform.clone();
    let org = test.organization("golf", "GLF").await;
    let scratch = tempfile::tempdir().unwrap();
    let source = scratch.path().join("app");
    std::fs::create_dir_all(&source).unwrap();
    git(&source, &["init", "--quiet", "-b", "main"]);
    std::fs::write(source.join("README.md"), "readme\n").unwrap();
    git(&source, &["add", "--all"]);
    git(&source, &["commit", "--quiet", "-m", "first"]);
    let url = format!("file://{}", source.display());
    let project = call(
        &platform,
        &org,
        "project.create",
        json!({ "name": "Moves", "key": "MOV", "repository": {
            "provider": "git", "remote_url": url, "default_branch": "main" } }),
    )
    .await;
    let addr = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    let served = serve(&platform, addr).await;
    let worker = real_worker(&platform, &org, &format!("http://{addr}")).await;
    call(
        &platform,
        &org,
        "workspace_policy.set",
        json!({ "project_id": project["id"], "worker_id": worker.id, "fetch": "full" }),
    )
    .await;
    let input = json!({ "project_id": project["id"], "worker_id": worker.id });
    let current = eventually("the target worker to hold the repository", || {
        let (platform, org, input) = (platform.clone(), &org, input.clone());
        async move {
            let prefetch = platform
                .call(
                    org.principal.clone(),
                    Via::Api,
                    "worker_repository.prefetch",
                    input,
                )
                .await
                .ok()?;
            (prefetch["current"] == true).then_some(prefetch)
        }
    })
    .await;
    assert_eq!(current["repositories"][0]["fetch"], "full", "{current}");
    assert!(current["fetched_at"].is_string(), "{current}");
    assert!(current["repositories"][0]["size_bytes"].as_u64().unwrap() > 0);

    let root = worker.dir.path().join("runs");
    let mirrors: Vec<PathBuf> = std::fs::read_dir(root.join("repos"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(mirrors.len(), 1);
    assert_eq!(
        git(&mirrors[0], &["rev-parse", "refs/remotes/origin/main"]),
        git(&source, &["rev-parse", "HEAD"])
    );
    assert!(
        git(&mirrors[0], &["config", "--get-all", "remote.origin.fetch"])
            .contains("refs/remotes/origin"),
        "the mirror keeps the remote's branches as remote-tracking refs"
    );
    assert!(!root.join("ws").exists(), "a prefetch makes no workspace");
    drop(worker);
    served.stop().await;
    test.drop().await;
}

/// US-08.5 and TMW-147 (threat model H3, H4, M3): a project secret reaches the workspace as an
/// environment variable and an issue secret of the same name overrides it. Neither value, nor the
/// organization's key, comes back to a client: the run's shell prints all three, and the
/// transcript carries `[secret NAME]` in their place. A name the worker or a harness relies on is
/// refused when the secret is set.
#[tokio::test(flavor = "multi_thread")]
async fn us_08_5_a_project_secret_reaches_the_workspace_and_never_comes_back_in_plain_text() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let company = company(&test, "secrets", "SEC", "show the secret").await;
    let platform = test.platform.clone();
    let issue = call(
        &platform,
        &company.org,
        "issue.get",
        json!({ "issue": company.issue.to_string() }),
    )
    .await;
    let project = issue["project_id"].clone();
    let (project_value, issue_value) = ("project-value-0001", "issue-value-0000000002");
    call(
        &platform,
        &company.org,
        "secret.set",
        json!({ "name": "DEPLOY_TOKEN", "value": project_value, "project_id": project }),
    )
    .await;
    call(
        &platform,
        &company.org,
        "secret.set",
        json!({ "name": "DEPLOY_TOKEN", "value": issue_value, "issue_id": company.issue.to_string() }),
    )
    .await;
    for name in [
        "OPENAI_BASE_URL",
        "GIT_CONFIG_COUNT",
        "LD_PRELOAD",
        "CODEX_HOME",
    ] {
        let refused = platform
            .call(
                company.org.principal.clone(),
                Via::Api,
                "secret.set",
                json!({ "name": name, "value": "redirected-value", "project_id": project }),
            )
            .await;
        assert!(
            refused
                .as_ref()
                .is_err_and(|error| error.to_string().contains(name)),
            "{name}: {refused:?}"
        );
    }

    let addr = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    let served = serve(&platform, addr).await;
    let worker = real_worker(&platform, &company.org, &format!("http://{addr}")).await;
    connected(&test, &company, worker.id).await;
    start(&platform, &company, &AnyOnlineWorker).await;
    let run = ended(&platform, &company).await;
    assert_eq!(run["outcome"], "finished", "{run}");
    let events = transcript(&platform, &company).await;
    assert_eq!(said(&events), ["shown"]);
    let output = events
        .iter()
        .find(|e| e["kind"] == "tool.result")
        .and_then(|e| e["payload"]["output"].as_str())
        .unwrap_or_default()
        .to_owned();
    assert!(
        output.contains(&format!(
            "token=[secret DEPLOY_TOKEN] length={}",
            issue_value.len()
        )),
        "the issue's value reached the shell and was scrubbed: {output}"
    );
    assert!(output.contains("key=[secret api-key]"), "{output}");
    let everything = serde_json::to_string(&events).unwrap();
    for value in [project_value, issue_value, "sk-test-not-a-real-key"] {
        assert!(!everything.contains(value), "{value} is in the transcript");
    }
    drop(worker);
    served.stop().await;
    test.drop().await;
}

/// US-17.2: a secret a person gives in an ask is stored, refused when too short to scrub, and
/// reaches the run the answer wakes as an environment variable. The resumed run's shell prints
/// it and its lead says it in a message the harness streams in two pieces, cut inside the value;
/// neither the live pieces, the stored transcript, nor any response carries it.
#[tokio::test(flavor = "multi_thread")]
async fn us_17_2_a_secret_given_in_an_ask_reaches_the_resumed_run_and_never_comes_back() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let company = company(&test, "asked", "ASK", "needs the cache password").await;
    let platform = test.platform.clone();
    let mut live = platform.runs().live();
    let streamed = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let collected = streamed.clone();
    let listener = tokio::spawn(async move {
        while let Ok(delta) = live.recv().await {
            collected.lock().unwrap().push(delta.text);
        }
    });
    let addr = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    let served = serve(&platform, addr).await;
    let worker = real_worker(&platform, &company.org, &format!("http://{addr}")).await;
    connected(&test, &company, worker.id).await;
    let first = start(&platform, &company, &AnyOnlineWorker).await;
    let asked = ended(&platform, &company).await;
    assert_eq!(
        asked["outcome"], "needs_you",
        "the first run waits on the ask: {asked}"
    );
    let issue = company.issue.to_string();
    let asks = call(
        &platform,
        &company.org,
        "ask.list",
        json!({ "issue": issue }),
    )
    .await;
    let ask = asks["items"][0]["id"].clone();
    assert_eq!(asks["items"][0]["kind"], "secret", "{asks}");

    let short = platform
        .call(
            company.org.principal.clone(),
            Via::Api,
            "ask.answer",
            json!({ "id": ask, "secret": "1234567" }),
        )
        .await
        .expect_err("a secret too short to scrub is refused");
    assert!(short.message.contains("at least 8 bytes"), "{short}");
    let value = "ask-marker-0123456789";
    let answered = call(
        &platform,
        &company.org,
        "ask.answer",
        json!({ "id": ask, "secret": value }),
    )
    .await;
    orchestrate(&platform, &company, &AnyOnlineWorker).await;
    let resumed = eventually("the run the answer wakes to end", || async {
        let runs = session(&platform, &company).await;
        runs["runs"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|run| run["id"] != json!(first.to_string()) && run["state"] == "ended")
            .cloned()
    })
    .await;
    assert_eq!(resumed["outcome"], "finished", "{resumed}");

    let events = transcript(&platform, &company).await;
    let output = events
        .iter()
        .filter(|e| e["kind"] == "tool.result")
        .filter_map(|e| e["payload"]["output"].as_str())
        .collect::<String>();
    assert!(
        output.contains(&format!(
            "password=[secret CACHE_PASSWORD] length={}",
            value.len()
        )),
        "the answer reached the resumed run's shell and was scrubbed: {output}"
    );
    assert!(
        said(&events)
            .contains(&"the password is [secret CACHE_PASSWORD], so the cache opens".to_owned()),
        "{:?}",
        said(&events)
    );
    let pieces = eventually("the message's live pieces", || async {
        let pieces = streamed.lock().unwrap().concat();
        pieces.contains("so the cache opens").then_some(pieces)
    })
    .await;
    assert!(
        pieces.contains("the password is [secret CACHE_PASSWORD], so the cache opens"),
        "the live pieces carry the whole message, scrubbed: {pieces}"
    );
    let mut seen = vec![
        answered.to_string(),
        pieces,
        serde_json::to_string(&events).unwrap(),
        session(&platform, &company).await.to_string(),
        call(&platform, &company.org, "ask.get", json!({ "id": ask }))
            .await
            .to_string(),
        call(&platform, &company.org, "ask.list", json!({}))
            .await
            .to_string(),
        call(
            &platform,
            &company.org,
            "issue.get",
            json!({ "issue": issue }),
        )
        .await
        .to_string(),
        call(
            &platform,
            &company.org,
            "secret.list",
            json!({ "issue_id": issue }),
        )
        .await
        .to_string(),
    ];
    let stored: Vec<String> = sqlx::query_scalar("SELECT payload::text FROM transcript_event")
        .fetch_all(test.database().pool())
        .await
        .unwrap();
    assert!(!stored.is_empty());
    seen.extend(stored);
    for text in seen {
        assert!(!text.contains(value), "the value came back: {text}");
    }
    listener.abort();
    drop(worker);
    served.stop().await;
    test.drop().await;
}

fn tool_outputs(events: &[Value]) -> String {
    events
        .iter()
        .filter(|event| event["kind"] == "tool.result")
        .map(|event| event["payload"].to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

/// H6: what a run reaches when a plain member, Mia, hands her issue to the owner and assigns it
/// to a team. The owner keeps a private project with VLT-1, and the only worker is the owner's
/// personal one.
struct Handed {
    handed: Result<Value, gremlet_core::Error>,
    run: Value,
    events: Vec<Value>,
}

async fn handed_to_the_owner(test: &TestPlatform, slug: &str, prefix: &str) -> Handed {
    let company = company(test, slug, prefix, "unused").await;
    let platform = test.platform.clone();
    let owner = company.org.principal.member_id();
    let vault = call(
        &platform,
        &company.org,
        "project.create",
        json!({ "name": "Vault", "key": "VLT", "visibility": "private" }),
    )
    .await;
    call(
        &platform,
        &company.org,
        "issue.create",
        json!({ "title": "Launch codes", "description": "the-private-text-123",
            "project_id": vault["id"] }),
    )
    .await;
    let (user_id, member_id) = (
        gremlet_core::id::UserId::new(),
        gremlet_core::id::MemberId::new(),
    );
    let system = test.database().system();
    system
        .create_user(user_id.uuid(), "mia@example.com", "Mia", None)
        .await
        .unwrap();
    system
        .add_member(
            member_id.uuid(),
            company.org.id.uuid(),
            user_id.uuid(),
            "member",
        )
        .await
        .unwrap();
    let mia = gremlet_core::principal::Principal::Member {
        org_id: company.org.id,
        member_id,
        user_id,
        role: gremlet_core::model::Role::Member,
    };
    let as_mia = |name: &'static str, input: Value| {
        let (platform, mia) = (platform.clone(), mia.clone());
        async move { platform.call(mia, Via::Api, name, input).await }
    };
    let project = call(
        &platform,
        &company.org,
        "issue.get",
        json!({ "issue": company.issue.to_string() }),
    )
    .await["project_id"]
        .clone();
    let issue = as_mia(
        "issue.create",
        json!({ "title": "reach for the owner's project", "project_id": project }),
    )
    .await
    .unwrap();
    let handed = as_mia(
        "issue.update",
        json!({ "issue": issue["id"], "responsible_member_id": owner }),
    )
    .await;

    let addr = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    let served = serve(&platform, addr).await;
    let worker = real_worker(&platform, &company.org, &format!("http://{addr}")).await;
    connected(test, &company, worker.id).await;
    as_mia(
        "issue.assign",
        json!({ "issue": issue["id"], "team_id": company.team }),
    )
    .await
    .unwrap();
    orchestrate(&platform, &company, &AnyOnlineWorker).await;
    let run = eventually("the run to end or be blocked", || async {
        let session = call(
            &platform,
            &company.org,
            "issue.session",
            json!({ "issue": issue["id"] }),
        )
        .await;
        let run = session["runs"][0].clone();
        (run["state"] == "ended" || run["blocked_reason"].is_string()).then_some(run)
    })
    .await;
    let events = call(
        &platform,
        &company.org,
        "issue.transcript",
        json!({ "issue": issue["id"], "limit": 1000 }),
    )
    .await["items"]
        .as_array()
        .unwrap()
        .clone();
    drop(worker);
    served.stop().await;
    Handed {
        handed,
        run,
        events,
    }
}

/// H6 (shape B): Mia hands her issue to the owner, and the run that acts for the owner still
/// gets NotFound for VLT-1: a team reads with its own sight, never the owner's private reach.
#[tokio::test(flavor = "multi_thread")]
async fn h6_a_run_handed_to_the_owner_does_not_read_the_owners_private_project() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let handed = handed_to_the_owner(&test, "handed", "HND").await;
    assert!(handed.handed.is_ok(), "{:?}", handed.handed);
    assert_eq!(handed.run["outcome"], "finished", "{}", handed.run);
    let outputs = tool_outputs(&handed.events);
    assert!(
        outputs.contains("no issue has this id or key"),
        "the run gets NotFound for VLT-1: {outputs}"
    );
    let everything = serde_json::to_string(&handed.events).unwrap();
    assert!(!everything.contains("the-private-text-123"), "{everything}");
    test.drop().await;
}

/// US-10.2: there is no silent fallback. A harness that runs a model other than the one the team
/// set is stopped, and the run ends naming the cause, instead of the platform carrying on with
/// whatever model the harness chose for itself.
#[tokio::test(flavor = "multi_thread")]
async fn us_10_2_a_run_whose_harness_reports_another_model_ends_instead_of_falling_back() {
    const SUBSTITUTED: &str = r#"{
  "report_model": "some-other-model",
  "lead": [
    {"when": "look around", "steps": [{"do": "say", "text": "looked"}]}
  ],
  "subagents": []
}"#;
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let company = company(&test, "substitute", "SUB", "look around").await;
    let platform = test.platform.clone();
    let addr = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    let served = serve(&platform, addr).await;
    let worker = real_worker_with_sessions(
        &platform,
        &company.org,
        &format!("http://{addr}"),
        false,
        SUBSTITUTED,
    )
    .await;
    connected(&test, &company, worker.id).await;

    start(&platform, &company, &AnyOnlineWorker).await;
    let run = ended(&platform, &company).await;
    assert_eq!(run["outcome"], "failed", "{run}");
    let detail = run["outcome_detail"].as_str().unwrap_or_default();
    assert!(
        detail.contains("some-other-model") && detail.contains("stub-lead"),
        "{run}"
    );
    let events = transcript(&platform, &company).await;
    let notice = events
        .iter()
        .find(|event| event["payload"]["code"] == "model_unavailable")
        .unwrap_or_else(|| panic!("the run says why it stopped: {events:#?}"));
    let text = notice["payload"]["text"].as_str().unwrap_or_default();
    assert!(text.contains("some-other-model"), "{notice}");
    assert!(text.contains("stub-lead"), "{notice}");
    drop(worker);
    served.stop().await;
    test.drop().await;
}

/// US-10.2: an issue that sets its own model runs on it. The stub reports the model it was
/// started with, so a finished run whose usage names the issue's model shows the override
/// reached the harness and that the launch check held the run to that model, not the team's.
#[tokio::test(flavor = "multi_thread")]
async fn us_10_2_an_issue_runs_on_the_model_it_sets() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let company = company(&test, "override", "OVR", "look around").await;
    let platform = test.platform.clone();
    call(
        &platform,
        &company.org,
        "issue.assign",
        json!({ "issue": company.issue.to_string(), "team_id": company.team }),
    )
    .await;
    call(
        &platform,
        &company.org,
        "issue.update",
        json!({ "issue": company.issue.to_string(), "model": "openai/other-model" }),
    )
    .await;
    let addr = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    let served = serve(&platform, addr).await;
    let worker = real_worker(&platform, &company.org, &format!("http://{addr}")).await;
    connected(&test, &company, worker.id).await;

    start(&platform, &company, &AnyOnlineWorker).await;
    let run = ended(&platform, &company).await;
    assert_eq!(run["outcome"], "finished", "{run}");
    let events = transcript(&platform, &company).await;
    let models: Vec<String> = events
        .iter()
        .filter(|event| event["kind"] == "usage")
        .filter_map(|event| event["payload"]["model"].as_str().map(str::to_owned))
        .collect();
    assert!(
        !models.is_empty() && models.iter().all(|model| model == "openai/other-model"),
        "the harness ran the issue's model: {events:#?}"
    );
    drop(worker);
    served.stop().await;
    test.drop().await;
}
