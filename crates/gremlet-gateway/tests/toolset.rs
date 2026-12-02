//! The injected toolset end to end (architecture sections 3.7, 9.3, and 9.5, WP-18): the
//! orchestrator places a run through a gateway over Postgres on the real worker, whose stub
//! harness calls the Gremlet tools through `gremlet mcp-shim` and the workspace's socket; the
//! platform routes each call to its operation as the team. Test names carry the story and
//! acceptance test of docs/m1-specification.md section 4 whose platform side they check.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::future::Future;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use gremlet_core::id::{IssueId, WorkerId};
use gremlet_core::model::Via;
use gremlet_gateway::{Gateway, GatewayConfig};
use gremlet_harness::stub::StubAdapter;
use gremlet_ops::testing::{TestOrganization, TestPlatform};
use gremlet_ops::{AnyOnlineWorker, Platform};
use gremlet_worker::{KeyStore, RunOptions, StateDir, Supervisor, SupervisorConfig, Worker, pair};

/// How long any condition may take. Generous: CI runners are small and busy.
const WAIT: Duration = Duration::from_secs(60);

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

async fn call(platform: &Platform, org: &TestOrganization, name: &str, input: Value) -> Value {
    platform
        .call(org.principal.clone(), Via::Api, name, input)
        .await
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// A gateway serving run frames on its own listener; its address.
async fn serve(platform: &Arc<Platform>) -> (SocketAddr, Gateway, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let instance = platform.instance_id().await.unwrap().to_string();
    let mut config = GatewayConfig::new(instance, Some(format!("http://{addr}")));
    config.heartbeat_interval = Duration::from_millis(200);
    config.command_poll_interval = Duration::from_millis(200);
    config.pairing_poll_interval = Duration::from_millis(20);
    let gateway = Gateway::new(config, platform.worker_store()).with_runs(platform.clone());
    let router = gateway.router();
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (addr, gateway, task)
}

/// The real worker with its supervisor, running the stub harness with `script` for the codex
/// harness, with the API key account the platform assigns.
struct RealWorker {
    _dir: tempfile::TempDir,
    id: WorkerId,
    stop: CancellationToken,
}

impl Drop for RealWorker {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

/// A personal worker of the organization's owner, paired and confirmed, running attempts on the
/// host (a shared worker would run them only in containers, section 7.2).
async fn real_worker(
    platform: &Platform,
    org: &TestOrganization,
    origin: &str,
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
    call(
        platform,
        org,
        "worker_pairing.confirm",
        json!({ "code": code }),
    )
    .await;
    let registration = pairing.await.unwrap().unwrap();
    let root = dir.path().join("runs");
    let script_path = dir.path().join("script.json");
    std::fs::write(&script_path, script).unwrap();
    let path = std::env::var("PATH").unwrap_or_default();
    let config = SupervisorConfig::host(
        &root,
        gremlet_bin(),
        BTreeMap::from([("PATH".to_owned(), path)]),
    )
    .with_adapter(
        "codex",
        Arc::new(StubAdapter::new(stub_bin(), &script_path)),
    );
    let worker = Worker::load(
        state,
        RunOptions {
            reconnect_min: Duration::from_millis(50),
            reconnect_max: Duration::from_millis(300),
        },
    )
    .unwrap()
    .with_supervisor(Supervisor::new(config).unwrap());
    let stop = CancellationToken::new();
    tokio::spawn(worker.run(stop.clone()));
    RealWorker {
        _dir: dir,
        id: registration.worker_id.parse().unwrap(),
        stop,
    }
}

async fn online(test: &TestPlatform, org: &TestOrganization, worker: WorkerId) {
    eventually("the worker to be online", || async {
        let mut tenant = test.database().begin_tenant(org.id.uuid()).await.unwrap();
        let status: Option<String> = sqlx::query_scalar("SELECT status FROM worker WHERE id = $1")
            .bind(worker.uuid())
            .fetch_optional(tenant.connection())
            .await
            .unwrap();
        (status.as_deref() == Some("online")).then_some(())
    })
    .await;
}

async fn runs(platform: &Platform, org: &TestOrganization, issue: IssueId) -> Vec<Value> {
    call(
        platform,
        org,
        "run.list",
        json!({ "issue": issue.to_string() }),
    )
    .await["items"]
        .as_array()
        .unwrap()
        .clone()
}

/// US-12.2, US-12.5, and US-12.6 through the worker: the lead reads the queue, its subagent reads
/// but is refused a comment, the lead delegates a sub-issue to the development team and reports
/// the run as waiting with a note; the run ends waiting, and when the sub-issue is done the lead's
/// issue wakes and runs again.
#[tokio::test(flavor = "multi_thread")]
async fn us_12_2_the_lead_delegates_through_the_toolset_and_wakes_when_the_sub_issue_is_done() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("alpha", "ALP").await;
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
        "organization_key.set",
        json!({ "harness": "codex", "api_key": "sk-test-not-a-real-key" }),
    )
    .await;
    let management = call(
        &platform,
        &org,
        "team.create",
        json!({ "project_id": project["id"], "name": "Management", "harness": "codex",
            "lead": { "name": "Pip", "model": "stub-lead" } }),
    )
    .await;
    call(
        &platform,
        &org,
        "agent.add",
        json!({ "team_id": management["id"], "name": "Scout", "handle": "g-scout", "model": "stub-scout" }),
    )
    .await;
    let development = call(
        &platform,
        &org,
        "team.create",
        json!({ "project_id": project["id"], "name": "Development", "harness": "codex",
            "lead": { "name": "Dot", "model": "stub-lead" } }),
    )
    .await;
    let issue = call(
        &platform,
        &org,
        "issue.create",
        json!({ "title": "Plan the release", "project_id": project["id"] }),
    )
    .await;
    let issue_id: IssueId = issue["id"].as_str().unwrap().parse().unwrap();
    assert_eq!(issue["key"], "RUN-1");

    let gremlet = |name: &str, input: Value| json!({ "do": "tool", "server": "gremlet", "name": name, "input": input });
    let script = json!({
        "lead": [
            { "when": "resolution", "steps": [
                gremlet("issue_get", json!({ "issue": "RUN-2" })),
                { "do": "say", "text": "woken by the sub-issue" },
            ]},
            { "when": "Plan the release", "steps": [
                gremlet("issue_list", json!({ "status_type": "open" })),
                { "do": "subagent", "handle": "g-scout", "task": "scout the backlog" },
                gremlet("issue_create", json!({ "title": "Write the changelog",
                    "assignee_team_id": development["id"], "parent_issue": "RUN-1", "priority": "high" })),
                gremlet("run_report", json!({ "outcome": "waiting", "note": "Waiting for the changelog" })),
                { "do": "say", "text": "delegated" },
            ]},
        ],
        "subagents": [
            { "when": "scout the backlog", "steps": [
                gremlet("issue_list", json!({})),
                gremlet("comment_add", json!({ "issue": "RUN-1", "body": "from the scout" })),
                { "do": "say", "text": "scouted" },
            ]},
        ],
    })
    .to_string();

    let (addr, gateway, task) = serve(&platform).await;
    let worker = real_worker(&platform, &org, &format!("http://{addr}"), &script).await;
    online(&test, &org, worker.id).await;
    call(
        &platform,
        &org,
        "issue.assign",
        json!({ "issue": issue_id.to_string(), "team_id": management["id"] }),
    )
    .await;
    platform
        .orchestrate(org.id, &AnyOnlineWorker, platform.runs())
        .await
        .unwrap();

    let first = eventually("the lead's run to end", || async {
        let runs = runs(&platform, &org, issue_id).await;
        runs.first().filter(|run| run["state"] == "ended").cloned()
    })
    .await;
    assert_eq!(first["outcome"], "waiting", "{first}");
    assert_eq!(first["note"], "Waiting for the changelog");

    let sub = call(&platform, &org, "issue.get", json!({ "issue": "RUN-2" })).await;
    assert_eq!(sub["title"], "Write the changelog");
    assert_eq!(sub["assignee_team_id"], development["id"]);
    assert_eq!(sub["parent_issue_id"], issue_id.to_string());
    let comments = call(&platform, &org, "comment.list", json!({ "issue": "RUN-1" })).await;
    assert!(
        !comments.to_string().contains("from the scout"),
        "the subagent's comment was refused: {comments}"
    );
    let transcript = call(
        &platform,
        &org,
        "issue.transcript",
        json!({ "issue": issue_id.to_string(), "limit": 1000 }),
    )
    .await
    .to_string();
    assert!(
        transcript.contains("comment_add is the lead's"),
        "{transcript}"
    );
    assert!(
        transcript.contains("RUN-2"),
        "the lead read the issue it created: {transcript}"
    );

    let mut tenant = test.database().begin_tenant(org.id.uuid()).await.unwrap();
    let audit: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT operation, decision, summary FROM audit_event WHERE principal_type = 'team' ORDER BY seq",
    )
    .fetch_all(tenant.connection())
    .await
    .unwrap();
    tenant.commit().await.unwrap();
    assert!(
        audit
            .iter()
            .any(|(op, decision, summary)| op == "comment.add"
                && decision == "denied"
                && summary.contains("g-scout")),
        "{audit:?}"
    );
    assert!(
        audit
            .iter()
            .any(|(op, decision, _)| op == "issue.create" && decision == "allowed"),
        "{audit:?}"
    );
    assert!(
        audit
            .iter()
            .any(|(op, decision, _)| op == "run.report" && decision == "allowed"),
        "{audit:?}"
    );

    call(
        &platform,
        &org,
        "issue.update",
        json!({ "issue": "RUN-2", "status": "done" }),
    )
    .await;
    platform
        .orchestrate(org.id, &AnyOnlineWorker, platform.runs())
        .await
        .unwrap();
    let second = eventually("the woken run to end", || async {
        let runs = runs(&platform, &org, issue_id).await;
        (runs.len() == 2 && runs[0]["state"] == "ended").then(|| runs[0].clone())
    })
    .await;
    assert_eq!(second["outcome"], "finished", "{second}");
    let transcript = call(
        &platform,
        &org,
        "issue.transcript",
        json!({ "issue": issue_id.to_string(), "limit": 1000 }),
    )
    .await
    .to_string();
    assert!(
        transcript.contains("woken by the sub-issue"),
        "{transcript}"
    );

    drop(worker);
    gateway.shutdown();
    tokio::time::sleep(Duration::from_millis(200)).await;
    task.abort();
    test.drop().await;
}
