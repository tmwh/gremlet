//! The git broker end to end (architecture sections 14.2 and 14.3, WP-26): a run placed
//! through a gateway on the real worker clones its project's repository from a fake GitHub and
//! pushes a commit, with git asking the worker's credential helper, the worker asking the
//! platform, and the platform minting one installation token for the attempt. The commit names
//! the team's lead, and the token is in no row, no transcript, and no file of the worker. Test
//! names carry the story and acceptance test of docs/m1-specification.md section 4. The
//! projects read no repository rules, so every token the fake mints is a git credential.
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
use gremlet_worker::{
    ContainerConfig, KeyStore, RunOptions, StateDir, Supervisor, SupervisorConfig, Worker, enroll,
    pair,
};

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
    dir: tempfile::TempDir,
    id: WorkerId,
    stop: CancellationToken,
}

impl Drop for RealWorker {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

/// A personal worker of the organization's owner, paired and confirmed, running attempts on the
/// host; or, with `container`, a shared worker enrolled with a token, running every process in
/// a container (sections 7.2 and 7.3).
async fn real_worker(
    platform: &Platform,
    org: &TestOrganization,
    origin: &str,
    script: &str,
    container: Option<ContainerConfig>,
) -> RealWorker {
    let dir = tempfile::tempdir().unwrap();
    let state = StateDir::new(dir.path().join("state"));
    let registration = match container {
        Some(_) => {
            let issued = call(platform, org, "enrollment_token.create", json!({})).await;
            enroll(
                origin,
                &state,
                KeyStore::File,
                issued["token"].as_str().unwrap(),
            )
            .await
            .unwrap()
        }
        None => paired(platform, org, origin, &state).await,
    };
    let root = dir.path().join("runs");
    let script_path = dir.path().join("script.json");
    std::fs::write(&script_path, script).unwrap();
    let path = std::env::var("PATH").unwrap_or_default();
    let config = match container {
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
        dir,
        id: registration.worker_id.parse().unwrap(),
        stop,
    }
}

/// Pairs a worker to the organization's owner and confirms it.
async fn paired(
    platform: &Platform,
    org: &TestOrganization,
    origin: &str,
    state: &StateDir,
) -> gremlet_worker::WorkerState {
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
    pairing.await.unwrap().unwrap()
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

/// Every file under `dir` that holds `needle`.
fn files_holding(dir: &Path, needle: &[u8]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                pending.push(path);
            } else if kind.is_file()
                && std::fs::read(&path)
                    .is_ok_and(|bytes| bytes.windows(needle.len()).any(|window| window == needle))
            {
                found.push(path);
            }
        }
    }
    found
}

/// US-04.2 and US-15 through the real worker: the workspace is cloned from the fake GitHub
/// with a token the platform minted for the attempt, the lead commits and pushes through the
/// same token, the commit is the lead's, and the token is kept nowhere.
#[tokio::test(flavor = "multi_thread")]
async fn us_04_2_a_run_clones_and_pushes_through_the_brokered_token() {
    let Some(test) = TestPlatform::with_fake_github().await else {
        return;
    };
    clones_and_pushes(test, None, "write", false).await;
}

/// TMW-147 (threat model H3): a run that prints the credential the worker brokered for it, as
/// `git credential fill` does, puts `[secret git-credential]` in the transcript and never the
/// token. Only the harness's own session file holds it, as section 7.6 says.
#[tokio::test(flavor = "multi_thread")]
async fn tmw_147_a_brokered_credential_the_run_prints_is_scrubbed_from_the_transcript() {
    let Some(test) = TestPlatform::with_fake_github().await else {
        return;
    };
    clones_and_pushes(test, None, "write", true).await;
}

/// The same run on a shared worker, whose every process runs in a container (section 7.3): git
/// in the container asks the helper through the mounted workspace socket. The fake GitHub
/// listens on the gateway of the workspace containers' network, which they reach.
#[tokio::test(flavor = "multi_thread")]
async fn us_04_2_a_contained_run_clones_and_pushes_through_the_brokered_token() {
    if !docker("us_04_2_a_contained_run_clones_and_pushes_through_the_brokered_token").await {
        return;
    }
    let config = ContainerConfig::default();
    let inspected = std::process::Command::new("docker")
        .args([
            "network",
            "inspect",
            &config.network,
            "--format",
            "{{(index .IPAM.Config 0).Gateway}}",
        ])
        .output()
        .unwrap();
    assert!(inspected.status.success(), "docker network inspect failed");
    let gateway: std::net::IpAddr = String::from_utf8_lossy(&inspected.stdout)
        .trim()
        .parse()
        .expect("the network's gateway address");
    let Some(test) = TestPlatform::with_fake_github_on(gateway).await else {
        return;
    };
    clones_and_pushes(test, Some(config), "write", false).await;
}

