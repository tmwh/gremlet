//! End to end: the workspace terminal (US-13.6, US-13.8, US-13.9; architecture section 7.8, D71)
//! through a real gateway and a real worker with the stub harness. A member opens a terminal into
//! an issue's workspace with the operation's ticket; the gateway relays the shell's bytes; the
//! shell carries none of the run's secrets and no harness login; a dropped connection reattaches
//! within the grace, and the shell ends after it or after the idle time.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::future::Future;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt as _;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::{self, Message};
use tokio_util::sync::CancellationToken;

use gremlet_core::id::{IssueId, TeamId, WorkerId};
use gremlet_core::model::Via;
use gremlet_gateway::{Gateway, GatewayConfig, TERMINAL_PROTOCOL};
use gremlet_harness::stub::StubAdapter;
use gremlet_ops::terminals::TerminalSettings;
use gremlet_ops::testing::{TestOrganization, TestPlatform, master_key};
use gremlet_ops::{AnyOnlineWorker, Keyring, Platform, Registry};
use gremlet_worker::{
    Accounts, ContainerConfig, KeyStore, RunOptions, StateDir, Supervisor, SupervisorConfig,
    Worker, enroll, pair,
};

/// How long any condition may take. Generous: CI runners are small and busy.
const WAIT: Duration = Duration::from_secs(60);

/// The organization's key for the team's harness: a run's secret the terminal must not see.
const RUN_KEY: &str = "sk-test-not-a-real-key";

const SCRIPT: &str = r#"{
  "lead": [
    {"when": "linger", "steps": [
      {"do": "say", "text": "starting"},
      {"do": "tool", "name": "shell", "input": {"command": "sleep 8"}},
      {"do": "say", "text": "done"}
    ]},
    {"when": "quick", "steps": [{"do": "say", "text": "done"}]}
  ],
  "subagents": []
}"#;

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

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