/// US-15.1 through the real worker against the recorded GitHub: the project chose co-authored
/// commits, so the commit the lead pushes is by the lead with the run's responsible member as
/// co-author, and the pull request the lead opens on that branch carries it. The issue moves to
/// In review and the pull request is its deliverable.
#[tokio::test(flavor = "multi_thread")]
async fn us_15_1_the_pull_request_carries_the_commit_authorship_the_project_chose() {
    let Some(test) = TestPlatform::with_fake_github().await else {
        return;
    };
    let org = test.organization("alpha", "ALP").await;
    test.github_fixtures(&org, None).await;
    let fake = test.fake_github();
    let bare = fake.create_repository("acme", "app");
    let url = fake.clone_url("acme", "app");
    let platform = test.platform.clone();
    let project = call(
        &platform,
        &org,
        "project.create",
        json!({ "name": "App", "key": "APP", "settings": { "commit_authorship": "co_authored" },
            "repository": { "provider": "github", "remote_url": url, "default_branch": "main" } }),
    )
    .await;
    call(
        &platform,
        &org,
        "organization_key.set",
        json!({ "harness": "codex", "api_key": "sk-test-not-a-real-key" }),
    )
    .await;
    let team = call(
        &platform,
        &org,
        "team.create",
        json!({ "project_id": project["id"], "name": "Builders", "harness": "codex",
            "repo_access": "write", "lead": { "name": "Pip", "model": "stub-lead" } }),
    )
    .await;
    let issue = call(
        &platform,
        &org,
        "issue.create",
        json!({ "title": "Say hello", "project_id": project["id"] }),
    )
    .await;
    let issue_id: IssueId = issue["id"].as_str().unwrap().parse().unwrap();
    let script = json!({
        "lead": [{ "when": "Say hello", "steps": [
            { "do": "tool", "name": "shell", "input": { "command":
                "echo hello > hello.txt && git add hello.txt && git commit -q -m 'Say hello' && git push -q origin HEAD:refs/heads/say-hello && echo pushed-ok" } },
            { "do": "tool", "server": "gremlet", "name": "pull_request_create", "input": {
                "head": "say-hello", "title": "Say hello", "body": "Adds a greeting." } },
            { "do": "say", "text": "done" },
        ] }],
        "subagents": [],
    })
    .to_string();

    let (addr, gateway, task) = serve(&platform).await;
    let worker = real_worker(&platform, &org, &format!("http://{addr}"), &script, None).await;
    online(&test, &org, worker.id).await;
    call(
        &platform,
        &org,
        "issue.assign",
        json!({ "issue": issue_id.to_string(), "team_id": team["id"] }),
    )
    .await;
    platform
        .orchestrate(org.id, &AnyOnlineWorker, platform.runs())
        .await
        .unwrap();
    let run = eventually("the run to end", || async {
        let runs = runs(&platform, &org, issue_id).await;
        runs.first().filter(|run| run["state"] == "ended").cloned()
    })
    .await;
    let transcript = call(
        &platform,
        &org,
        "issue.transcript",
        json!({ "issue": issue_id.to_string(), "limit": 1000 }),
    )
    .await
    .to_string();
    assert_eq!(run["outcome"], "finished", "{run} {transcript}");
    assert!(transcript.contains("pushed-ok"), "{transcript}");

    let pulls = fake.pulls();
    assert_eq!(pulls.len(), 1, "{transcript}");
    assert_eq!(pulls[0].head, "say-hello");
    assert_eq!(pulls[0].base, "main");
    let commit = std::process::Command::new("git")
        .args(["log", "-1", "--format=%an|%ae|%B", &pulls[0].head])
        .current_dir(&bare)
        .output()
        .unwrap();
    let commit = String::from_utf8_lossy(&commit.stdout).trim().to_owned();
    let mut fields = commit.splitn(3, '|');
    assert_eq!(fields.next(), Some("Pip"), "{commit}");
    assert!(
        fields
            .next()
            .is_some_and(|email| email.ends_with("@agents.noreply.gremlet.example.test")),
        "{commit}"
    );
    let message = fields.next().unwrap_or_default();
    assert!(message.starts_with("Say hello"), "{commit}");
    assert!(
        message
            .lines()
            .any(|line| line == "Co-authored-by: alpha <owner@alpha.example>"),
        "the responsible member is the co-author: {commit}"
    );

    let read = call(
        &platform,
        &org,
        "issue.get",
        json!({ "issue": issue_id.to_string() }),
    )
    .await;
    assert_eq!(read["status"], "in_review", "{read}");
    let deliverables = call(
        &platform,
        &org,
        "deliverable.list",
        json!({ "issue": issue_id.to_string() }),
    )
    .await;
    let items = deliverables["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{deliverables}");
    assert_eq!(items[0]["kind"], "pull_request");
    assert_eq!(items[0]["pull_request"]["number"], pulls[0].number);

    drop(worker);
    drop(gateway);
    task.abort();
    test.drop().await;
}

/// US-15.3 on the worker: a reading team's run, in its reader copy, gets only a read token, so
/// its push is refused and nothing reaches the repository.
#[tokio::test(flavor = "multi_thread")]
async fn us_15_3_a_reading_team_s_run_gets_only_a_read_token_and_cannot_push() {
    let Some(test) = TestPlatform::with_fake_github().await else {
        return;
    };
    clones_and_pushes(test, None, "read", false).await;
}

async fn clones_and_pushes(
    test: TestPlatform,
    container: Option<ContainerConfig>,
    access: &str,
    print_credential: bool,
) {
    let org = test.organization("alpha", "ALP").await;
    test.github_fixtures(&org, None).await;
    let fake = test.fake_github();
    let bare = fake.create_repository("acme", "app");
    let url = fake.clone_url("acme", "app");
    let platform = test.platform.clone();
    let project = call(
        &platform,
        &org,
        "project.create",
        json!({ "name": "App", "key": "APP", "repository": {
            "provider": "github", "remote_url": url, "default_branch": "main" },
            "settings": { "repository_rules": "off" } }),
    )
    .await;
    call(
        &platform,
        &org,
        "organization_key.set",
        json!({ "harness": "codex", "api_key": "sk-test-not-a-real-key" }),
    )
    .await;
    let team = call(
        &platform,
        &org,
        "team.create",
        json!({ "project_id": project["id"], "name": "Builders", "harness": "codex",
            "repo_access": access, "lead": { "name": "Pip", "model": "stub-lead" } }),
    )
    .await;
    let issue = call(
        &platform,
        &org,
        "issue.create",
        json!({ "title": "Say hello", "project_id": project["id"] }),
    )
    .await;
    let issue_id: IssueId = issue["id"].as_str().unwrap().parse().unwrap();
    let command = if access == "write" {
        "echo hello > hello.txt && git add hello.txt && git commit -q -m 'Say hello' && git push -q origin HEAD:refs/heads/from-the-run && echo pushed-ok"
    } else {
        "git push -q origin HEAD:refs/heads/from-the-reader 2>/dev/null && echo pushed-ok || echo push-refused"
    };
    let mut steps = vec![json!({ "do": "tool", "name": "shell", "input": { "command": command } })];
    if print_credential {
        steps.push(json!({ "do": "tool", "name": "shell", "input": { "command":
            "printf 'url=%s\\n\\n' \"$(git remote get-url origin)\" | git credential fill | grep '^password='" } }));
    }
    steps.push(json!({ "do": "say", "text": "done" }));
    let script = json!({
        "lead": [{ "when": "Say hello", "steps": steps }],
        "subagents": [],
    })
    .to_string();

    let (addr, gateway, task) = serve(&platform).await;
    let worker = real_worker(
        &platform,
        &org,
        &format!("http://{addr}"),
        &script,
        container,
    )
    .await;
    online(&test, &org, worker.id).await;
    call(
        &platform,
        &org,
        "issue.assign",
        json!({ "issue": issue_id.to_string(), "team_id": team["id"] }),
    )
    .await;
    platform
        .orchestrate(org.id, &AnyOnlineWorker, platform.runs())
        .await
        .unwrap();
    let run = eventually("the run to end", || async {
        let runs = runs(&platform, &org, issue_id).await;
        runs.first().filter(|run| run["state"] == "ended").cloned()
    })
    .await;
    let transcript = call(
        &platform,
        &org,
        "issue.transcript",
        json!({ "issue": issue_id.to_string(), "limit": 1000 }),
    )
    .await;
    let output = transcript["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["kind"] == "tool.result")
        .map(|item| {
            item["payload"]["output"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        });
    let transcript = transcript.to_string();
    assert_eq!(run["outcome"], "finished", "{run} {transcript}");
    assert_eq!(
        output.as_deref(),
        Some(if access == "write" {
            "pushed-ok\n"
        } else {
            "push-refused\n"
        }),
        "{transcript}"
    );

    if access == "read" {
        let refs = std::process::Command::new("git")
            .args(["for-each-ref", "--format=%(refname)"])
            .current_dir(&bare)
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&refs.stdout).trim(),
            "refs/heads/main",
            "nothing reached the repository"
        );
        let minted = fake.minted();
        assert!(
            minted.iter().all(|m| m.contents.as_deref() == Some("read")),
            "only read tokens: {:?}",
            minted
                .iter()
                .map(|m| m.contents.clone())
                .collect::<Vec<_>>()
        );
        drop(worker);
        drop(gateway);
        task.abort();
        test.drop().await;
        return;
    }
    let pushed = std::process::Command::new("git")
        .args(["log", "-1", "--format=%an|%ae|%s", "from-the-run"])
        .current_dir(&bare)
        .output()
        .unwrap();
    let pushed = String::from_utf8_lossy(&pushed.stdout).trim().to_owned();
    let (author, rest) = pushed.split_once('|').expect("the pushed commit");
    assert_eq!(author, "Pip", "{pushed}");
    assert!(
        rest.contains("@agents.noreply.gremlet.example.test|Say hello"),
        "{pushed}"
    );
    let minted = fake.minted();
    assert_eq!(
        minted.len(),
        1,
        "the clone and the push share the attempt's token"
    );
    assert_eq!(minted[0].contents.as_deref(), Some("write"));
    let token = minted[0].token.clone();
    assert!(
        fake.git_auth()
            .iter()
            .all(|outcome| outcome == "ok" || outcome == "no credential"),
        "{:?}",
        fake.git_auth()
    );

    assert!(
        !transcript.contains(&token),
        "the transcript holds the token"
    );
    let held = files_holding(worker.dir.path(), token.as_bytes());
    if print_credential {
        assert!(
            transcript.contains("password=[secret git-credential]"),
            "the credential the run printed is scrubbed: {transcript}"
        );
        let sessions = worker.dir.path().join("runs/homes/stub/sessions");
        assert!(
            !held.is_empty() && held.iter().all(|path| path.starts_with(&sessions)),
            "only the harness's own session holds the printed token: {held:?}"
        );
    } else {
        assert!(
            held.is_empty(),
            "the worker's files hold the token: {held:?}"
        );
    }
    let pool = test.database().pool();
    let tables: Vec<String> =
        sqlx::query_scalar("SELECT tablename::text FROM pg_tables WHERE schemaname = 'public'")
            .fetch_all(pool)
            .await
            .unwrap();
    for table in tables {
        let found: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT EXISTS (SELECT 1 FROM {table} t WHERE t::text LIKE '%' || $1 || '%')"
        )))
        .bind(&token)
        .fetch_one(pool)
        .await
        .unwrap();
        assert!(!found, "{table} holds the token");
    }

    drop(worker);
    drop(gateway);
    task.abort();
    test.drop().await;
}