/// A platform on the test database with these terminal settings, and a gateway serving it.
struct Served {
    platform: Arc<Platform>,
    addr: SocketAddr,
    _gateway: Gateway,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Served {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn serve(test: &TestPlatform, settings: TerminalSettings) -> Served {
    let platform = Arc::new(
        Platform::new(
            test.database().clone(),
            Registry::standard(),
            Keyring::new(master_key()),
        )
        .with_terminal_settings(settings),
    );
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
    Served {
        platform,
        addr,
        _gateway: gateway,
        task,
    }
}

/// An organization with a team on the codex harness, the organization's key for it, and an issue
/// titled with what the stub's script reacts to.
struct Company {
    org: TestOrganization,
    team: TeamId,
    issue: IssueId,
}

async fn company(test: &TestPlatform, prompt: &str) -> Company {
    let org = test.organization("acme", "ACM").await;
    let platform = &test.platform;
    let project = call(
        platform,
        &org,
        "project.create",
        json!({ "name": "Terminals", "key": "TRM" }),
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
        json!({ "harness": "codex", "api_key": RUN_KEY }),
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

/// A real worker with the stub harness, opening terminals into its workspaces.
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

impl RealWorker {
    fn root(&self) -> PathBuf {
        self.dir.path().join("runs")
    }

    fn workspace(&self, issue: IssueId) -> PathBuf {
        self.root().join("ws").join(issue.to_string())
    }
}

/// A personal worker of the organization's owner, running attempts on the host.
async fn host_worker(served: &Served, org: &TestOrganization) -> RealWorker {
    let dir = tempfile::tempdir().unwrap();
    let state = StateDir::new(dir.path().join("state"));
    let (code_tx, code_rx) = tokio::sync::oneshot::channel();
    let pairing = tokio::spawn({
        let (origin, state) = (format!("http://{}", served.addr), state.clone());
        async move {
            pair(&origin, &state, KeyStore::File, |code| {
                let _ = code_tx.send(code.code.clone());
            })
            .await
        }
    });
    let code = code_rx.await.unwrap();
    call(
        &served.platform,
        org,
        "worker_pairing.confirm",
        json!({ "code": code }),
    )
    .await;
    let registration = pairing.await.unwrap().unwrap();
    start_worker(dir, state, registration.worker_id.parse().unwrap(), None).await
}

/// A shared worker of the organization, running every process in a container.
async fn container_worker(served: &Served, org: &TestOrganization) -> RealWorker {
    let token = call(&served.platform, org, "enrollment_token.create", json!({})).await;
    let dir = tempfile::tempdir().unwrap();
    let state = StateDir::new(dir.path().join("state"));
    let registration = enroll(
        &format!("http://{}", served.addr),
        &state,
        KeyStore::File,
        token["token"].as_str().unwrap(),
    )
    .await
    .unwrap();
    start_worker(
        dir,
        state,
        registration.worker_id.parse().unwrap(),
        Some(ContainerConfig::default()),
    )
    .await
}

async fn start_worker(
    dir: tempfile::TempDir,
    state: StateDir,
    id: WorkerId,
    container: Option<ContainerConfig>,
) -> RealWorker {
    let root = dir.path().join("runs");
    let script = dir.path().join("script.json");
    let account = root.join("homes").join("stub");
    std::fs::create_dir_all(&account).unwrap();
    std::fs::write(&script, SCRIPT).unwrap();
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
    let config = match container {
        Some(container) => SupervisorConfig::container(&root, gremlet_bin(), container),
        None => SupervisorConfig::host(
            &root,
            gremlet_bin(),
            BTreeMap::from([("PATH".to_owned(), path)]),
        ),
    }
    .with_adapter("codex", Arc::new(StubAdapter::new(stub_bin(), &script)));
    let supervisor = Supervisor::new(config).unwrap();
    let accounts = Accounts::new(dir.path().join("accounts"), BTreeMap::new())
        .with_workspaces(Arc::new(supervisor.clone()));
    let options = RunOptions {
        reconnect_min: Duration::from_millis(50),
        reconnect_max: Duration::from_millis(300),
    };
    let worker = Worker::load(state, options)
        .unwrap()
        .with_supervisor(supervisor)
        .with_accounts(accounts);
    let stop = CancellationToken::new();
    tokio::spawn(worker.run(stop.clone()));
    RealWorker { dir, id, stop }
}

/// Waits until the worker is online and offers terminals, as the open operation sees it.
async fn connected(test: &TestPlatform, org: &TestOrganization, worker: WorkerId) {
    eventually("the worker to be online and open terminals", || async {
        let mut tenant = test.database().begin_tenant(org.id.uuid()).await.unwrap();
        let row: Option<(String, Vec<String>)> =
            sqlx::query_as("SELECT status, features FROM worker WHERE id = $1")
                .bind(worker.uuid())
                .fetch_optional(tenant.connection())
                .await
                .unwrap();
        row.filter(|(status, features)| {
            status == "online" && features.iter().any(|f| f == "terminal.v1")
        })
        .map(|_| ())
    })
    .await;
}

/// Assigns the issue to the team and runs one orchestration pass, which places its run.
async fn start(served: &Served, company: &Company) {
    call(
        &served.platform,
        &company.org,
        "issue.assign",
        json!({ "issue": company.issue.to_string(), "team_id": company.team }),
    )
    .await;
    served
        .platform
        .orchestrate(company.org.id, &AnyOnlineWorker, served.platform.runs())
        .await
        .unwrap();
}

async fn run_state(platform: &Platform, company: &Company) -> Value {
    let session = call(
        platform,
        &company.org,
        "issue.session",
        json!({ "issue": company.issue.to_string() }),
    )
    .await;
    session["runs"][0].clone()
}

async fn ended(platform: &Platform, company: &Company) -> Value {
    eventually("the run to end", || async {
        let run = run_state(platform, company).await;
        (run["state"] == "ended").then_some(run)
    })
    .await
}

async fn transcript(platform: &Platform, company: &Company) -> String {
    call(
        platform,
        &company.org,
        "issue.transcript",
        json!({ "issue": company.issue.to_string(), "limit": 1000 }),
    )
    .await
    .to_string()
}

async fn open_terminal(served: &Served, company: &Company) -> Value {
    call(
        &served.platform,
        &company.org,
        "workspace_terminal.open",
        json!({ "issue": company.issue.to_string() }),
    )
    .await
}

async fn reattach(served: &Served, company: &Company, opened: &Value) -> Value {
    call(
        &served.platform,
        &company.org,
        "workspace_terminal.attach",
        json!({ "terminal_id": opened["terminal_id"] }),
    )
    .await
}

/// Opens the terminal's WebSocket with the ticket an operation returned.
async fn attach(served: &Served, terminal: &Value) -> Result<Socket, tungstenite::Error> {
    let path = terminal["stream_path"].as_str().unwrap();
    let ticket = terminal["ticket"].as_str().unwrap();
    let mut request = format!("ws://{}{path}", served.addr)
        .into_client_request()
        .unwrap();
    request.headers_mut().insert(
        "sec-websocket-protocol",
        HeaderValue::from_str(&format!("{TERMINAL_PROTOCOL}, {ticket}")).unwrap(),
    );
    let (socket, response) = tokio_tungstenite::connect_async(request).await?;
    assert_eq!(
        response
            .headers()
            .get("sec-websocket-protocol")
            .and_then(|v| v.to_str().ok()),
        Some(TERMINAL_PROTOCOL),
        "the gateway answers with the terminal protocol alone, never echoing the ticket"
    );
    Ok(socket)
}

fn refusal(error: tungstenite::Error) -> u16 {
    match error {
        tungstenite::Error::Http(response) => response.status().as_u16(),
        other => panic!("expected an HTTP refusal, got {other}"),
    }
}

async fn type_line(socket: &mut Socket, line: &str) {
    socket
        .send(Message::Binary(format!("{line}\r").into_bytes().into()))
        .await
        .unwrap();
}

/// Adds what the shell prints to `seen` until it holds `needle`; false when `within` passes
/// first.
async fn read_until(
    socket: &mut Socket,
    seen: &mut String,
    needle: &str,
    within: Duration,
) -> bool {
    tokio::time::timeout(within, async {
        while !seen.contains(needle) {
            match socket.next().await {
                Some(Ok(Message::Binary(bytes))) => seen.push_str(&String::from_utf8_lossy(&bytes)),
                Some(Ok(Message::Text(text))) => panic!("the terminal ended: {text}; saw {seen}"),
                Some(Ok(_)) => {}
                other => panic!("the terminal went away: {other:?}; saw {seen}"),
            }
        }
    })
    .await
    .is_ok()
}

/// The last text message, which says why the terminal ended.
async fn end_of(socket: &mut Socket) -> Value {
    tokio::time::timeout(WAIT, async {
        loop {
            match socket.next().await {
                Some(Ok(Message::Text(text))) => break serde_json::from_str(&text).unwrap(),
                Some(Ok(_)) => {}
                other => panic!("the terminal ended without saying why: {other:?}"),
            }
        }
    })
    .await
    .expect("the terminal ends in time")
}

/// Runs `command` in the shell and returns what it printed between two markers the
/// typed line itself does not contain. The worker user's own shell may start slowly or drop what
/// was typed before its prompt, so the line is typed again until it runs; `command` must
/// be safe to run twice.
async fn run_in_shell(socket: &mut Socket, command: &str) -> String {
    let line = format!("printf 'BEGIN%s\\n' 1; {command}; printf 'END%s\\n' 1");
    let mut seen = String::new();
    let deadline = Instant::now() + WAIT;
    loop {
        type_line(socket, &line).await;
        if read_until(socket, &mut seen, "END1", Duration::from_secs(5)).await {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the shell never ran {line:?}; saw {seen}"
        );
    }
    let end = seen.rfind("END1").unwrap();
    let start = seen[..end].rfind("BEGIN1").expect("the first marker") + "BEGIN1".len();
    seen[start..end].to_owned()
}

/// What the terminal's record says: why it closed, if it did.
async fn close_reason(test: &TestPlatform, company: &Company, terminal: &Value) -> Option<String> {
    let id: gremlet_core::id::TerminalId =
        terminal["terminal_id"].as_str().unwrap().parse().unwrap();
    let mut tenant = test
        .database()
        .begin_tenant(company.org.id.uuid())
        .await
        .unwrap();
    tenant
        .workspace_terminal(id.uuid())
        .await
        .unwrap()
        .unwrap()
        .close_reason
}

/// Asserts that the shell's environment holds nothing of a run: not its key, not a harness's
/// login location, not the worker's account home.
fn assert_no_run_secrets(env: &str, worker: &RealWorker) {
    assert!(!env.contains(RUN_KEY), "the run's key: {env}");
    for name in [
        "CODEX_HOME=",
        "CLAUDE_CONFIG_DIR=",
        "STUB_CONFIG_DIR=",
        "OPENAI_API_KEY=",
        "CODEX_API_KEY=",
        "ANTHROPIC_API_KEY=",
    ] {
        assert!(!env.contains(name), "{name} in {env}");
    }
    let homes = worker.root().join("homes");
    assert!(
        !env.contains(homes.to_str().unwrap()),
        "the account home: {env}"
    );
}

/// US-13.6 on a host workspace: while a run goes on, the issue's member opens a terminal into the
/// workspace; a shell starts in the workspace's directory, runs what is typed, and holds none of
/// the run's secrets and no harness login; the run finishes undisturbed, and nothing typed or
/// printed reaches its transcript. The ticket attaches once, and closing the terminal ends it.
#[tokio::test(flavor = "multi_thread")]
async fn us_13_6_a_shell_opens_in_the_workspace_beside_a_running_run() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let company = company(&test, "linger").await;
    let served = serve(&test, TerminalSettings::default()).await;
    let worker = host_worker(&served, &company.org).await;
    connected(&test, &company.org, worker.id).await;
    start(&served, &company).await;
    let workspace = worker.workspace(company.issue);
    eventually("the run's workspace", || async {
        workspace.is_dir().then_some(())
    })
    .await;

    let opened = open_terminal(&served, &company).await;
    let mut socket = attach(&served, &opened).await.expect("the ticket attaches");
    let printed = run_in_shell(
        &mut socket,
        "pwd; echo typed > typed-in-the-terminal.txt; env",
    )
    .await;
    assert_ne!(
        run_state(&served.platform, &company).await["state"],
        "ended",
        "the shell answered while the run was going"
    );
    let workspace_name = company.issue.to_string();
    assert!(
        printed
            .lines()
            .any(|line| line.trim_end().ends_with(&format!("/ws/{workspace_name}"))),
        "the shell starts in the workspace: {printed}"
    );
    assert_eq!(
        std::fs::read_to_string(workspace.join("typed-in-the-terminal.txt")).unwrap(),
        "typed\n",
        "a command typed in the terminal runs in the workspace on the worker"
    );
    assert_no_run_secrets(&printed, &worker);
    assert_eq!(
        refusal(attach(&served, &opened).await.expect_err("a used ticket")),
        404,
        "a ticket attaches once"
    );

    let run = ended(&served.platform, &company).await;
    assert_eq!(run["outcome"], "finished", "{run}");
    let transcript = transcript(&served.platform, &company).await;
    for typed in ["BEGIN", "typed-in-the-terminal", "END1"] {
        assert!(
            !transcript.contains(typed),
            "{typed} reached the transcript"
        );
    }

    call(
        &served.platform,
        &company.org,
        "workspace_terminal.close",
        json!({ "terminal_id": opened["terminal_id"] }),
    )
    .await;
    assert_eq!(
        end_of(&mut socket).await,
        json!({ "closed": true, "reason": "closed" })
    );
}

/// US-13.9, the grace: a dropped connection reattaches with a new ticket to the same shell, with
/// what it was holding; after the grace the shell ends and its record says why.
#[tokio::test(flavor = "multi_thread")]
async fn us_13_9_a_dropped_connection_reattaches_within_the_grace_and_the_shell_ends_after_it() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let company = company(&test, "quick").await;
    let served = serve(
        &test,
        TerminalSettings {
            grace: Duration::from_secs(3),
            ..TerminalSettings::default()
        },
    )
    .await;
    let worker = host_worker(&served, &company.org).await;
    connected(&test, &company.org, worker.id).await;
    start(&served, &company).await;
    ended(&served.platform, &company).await;

    let opened = open_terminal(&served, &company).await;
    assert_eq!(opened["grace_seconds"], json!(3));
    let mut socket = attach(&served, &opened).await.expect("attach");
    run_in_shell(&mut socket, "KEPT=still-here").await;
    socket.close(None).await.unwrap();
    drop(socket);

    let again = reattach(&served, &company, &opened).await;
    let mut socket = attach(&served, &again)
        .await
        .expect("the new ticket attaches");
    let printed = run_in_shell(&mut socket, "echo \"kept=$KEPT\"").await;
    assert!(
        printed.contains("kept=still-here"),
        "the same shell: {printed}"
    );
    drop(socket);

    eventually("the shell to end after the grace", || async {
        close_reason(&test, &company, &opened).await
    })
    .await;
    assert_eq!(
        close_reason(&test, &company, &opened).await.as_deref(),
        Some("disconnected")
    );
    let error = served
        .platform
        .call(
            company.org.principal.clone(),
            Via::Api,
            "workspace_terminal.attach",
            json!({ "terminal_id": opened["terminal_id"] }),
        )
        .await
        .expect_err("a closed terminal");
    assert_eq!(error.code, gremlet_core::ErrorCode::Conflict, "{error}");
}

/// US-13.9, the idle time: a terminal nothing goes through for the idle time ends, says so to its
/// client, and its record and the audit log say why.
#[tokio::test(flavor = "multi_thread")]
async fn us_13_9_an_idle_terminal_ends_after_the_idle_time() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let company = company(&test, "quick").await;
    let served = serve(
        &test,
        TerminalSettings {
            idle: Duration::from_secs(3),
            ..TerminalSettings::default()
        },
    )
    .await;
    let worker = host_worker(&served, &company.org).await;
    connected(&test, &company.org, worker.id).await;
    start(&served, &company).await;
    ended(&served.platform, &company).await;

    let opened = open_terminal(&served, &company).await;
    let started = Instant::now();
    let mut socket = attach(&served, &opened).await.expect("attach");
    assert_eq!(
        end_of(&mut socket).await,
        json!({ "closed": true, "reason": "idle" })
    );
    assert!(started.elapsed() >= Duration::from_secs(2));
    assert_eq!(
        close_reason(&test, &company, &opened).await.as_deref(),
        Some("idle")
    );
    let mut tenant = test
        .database()
        .begin_tenant(company.org.id.uuid())
        .await
        .unwrap();
    let summaries: Vec<String> = sqlx::query_scalar(
        "SELECT summary FROM audit_event WHERE operation = 'workspace_terminal.closed'",
    )
    .fetch_all(tenant.connection())
    .await
    .unwrap();
    assert_eq!(summaries.len(), 1, "{summaries:?}");
    assert!(summaries[0].ends_with(": idle"), "{summaries:?}");
}

/// Whether this machine can start workspace containers: Linux with Docker and the workspace
/// image. Without them the test says it was skipped, and fails where `GREMLET_DOCKER_TESTS` is
/// `required`.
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

/// US-13.8: on a container workspace the terminal is a shell in a container over the workspace,
/// in its own home, with no harness login mounted, none of the run's secrets, and no Docker
/// socket.
#[tokio::test(flavor = "multi_thread")]
async fn us_13_8_a_container_workspace_terminal_is_a_shell_in_a_container_without_a_login() {
    if !docker("us_13_8_a_container_workspace_terminal_is_a_shell_in_a_container_without_a_login")
        .await
    {
        return;
    }
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let company = company(&test, "quick").await;
    let served = serve(&test, TerminalSettings::default()).await;
    let worker = container_worker(&served, &company.org).await;
    connected(&test, &company.org, worker.id).await;
    start(&served, &company).await;
    let run = ended(&served.platform, &company).await;
    assert_eq!(run["outcome"], "finished", "{run}");

    let opened = open_terminal(&served, &company).await;
    let mut socket = attach(&served, &opened).await.expect("attach");
    let printed = run_in_shell(
        &mut socket,
        "echo \"pwd=$(pwd) home=$HOME\"; echo typed > typed-in-the-container.txt; \
         ls -A \"$HOME\"; test -e /var/run/docker.sock && echo docker-socket || echo no-docker-socket; \
         env",
    )
    .await;
    assert!(
        printed.contains("pwd=/workspace home=/home/gremlet"),
        "{printed}"
    );
    assert!(printed.contains("no-docker-socket"), "{printed}");
    assert!(
        !printed.contains("login.json") && !printed.contains(".codex"),
        "no harness login in the shell's home: {printed}"
    );
    assert_no_run_secrets(&printed, &worker);
    assert_eq!(
        std::fs::read_to_string(
            worker
                .workspace(company.issue)
                .join("typed-in-the-container.txt")
        )
        .unwrap(),
        "typed\n",
        "the container's /workspace is the issue's workspace"
    );
    type_line(&mut socket, "exit").await;
    assert_eq!(
        end_of(&mut socket).await,
        json!({ "closed": true, "reason": "exited" })
    );
}