/// WP-19 end to end (sections 9.8 and 20.8): a management team, outside the addressee of the
/// repository's instruction files, works without a checkout and reads its project's repository
/// through the worker's repository tools. The worker fills a blobless mirror from the fake
/// GitHub through the git broker with a token that may only fetch, though the team may write,
/// and a repository of another project is refused.
#[tokio::test(flavor = "multi_thread")]
async fn wp_19_a_team_without_a_checkout_reads_its_repository_through_a_read_token() {
    let Some(test) = TestPlatform::with_fake_github().await else {
        return;
    };
    let org = test.organization("alpha", "ALP").await;
    test.github_fixtures(&org, None).await;
    let fake = test.fake_github();
    let bare = fake.create_repository("acme", "app");
    for (key, value) in [
        ("uploadpack.allowFilter", "true"),
        ("uploadpack.allowAnySHA1InWant", "true"),
    ] {
        let status = std::process::Command::new("git")
            .args(["config", key, value])
            .current_dir(&bare)
            .status()
            .unwrap();
        assert!(status.success());
    }
    fake.create_repository("acme", "secret");
    let url = fake.clone_url("acme", "app");
    let platform = test.platform.clone();
    let project = call(
        &platform,
        &org,
        "project.create",
        json!({ "name": "App", "key": "APP", "repository": {
            "provider": "github", "remote_url": url, "default_branch": "main" },
            "settings": { "repository_rules": "off" } }),
    )
    .await;
    call(
        &platform,
        &org,
        "project.create",
        json!({ "name": "Secret", "key": "SEC", "repository": {
            "provider": "github", "remote_url": fake.clone_url("acme", "secret"), "default_branch": "main" } }),
    )
    .await;
    call(
        &platform,
        &org,
        "organization_key.set",
        json!({ "harness": "codex", "api_key": "sk-test-not-a-real-key" }),
    )
    .await;
    let team = call(
        &platform,
        &org,
        "team.create",
        json!({ "project_id": project["id"], "name": "Management", "harness": "codex",
            "repo_access": "write", "disciplines": ["management"],
            "lead": { "name": "Boss", "model": "stub-lead" } }),
    )
    .await;
    let issue = call(
        &platform,
        &org,
        "issue.create",
        json!({ "title": "Plan the work", "project_id": project["id"] }),
    )
    .await;
    let issue_id: IssueId = issue["id"].as_str().unwrap().parse().unwrap();
    let gremlet = |name: &str, input: Value| json!({ "do": "tool", "server": "gremlet", "name": name, "input": input });
    let script = json!({
        "lead": [{ "when": "Plan the work", "steps": [
            gremlet("repo_read", json!({ "path": "README.md" })),
            gremlet("repo_search", json!({ "query": "app" })),
            gremlet("repo_read", json!({ "repository": "acme/secret", "path": "README.md" })),
            { "do": "say", "text": "done" },
        ] }],
        "subagents": [],
    })
    .to_string();

    let (addr, gateway, task) = serve(&platform).await;
    let worker = real_worker(&platform, &org, &format!("http://{addr}"), &script, None).await;
    online(&test, &org, worker.id).await;
    call(
        &platform,
        &org,
        "issue.assign",
        json!({ "issue": issue_id.to_string(), "team_id": team["id"] }),
    )
    .await;
    platform
        .orchestrate(org.id, &AnyOnlineWorker, platform.runs())
        .await
        .unwrap();
    let run = eventually("the run to end", || async {
        let runs = runs(&platform, &org, issue_id).await;
        runs.first().filter(|run| run["state"] == "ended").cloned()
    })
    .await;
    let transcript = call(
        &platform,
        &org,
        "issue.transcript",
        json!({ "issue": issue_id.to_string(), "limit": 1000 }),
    )
    .await;
    let outputs: Vec<String> = transcript["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["kind"] == "tool.result")
        .map(|item| {
            item["payload"]["output"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .collect();
    assert_eq!(run["outcome"], "finished", "{run} {transcript}");
    assert_eq!(outputs.len(), 3, "{transcript}");
    let read: Value =
        serde_json::from_str(&outputs[0]).unwrap_or_else(|_| panic!("{}", outputs[0]));
    assert_eq!(read["text"], "# app\n");
    assert_eq!(read["repository"], "acme/app");
    assert_eq!(read["provenance"], "repository");
    let search: Value =
        serde_json::from_str(&outputs[1]).unwrap_or_else(|_| panic!("{}", outputs[1]));
    assert_eq!(
        search["matches"],
        json!([{ "path": "README.md", "line": 1, "text": "# app" }])
    );
    assert!(
        outputs[2].contains("acme/secret is not a repository this team may read"),
        "{}",
        outputs[2]
    );
    assert!(
        !worker
            .dir
            .path()
            .join("runs/ws")
            .read_dir()
            .unwrap()
            .any(|entry| { entry.unwrap().path().join("app").exists() }),
        "no checkout"
    );
    let minted = fake.minted();
    assert!(
        !minted.is_empty(),
        "the mirror was fetched through the broker"
    );
    assert!(
        minted
            .iter()
            .all(|m| m.contents.as_deref() == Some("read") && m.repositories == ["app"]),
        "only read tokens for the project's repository: {:?}",
        minted
            .iter()
            .map(|m| (m.contents.clone(), m.repositories.clone()))
            .collect::<Vec<_>>()
    );

    drop(worker);
    drop(gateway);
    task.abort();
    test.drop().await;
}
