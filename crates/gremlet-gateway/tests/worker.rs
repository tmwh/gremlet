//! End to end: an in-process gateway on an in-memory store, and a real worker,
//! both the library and the `gremlet` binary. Pair and enroll, connect,
//! heartbeat, crash the gateway, restart it, reconnect, pause, drain, control
//! the worker from another process, check it with doctor, revoke. Raw WebSocket
//! clients cover what the worker never does on purpose: stay silent, or
//! connect without a live token.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use ed25519_dalek::{Signer as _, SigningKey};
use tokio::io::{AsyncBufReadExt as _, BufReader};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use futures_util::{SinkExt as _, StreamExt as _};
use prost::Message as _;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::{self, Message};

use gremlet_core::id::{OrganizationId, WorkerId};
use gremlet_core::worker::WorkerCredential;
use gremlet_gateway::{
    ConfirmError, Gateway, GatewayConfig, Liveness, MemoryStore, normalize_code,
};
use gremlet_proto::v1::{
    ChallengeResponse, CloseCode, Hello, Limits, PlatformFrame, ProtocolVersion, TokenRequest,
    TokenResponse, Welcome, WorkerFrame, platform_frame, worker_frame,
};
use gremlet_proto::{PROTOCOL_VERSION, auth_message, paths};
use gremlet_worker::{
    Api, ApiError, ControlClient, ControlError, EnrollError, KeyStore, Outcome, PairError,
    RunError, RunOptions, StateDir, Status, Worker, WorkerAvailability, WorkerState, doctor,
    enroll, fingerprint, pair,
};

const INSTANCE: &str = "test-instance";
/// How long any condition may take. Generous: CI runners are small and busy.
const WAIT: Duration = Duration::from_secs(60);

fn config(addr: SocketAddr) -> GatewayConfig {
    let mut config = GatewayConfig::new(INSTANCE, Some(format!("http://{addr}")));
    config.heartbeat_interval = Duration::from_millis(100);
    config.offline_after = Duration::from_secs(10);
    config.pairing_poll_timeout = Duration::from_secs(2);
    config.pairing_poll_interval = Duration::from_millis(20);
    config
}

/// A gateway in its own runtime, so that dropping the runtime kills it the way
/// a process dies: every task and socket gone at once, nothing written.
struct Platform {
    runtime: Option<tokio::runtime::Runtime>,
    gateway: Gateway,
    store: Arc<MemoryStore>,
    addr: SocketAddr,
}

impl Platform {
    async fn start(
        store: Arc<MemoryStore>,
        addr: SocketAddr,
        configure: fn(&mut GatewayConfig),
    ) -> Self {
        let listener = bind(addr).await;
        let addr = listener.local_addr().expect("bound");
        let mut config = config(addr);
        configure(&mut config);
        let gateway = Gateway::new(config, store.clone());
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("runtime");
        let router = gateway.router();
        runtime.spawn(async move {
            let listener = tokio::net::TcpListener::from_std(listener).expect("listener");
            axum::serve(listener, router).await.expect("serve");
        });
        Self {
            runtime: Some(runtime),
            gateway,
            store,
            addr,
        }
    }

    /// Confirm a code as a member would.
    fn confirm(&self, code: &str) -> Result<WorkerCredential, ConfirmError> {
        self.store.confirm_pairing(
            &normalize_code(code),
            OrganizationId::new(),
            SystemTime::now(),
        )
    }

    fn revoke(&self, id: WorkerId) -> bool {
        self.store.revoke_worker(id, SystemTime::now())
    }

    fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    fn kill(mut self) -> SocketAddr {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
        self.addr
    }
}

async fn bind(addr: SocketAddr) -> std::net::TcpListener {
    let deadline = Instant::now() + WAIT;
    loop {
        match std::net::TcpListener::bind(addr) {
            Ok(listener) => {
                listener.set_nonblocking(true).expect("nonblocking");
                return listener;
            }
            Err(error) if Instant::now() < deadline => {
                let _ = error;
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err(error) => panic!("cannot bind {addr}: {error}"),
        }
    }
}

fn any_port() -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], 0))
}

/// Poll until `check` returns Some, or panic after `WAIT`.
async fn eventually<T, F, Fut>(what: &str, mut check: F) -> T
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Option<T>>,
{
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(value) = check().await {
            return value;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn liveness(store: &MemoryStore, id: WorkerId) -> Liveness {
    store.liveness(id).expect("worker exists")
}

/// Wait until the worker is online on a connection other than `not`, and has
/// sent heartbeats on it; returns that connection.
async fn online(store: &MemoryStore, id: WorkerId, not: Option<Uuid>) -> Uuid {
    let (connection, connected_at) = eventually("the worker to be online", || async {
        let live = liveness(store, id).await;
        (live.online && live.connection_id != not).then(|| {
            (
                live.connection_id.expect("connection"),
                live.connected_at.expect("connected"),
            )
        })
    })
    .await;
    let first = liveness(store, id).await.last_seen_at.expect("seen");
    eventually("heartbeats on the connection", || async {
        let live = liveness(store, id).await;
        (live.connection_id == Some(connection)
            && live.last_seen_at.is_some_and(|seen| seen > first))
        .then_some(())
    })
    .await;
    assert!(first >= connected_at);
    connection
}

async fn pair_in_process(
    platform: &Platform,
    dir: &StateDir,
) -> (gremlet_worker::WorkerState, WorkerCredential) {
    let (code_tx, code_rx) = tokio::sync::oneshot::channel();
    let url = platform.url();
    let pairing_dir = dir.clone();
    let pairing = tokio::spawn(async move {
        pair(&url, &pairing_dir, KeyStore::File, |code| {
            let _ = code_tx.send(code.clone());
        })
        .await
    });
    let code = code_rx.await.expect("a code is shown");
    assert_eq!(code.code.len(), 9, "XXXX-XXXX");
    assert!(code.confirm_url.contains(&code.code));
    let worker = platform
        .confirm(&code.code.to_lowercase())
        .expect("confirm");
    assert_eq!(
        gremlet_gateway::fingerprint(&worker.public_key),
        code.key_fingerprint
    );
    let state = pairing.await.expect("join").expect("paired");
    assert_eq!(state.worker_id, worker.worker_id.to_string());
    assert_eq!(state.instance_id, INSTANCE);
    (state, worker)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_worker_pairs_connects_heartbeats_and_reconnects_after_a_crash() {
    let store = Arc::new(MemoryStore::new());
    let platform = Platform::start(store.clone(), any_port(), |_| {}).await;
    let home = tempfile::tempdir().expect("tempdir");
    let dir = StateDir::new(home.path().join("worker"));

    let (_, registered) = pair_in_process(&platform, &dir).await;
    let options = RunOptions {
        reconnect_min: Duration::from_millis(50),
        reconnect_max: Duration::from_millis(300),
    };
    let worker = Worker::load(dir.clone(), options).expect("load");
    let mut status = worker.status();
    let stop = CancellationToken::new();
    let running = tokio::spawn(worker.run(stop.clone()));

    let first = online(&store, registered.worker_id, None).await;
    tokio::time::timeout(
        WAIT,
        status.wait_for(|s| matches!(s, Status::Connected { .. })),
    )
    .await
    .expect("the worker reports itself connected")
    .expect("status");

    // The gateway dies. The worker keeps running and waits to reconnect.
    let addr = platform.kill();
    tokio::time::timeout(
        WAIT,
        status.wait_for(|s| !matches!(s, Status::Connected { .. })),
    )
    .await
    .expect("the worker notices the gateway is gone")
    .expect("status");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!running.is_finished(), "the worker survives the gateway");

    // The gateway comes back on the same address; the worker reconnects.
    let platform = Platform::start(store.clone(), addr, |_| {}).await;
    let second = online(&store, registered.worker_id, Some(first)).await;
    assert_ne!(first, second);

    // An orderly shutdown marks the worker offline and refuses reconnects.
    platform.gateway.shutdown();
    eventually("the worker to be offline", || async {
        (!liveness(&store, registered.worker_id).await.online).then_some(())
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!liveness(&store, registered.worker_id).await.online);
    let addr = platform.kill();

    // A new replica; then the member revokes the worker. It stops and forgets
    // its key.
    let platform = Platform::start(store.clone(), addr, |_| {}).await;
    online(&store, registered.worker_id, Some(second)).await;
    assert!(platform.revoke(registered.worker_id));
    let result = tokio::time::timeout(WAIT, running)
        .await
        .expect("stops")
        .expect("join");
    assert!(matches!(result, Err(RunError::Revoked)), "{result:?}");
    assert_eq!(dir.load().expect("state"), None);
    eventually("the worker to be offline", || async {
        (!liveness(&store, registered.worker_id).await.online).then_some(())
    })
    .await;
    platform.kill();
}

#[tokio::test(flavor = "multi_thread")]
async fn authentication_rejects_forged_replayed_and_misbound_signatures() {
    let store = Arc::new(MemoryStore::new());
    let platform = Platform::start(store.clone(), any_port(), |_| {}).await;
    let home = tempfile::tempdir().expect("tempdir");
    let dir = StateDir::new(home.path().join("worker"));
    let (state, _) = pair_in_process(&platform, &dir).await;
    let key = dir.load_key(KeyStore::File).expect("key");
    let api = Api::new(&platform.url()).expect("api");

    let token = |nonce: Vec<u8>, signature: Vec<u8>| TokenRequest {
        worker_id: state.worker_id.clone(),
        nonce,
        signature,
    };
    let unauthorized =
        |result: Result<_, ApiError>| matches!(result, Err(ApiError::Status { status: 401, .. }));

    // Signed by another key.
    let nonce = api
        .challenge(&state.worker_id)
        .await
        .expect("challenge")
        .nonce;
    let forged = SigningKey::from_bytes(&[9; 32]).sign(&auth_message(INSTANCE, &nonce));
    assert!(unauthorized(
        api.token(&token(nonce.clone(), forged.to_bytes().to_vec()))
            .await
    ));
    // The nonce was consumed by the failed attempt: a correct signature over it
    // is refused too.
    let good = key.sign(&auth_message(INSTANCE, &nonce));
    assert!(unauthorized(
        api.token(&token(nonce, good.to_bytes().to_vec())).await
    ));

    // Signed for another instance.
    let nonce = api
        .challenge(&state.worker_id)
        .await
        .expect("challenge")
        .nonce;
    let misbound = key.sign(&auth_message("another-instance", &nonce));
    assert!(unauthorized(
        api.token(&token(nonce, misbound.to_bytes().to_vec())).await
    ));

    // Correct, then replayed.
    let nonce = api
        .challenge(&state.worker_id)
        .await
        .expect("challenge")
        .nonce;
    let signature = key
        .sign(&auth_message(INSTANCE, &nonce))
        .to_bytes()
        .to_vec();
    let issued = api
        .token(&token(nonce.clone(), signature.clone()))
        .await
        .expect("token");
    assert!(issued.access_token.starts_with("gwt_"));
    assert!(unauthorized(api.token(&token(nonce, signature)).await));

    // An unknown worker.
    let unknown = api.challenge(&WorkerId::new().to_string()).await;
    assert!(matches!(unknown, Err(ApiError::Status { status: 404, .. })));
    platform.kill();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unconfirmed_code_expires_and_cannot_be_confirmed_later() {
    let store = Arc::new(MemoryStore::new());
    let platform = Platform::start(store, any_port(), |config| {
        config.pairing_ttl = Duration::from_millis(300);
    })
    .await;
    let home = tempfile::tempdir().expect("tempdir");
    let dir = StateDir::new(home.path().join("worker"));
    let mut shown = None;
    let result = pair(&platform.url(), &dir, KeyStore::File, |code| {
        shown = Some(code.code.clone())
    })
    .await;
    assert!(matches!(result, Err(PairError::Expired)), "{result:?}");
    assert_eq!(
        dir.load().expect("state"),
        None,
        "nothing is saved for an unconfirmed pairing"
    );
    let late = platform.confirm(&shown.expect("a code was shown"));
    assert!(matches!(late, Err(ConfirmError::Expired)), "{late:?}");
    let unknown = platform.confirm("2345-6789");
    assert!(
        matches!(unknown, Err(ConfirmError::UnknownCode)),
        "{unknown:?}"
    );
    platform.kill();
}

/// The `gremlet` binary, built once. `GREMLET_BIN` names a prebuilt one.
fn gremlet_bin() -> &'static Path {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    binary("gremlet-cli", "gremlet", "GREMLET_BIN", &BIN)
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

fn gremlet(state_dir: &Path) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(gremlet_bin());
    command
        .arg("worker")
        .env("GREMLET_WORKER_STATE_DIR", state_dir)
        .env("RUST_LOG", "info")
        .kill_on_drop(true);
    command
}

#[tokio::test(flavor = "multi_thread")]
async fn the_gremlet_binary_pairs_and_survives_a_gateway_restart() {
    let bin = tokio::task::spawn_blocking(gremlet_bin)
        .await
        .expect("build");
    assert!(bin.exists());
    let store = Arc::new(MemoryStore::new());
    let platform = Platform::start(store.clone(), any_port(), |_| {}).await;
    let home = tempfile::tempdir().expect("tempdir");
    let state_dir = home.path().join("worker");

    // gremlet worker pair: read the code it prints, confirm it as a member.
    let mut pairing = gremlet(&state_dir)
        .args(["pair", "--key-store", "file", "--server", &platform.url()])
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn pair");
    let mut lines = BufReader::new(pairing.stdout.take().expect("stdout")).lines();
    // WRK-3: the command warns, before anyone is asked to confirm, that a code someone else sent
    // must never be confirmed.
    let (code, warned) = tokio::time::timeout(WAIT, async {
        let mut code = None;
        let mut warned = false;
        while let Some(line) = lines.next_line().await.expect("read") {
            if let Some(found) = line.strip_prefix("Pairing code: ") {
                code = Some(found.to_owned());
            }
            if line.starts_with("Never confirm a code someone else sent you") {
                warned = true;
            }
            if line.starts_with("Waiting for confirmation") {
                return (code.expect("gremlet worker pair printed no code"), warned);
            }
        }
        panic!("gremlet worker pair printed no code");
    })
    .await
    .expect("a code within the wait");
    assert!(
        warned,
        "pairing warns never to confirm a code someone else sent"
    );
    let registered = platform.confirm(&code).expect("confirm");
    let status = tokio::time::timeout(WAIT, pairing.wait())
        .await
        .expect("exits")
        .expect("wait");
    assert!(status.success(), "gremlet worker pair: {status}");
    let state = StateDir::new(&state_dir)
        .load()
        .expect("state")
        .expect("saved");
    assert_eq!(state.worker_id, registered.worker_id.to_string());

    // gremlet worker run: online, heartbeating.
    let mut running = gremlet(&state_dir)
        .args([
            "run",
            "--reconnect-min-ms",
            "100",
            "--reconnect-max-ms",
            "500",
        ])
        .spawn()
        .expect("spawn run");
    let first = online(&store, registered.worker_id, None).await;
    let version = liveness(&store, registered.worker_id).await.worker_version;
    assert_eq!(version.as_deref(), Some(gremlet_worker::VERSION));

    // Kill the gateway; the worker process stays up and reconnects to the
    // restarted one.
    let addr = platform.kill();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(
        running.try_wait().expect("try_wait").is_none(),
        "the worker survives the gateway"
    );
    let started = SystemTime::now();
    let platform = Platform::start(store.clone(), addr, |_| {}).await;
    let second = online(&store, registered.worker_id, Some(first)).await;
    assert!(
        liveness(&store, registered.worker_id)
            .await
            .connected_at
            .expect("connected")
            >= started
    );
    assert_ne!(first, second);

    // Revoked: the process exits with code 3 and deletes its key.
    assert!(platform.revoke(registered.worker_id));
    let status = tokio::time::timeout(WAIT, running.wait())
        .await
        .expect("exits")
        .expect("wait");
    assert_eq!(status.code(), Some(3));
    assert!(!state_dir.join("worker.key").exists());
    platform.kill();
}

const FAST: RunOptions = RunOptions {
    reconnect_min: Duration::from_millis(50),
    reconnect_max: Duration::from_millis(300),
};

/// A worker running in this process, stopped when dropped.
struct Running {
    control: gremlet_worker::WorkerControl,
    status: tokio::sync::watch::Receiver<Status>,
    task: tokio::task::JoinHandle<Result<(), RunError>>,
    stop: CancellationToken,
}

impl Running {
    fn start(dir: &StateDir) -> Self {
        let worker = Worker::load(dir.clone(), FAST.clone()).expect("load");
        let control = worker.control();
        let status = worker.status();
        let stop = CancellationToken::new();
        let task = tokio::spawn(worker.run(stop.clone()));
        Self {
            control,
            status,
            task,
            stop,
        }
    }

    async fn finished(mut self) -> Result<(), RunError> {
        tokio::time::timeout(WAIT, &mut self.task)
            .await
            .expect("the worker stops")
            .expect("join")
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

async fn availability(store: &MemoryStore, id: WorkerId, wanted: WorkerAvailability) {
    eventually(&format!("the worker to be {}", wanted.as_str()), || async {
        (liveness(store, id).await.availability == Some(wanted)).then_some(())
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_enrollment_token_registers_machines_until_it_is_used_up() {
    let store = Arc::new(MemoryStore::new());
    let platform = Platform::start(store.clone(), any_port(), |_| {}).await;
    let organization = OrganizationId::new();
    let token = store.add_enrollment_token(
        organization,
        2,
        SystemTime::now() + Duration::from_secs(600),
    );
    let home = tempfile::tempdir().expect("tempdir");
    let dir = |name: &str| StateDir::new(home.path().join(name));

    let first = enroll(
        &platform.url(),
        &dir("first"),
        KeyStore::File,
        &format!("{token}\n"),
    )
    .await
    .expect("the first machine enrolls");
    assert_eq!(first.organization_id, organization.to_string());
    assert_eq!(first.instance_id, INSTANCE);
    let key = dir("first").load_key(KeyStore::File).expect("key");
    assert_eq!(
        first.key_fingerprint,
        fingerprint(&key.verifying_key().to_bytes())
    );
    let worker_id: WorkerId = first.worker_id.parse().expect("worker id");
    let running = Running::start(&dir("first"));
    online(&store, worker_id, None).await;
    drop(running);

    let again = enroll(&platform.url(), &dir("first"), KeyStore::File, &token).await;
    assert!(
        matches!(again, Err(EnrollError::AlreadyPaired(_))),
        "{again:?}"
    );
    enroll(&platform.url(), &dir("second"), KeyStore::File, &token)
        .await
        .expect("the second machine enrolls");
    let refused =
        |result: Result<WorkerState, EnrollError>| matches!(result, Err(EnrollError::Refused(_)));
    assert!(refused(
        enroll(&platform.url(), &dir("third"), KeyStore::File, &token).await
    ));
    assert_eq!(dir("third").load().expect("state"), None);

    let expired = store.add_enrollment_token(organization, 5, SystemTime::now());
    assert!(refused(
        enroll(&platform.url(), &dir("expired"), KeyStore::File, &expired).await
    ));
    let revoked = store.add_enrollment_token(
        organization,
        5,
        SystemTime::now() + Duration::from_secs(600),
    );
    assert!(store.revoke_enrollment_token(&revoked));
    assert!(refused(
        enroll(&platform.url(), &dir("revoked"), KeyStore::File, &revoked).await
    ));
    let usable = store.add_enrollment_token(
        organization,
        5,
        SystemTime::now() + Duration::from_secs(600),
    );
    let other_organization = usable.replacen(
        &organization.uuid().simple().to_string(),
        &OrganizationId::new().uuid().simple().to_string(),
        1,
    );
    for token in ["", "gwe_", "not a token", other_organization.as_str()] {
        assert!(
            refused(enroll(&platform.url(), &dir("forged"), KeyStore::File, token).await),
            "{token:?}"
        );
    }
    platform.kill();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_host_pauses_resumes_and_drains_the_worker() {
    let store = Arc::new(MemoryStore::new());
    let platform = Platform::start(store.clone(), any_port(), |_| {}).await;
    let home = tempfile::tempdir().expect("tempdir");
    let dir = StateDir::new(home.path().join("worker"));
    let (_, registered) = pair_in_process(&platform, &dir).await;
    let id = registered.worker_id;
    let running = Running::start(&dir);
    let first = online(&store, id, None).await;
    availability(&store, id, WorkerAvailability::Accepting).await;

    assert!(running.control.pause());
    availability(&store, id, WorkerAvailability::Paused).await;

    // A paused worker says so when it connects again.
    let addr = platform.kill();
    let platform = Platform::start(store.clone(), addr, |_| {}).await;
    online(&store, id, Some(first)).await;
    assert_eq!(
        liveness(&store, id).await.availability,
        Some(WorkerAvailability::Paused)
    );

    assert!(running.control.resume());
    availability(&store, id, WorkerAvailability::Accepting).await;

    // Draining with no runs: the platform is told, and the worker stops.
    let mut followed = running.control.availability();
    running.control.drain();
    assert!(
        !running.control.pause(),
        "a draining worker cannot be paused"
    );
    assert_eq!(*followed.borrow_and_update(), WorkerAvailability::Draining);
    running
        .finished()
        .await
        .expect("a drained worker stops cleanly");
    availability(&store, id, WorkerAvailability::Draining).await;
    eventually("the worker to be offline", || async {
        (!liveness(&store, id).await.online).then_some(())
    })
    .await;
    platform.kill();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn another_process_reads_and_controls_the_worker_through_its_control_socket() {
    use std::os::unix::fs::PermissionsExt as _;

    let store = Arc::new(MemoryStore::new());
    let platform = Platform::start(store.clone(), any_port(), |_| {}).await;
    let home = tempfile::tempdir().expect("tempdir");
    let dir = StateDir::new(home.path().join("worker"));
    let (state, registered) = pair_in_process(&platform, &dir).await;
    let id = registered.worker_id;
    assert!(matches!(
        ControlClient::connect(&dir).await,
        Err(ControlError::NotRunning)
    ));

    // A socket file left by a process that died does not stop the next one.
    std::fs::write(dir.path().join("control.sock"), b"stale").expect("stale file");
    let running = Running::start(&dir);
    online(&store, id, None).await;
    let mut client = eventually("the control socket", || async {
        ControlClient::connect(&dir).await.ok()
    })
    .await;
    let mode = std::fs::metadata(dir.path().join("control.sock"))
        .expect("socket")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);

    let snapshot = eventually("a connected snapshot", || async {
        let snapshot = ControlClient::connect(&dir)
            .await
            .ok()?
            .status()
            .await
            .ok()?;
        matches!(snapshot.status, Status::Connected { .. }).then_some(snapshot)
    })
    .await;
    assert_eq!(snapshot.worker_id, state.worker_id);
    assert_eq!(snapshot.pid, std::process::id());
    assert_eq!(snapshot.availability, WorkerAvailability::Accepting);

    let paused = client.pause().await.expect("pause");
    assert_eq!(paused.availability, WorkerAvailability::Paused);
    availability(&store, id, WorkerAvailability::Paused).await;
    assert_eq!(
        *running.control.availability().borrow(),
        WorkerAvailability::Paused
    );
    let resumed = client.resume().await.expect("resume");
    assert_eq!(resumed.availability, WorkerAvailability::Accepting);
    availability(&store, id, WorkerAvailability::Accepting).await;

    client.stop().await.expect("stop");
    running
        .finished()
        .await
        .expect("a stopped worker ends cleanly");
    assert!(!dir.path().join("control.sock").exists());
    assert!(matches!(
        ControlClient::connect(&dir).await,
        Err(ControlError::NotRunning)
    ));
    platform.kill();
}

fn outcome(checks: &[gremlet_worker::Check], name: &str) -> gremlet_worker::Check {
    checks
        .iter()
        .find(|check| check.name == name)
        .unwrap_or_else(|| panic!("a {name} check in {checks:#?}"))
        .clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn doctor_passes_a_healthy_worker_and_names_a_fix_for_each_failure() {
    let home = tempfile::tempdir().expect("tempdir");
    let missing = doctor(&StateDir::new(home.path().join("missing"))).await;
    assert_eq!(outcome(&missing, "state directory").outcome, Outcome::Fail);
    assert!(outcome(&missing, "state directory").fix.is_some());
    assert_eq!(outcome(&missing, "server").outcome, Outcome::Skip);

    let store = Arc::new(MemoryStore::new());
    let platform = Platform::start(store.clone(), any_port(), |_| {}).await;
    let dir = StateDir::new(home.path().join("worker"));
    let (_, registered) = pair_in_process(&platform, &dir).await;

    // Only the running worker signs with its key, so with none running the
    // doctor does not ask the platform whether it accepts the key.
    let healthy = doctor(&dir).await;
    for check in &healthy {
        let expected = if check.name == "authentication" {
            Outcome::Skip
        } else {
            Outcome::Pass
        };
        assert_eq!(check.outcome, expected, "{check:#?}");
        assert_eq!(check.fix, None);
    }
    assert!(outcome(&healthy, "process").detail.contains("no process"));
    assert!(
        outcome(&healthy, "authentication")
            .detail
            .contains("no worker is running")
    );

    let running = Running::start(&dir);
    online(&store, registered.worker_id, None).await;
    #[cfg(unix)]
    {
        let checks = eventually("doctor to see the running worker connected", || async {
            let checks = doctor(&dir).await;
            (outcome(&checks, "authentication").outcome == Outcome::Pass).then_some(checks)
        })
        .await;
        let process = outcome(&checks, "process");
        assert_eq!(process.outcome, Outcome::Pass);
        assert!(
            process.detail.contains("running in process"),
            "{process:#?}"
        );
    }
    drop(running);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let key = dir.path().join("worker.key");
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o644)).expect("chmod");
        let check = outcome(&doctor(&dir).await, "key");
        assert_eq!(check.outcome, Outcome::Fail);
        assert!(check.fix.expect("fix").contains("chmod 600"));
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    }

    // The same address now serves another instance.
    let addr = platform.kill();
    let platform = Platform::start(store.clone(), addr, |config| {
        config.instance_id = "another-instance".to_owned();
    })
    .await;
    let check = outcome(&doctor(&dir).await, "instance");
    assert_eq!(check.outcome, Outcome::Fail);
    assert!(check.fix.expect("fix").contains("forget"));
    platform.kill();

    let unreachable = doctor(&dir).await;
    let check = outcome(&unreachable, "server");
    assert_eq!(check.outcome, Outcome::Fail);
    assert!(check.fix.expect("fix").contains("reach"));
    for name in ["instance", "clock", "protocol", "authentication"] {
        assert_eq!(outcome(&unreachable, name).outcome, Outcome::Skip, "{name}");
    }
}

/// An access token for a paired worker, by challenge and response.
async fn access_token(platform: &Platform, dir: &StateDir, state: &WorkerState) -> TokenResponse {
    let api = Api::new(&platform.url()).expect("api");
    let key = dir.load_key(KeyStore::File).expect("key");
    let nonce = api
        .challenge(&state.worker_id)
        .await
        .expect("challenge")
        .nonce;
    let signature = key
        .sign(&auth_message(INSTANCE, &nonce))
        .to_bytes()
        .to_vec();
    api.token(&TokenRequest {
        worker_id: state.worker_id.clone(),
        nonce,
        signature,
    })
    .await
    .expect("token")
}

type Raw =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Open the worker WebSocket with `token`, or without one. Err is the HTTP
/// status of a refused upgrade.
async fn upgrade(platform: &Platform, token: Option<&str>) -> Result<Raw, u16> {
    let mut request = format!("ws://{}{}", platform.addr, paths::CONNECT)
        .into_client_request()
        .expect("request");
    if let Some(token) = token {
        request.headers_mut().insert(
            "authorization",
            format!("Bearer {token}").parse().expect("header"),
        );
    }
    match tokio_tungstenite::connect_async(request).await {
        Ok((socket, _)) => Ok(socket),
        Err(tungstenite::Error::Http(response)) => Err(response.status().as_u16()),
        Err(error) => panic!("upgrade: {error}"),
    }
}

async fn send_frame(socket: &mut Raw, frame: worker_frame::Frame) {
    let bytes = WorkerFrame::from(frame).encode_to_vec();
    socket
        .send(Message::Binary(bytes.into()))
        .await
        .expect("send");
}

/// The next platform frame, skipping pings.
async fn next_frame(socket: &mut Raw) -> Option<platform_frame::Frame> {
    loop {
        match tokio::time::timeout(WAIT, socket.next())
            .await
            .expect("a frame within the wait")?
        {
            Ok(Message::Binary(bytes)) => {
                return PlatformFrame::decode(bytes)
                    .expect("a platform frame")
                    .frame;
            }
            Ok(Message::Ping(_) | Message::Pong(_)) => {}
            _ => return None,
        }
    }
}

/// Send Hello and read Welcome.
async fn hello(socket: &mut Raw, state: &WorkerState) -> Welcome {
    send_frame(
        socket,
        worker_frame::Frame::Hello(Hello {
            worker_id: state.worker_id.clone(),
            protocol: Some(PROTOCOL_VERSION),
            worker_version: gremlet_worker::VERSION.to_owned(),
            ..Hello::default()
        }),
    )
    .await;
    match next_frame(socket).await {
        Some(platform_frame::Frame::Welcome(welcome)) => welcome,
        other => panic!("expected Welcome, got {other:?}"),
    }
}

/// A worker one minor behind, such as one that speaks 1.0 and never sends
/// `CheckpointReady.git_operation`, is answered in its own minor, and the connection
/// records that minor, so the platform knows what that worker's frames cannot carry.
#[tokio::test(flavor = "multi_thread")]
async fn a_worker_one_minor_behind_is_answered_in_its_minor_and_recorded_as_such() {
    let store = Arc::new(MemoryStore::new());
    let platform = Platform::start(store.clone(), any_port(), |_| {}).await;
    let home = tempfile::tempdir().expect("tempdir");
    let dir = StateDir::new(home.path().join("worker"));
    let (state, registered) = pair_in_process(&platform, &dir).await;
    let token = access_token(&platform, &dir, &state).await;
    let mut socket = upgrade(&platform, Some(&token.access_token))
        .await
        .expect("a live token upgrades");
    let older = ProtocolVersion { major: 1, minor: 0 };
    assert_eq!(PROTOCOL_VERSION.minor, 1, "this build speaks 1.1");
    send_frame(
        &mut socket,
        worker_frame::Frame::Hello(Hello {
            worker_id: state.worker_id.clone(),
            protocol: Some(older),
            worker_version: gremlet_worker::VERSION.to_owned(),
            ..Hello::default()
        }),
    )
    .await;
    let welcome = match next_frame(&mut socket).await {
        Some(platform_frame::Frame::Welcome(welcome)) => welcome,
        other => panic!("expected Welcome, got {other:?}"),
    };
    assert_eq!(welcome.protocol, Some(older));
    let recorded = eventually("the connection to be recorded", || async {
        store
            .liveness(registered.worker_id)
            .and_then(|live| live.protocol_minor)
    })
    .await;
    assert_eq!(recorded, 0);
    platform.kill();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_websocket_upgrade_needs_a_live_access_token() {
    let store = Arc::new(MemoryStore::new());
    let platform = Platform::start(store, any_port(), |config| {
        config.token_ttl = Duration::from_secs(5);
    })
    .await;
    let home = tempfile::tempdir().expect("tempdir");
    let dir = StateDir::new(home.path().join("worker"));
    let (state, _) = pair_in_process(&platform, &dir).await;

    assert_eq!(upgrade(&platform, None).await.err(), Some(401));
    assert_eq!(
        upgrade(&platform, Some("gwt_unknown")).await.err(),
        Some(401)
    );
    let token = access_token(&platform, &dir, &state).await;
    let socket = upgrade(&platform, Some(&token.access_token))
        .await
        .expect("a live token upgrades");
    drop(socket);
    eventually("the token to expire", || async {
        (upgrade(&platform, Some(&token.access_token)).await.err() == Some(401)).then_some(())
    })
    .await;
    platform.kill();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connected_worker_gets_a_fresh_token_before_the_old_one_expires() {
    let store = Arc::new(MemoryStore::new());
    let platform = Platform::start(store, any_port(), |config| {
        config.token_ttl = Duration::from_secs(10);
        config.token_refresh_before = Duration::from_secs(9);
        config.heartbeat_interval = Duration::from_secs(5);
        config.offline_after = Duration::from_secs(30);
    })
    .await;
    let home = tempfile::tempdir().expect("tempdir");
    let dir = StateDir::new(home.path().join("worker"));
    let (state, _) = pair_in_process(&platform, &dir).await;
    let first = access_token(&platform, &dir, &state).await;
    let mut socket = upgrade(&platform, Some(&first.access_token))
        .await
        .expect("upgrade");
    hello(&mut socket, &state).await;

    let refresh = loop {
        match next_frame(&mut socket).await {
            Some(platform_frame::Frame::TokenRefresh(refresh)) => break refresh,
            Some(_) => {}
            None => panic!("the connection ended before a token refresh"),
        }
    };
    assert_ne!(refresh.access_token, first.access_token);
    let old_expiry = SystemTime::try_from(first.expires_at.expect("expiry")).expect("time");
    let new_expiry = SystemTime::try_from(refresh.expires_at.expect("expiry")).expect("time");
    assert!(new_expiry > old_expiry);
    drop(socket);
    upgrade(&platform, Some(&refresh.access_token))
        .await
        .expect("the refreshed token upgrades");
    platform.kill();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_gateway_closes_a_silent_connection() {
    let store = Arc::new(MemoryStore::new());
    let platform = Platform::start(store.clone(), any_port(), |config| {
        config.offline_after = Duration::from_millis(500);
    })
    .await;
    let home = tempfile::tempdir().expect("tempdir");
    let dir = StateDir::new(home.path().join("worker"));
    let (state, registered) = pair_in_process(&platform, &dir).await;
    let token = access_token(&platform, &dir, &state).await;
    let mut socket = upgrade(&platform, Some(&token.access_token))
        .await
        .expect("upgrade");
    let welcome = hello(&mut socket, &state).await;
    assert_eq!(
        welcome
            .limits
            .and_then(|limits| limits.offline_after)
            .map(|d| Duration::try_from(d).expect("duration")),
        Some(Duration::from_millis(500))
    );
    assert!(liveness(&store, registered.worker_id).await.online);

    // Send nothing: no heartbeat, no ping.
    match next_frame(&mut socket).await {
        Some(platform_frame::Frame::Close(close)) => {
            assert_eq!(close.code(), CloseCode::Timeout);
        }
        other => panic!("expected Close, got {other:?}"),
    }
    eventually("the silent worker to be offline", || async {
        (!liveness(&store, registered.worker_id).await.online).then_some(())
    })
    .await;
    platform.kill();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_worker_reconnects_when_the_platform_goes_silent() {
    use axum::extract::ws::WebSocketUpgrade;
    use std::sync::atomic::{AtomicUsize, Ordering};

    // A platform that answers authentication and Hello, then never says
    // anything again, not even a pong.
    let connections = Arc::new(AtomicUsize::new(0));
    let router = axum::Router::new()
        .route(
            paths::CHALLENGE,
            axum::routing::post(|| async {
                ChallengeResponse {
                    nonce: vec![7; 32],
                    expires_at: None,
                }
                .encode_to_vec()
            }),
        )
        .route(
            paths::TOKEN,
            axum::routing::post(|| async {
                TokenResponse {
                    access_token: "gwt_silent".to_owned(),
                    expires_at: None,
                }
                .encode_to_vec()
            }),
        )
        .route(
            paths::CONNECT,
            axum::routing::get({
                let connections = connections.clone();
                move |upgrade: WebSocketUpgrade| async move {
                    connections.fetch_add(1, Ordering::SeqCst);
                    upgrade.on_upgrade(|mut socket| async move {
                        let _hello = socket.recv().await;
                        let welcome = Welcome {
                            protocol: Some(PROTOCOL_VERSION),
                            limits: Some(Limits {
                                heartbeat_interval: prost_types::Duration::try_from(
                                    Duration::from_millis(100),
                                )
                                .ok(),
                                offline_after: prost_types::Duration::try_from(
                                    Duration::from_millis(400),
                                )
                                .ok(),
                                ..Limits::default()
                            }),
                            connection_id: Uuid::now_v7().to_string(),
                            ..Welcome::default()
                        };
                        let frame = PlatformFrame::from(platform_frame::Frame::Welcome(welcome));
                        let _ = socket
                            .send(axum::extract::ws::Message::Binary(
                                frame.encode_to_vec().into(),
                            ))
                            .await;
                        std::future::pending::<()>().await;
                        drop(socket);
                    })
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind(any_port())
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move { axum::serve(listener, router).await });

    let home = tempfile::tempdir().expect("tempdir");
    let dir = StateDir::new(home.path().join("worker"));
    let state = WorkerState {
        server_url: format!("http://{addr}"),
        worker_id: WorkerId::new().to_string(),
        organization_id: OrganizationId::new().to_string(),
        instance_id: INSTANCE.to_owned(),
        key_store: KeyStore::File,
        key_fingerprint: "unused".to_owned(),
    };
    dir.save_key(&state, &SigningKey::from_bytes(&[3; 32]))
        .expect("key");
    dir.save(&state).expect("state");
    let mut running = Running::start(&dir);
    tokio::time::timeout(
        WAIT,
        running
            .status
            .wait_for(|s| matches!(s, Status::Connected { .. })),
    )
    .await
    .expect("connected")
    .expect("status");
    tokio::time::timeout(
        WAIT,
        running
            .status
            .wait_for(|s| !matches!(s, Status::Connected { .. })),
    )
    .await
    .expect("the worker notices the silence")
    .expect("status");
    eventually("a second connection", || async {
        (connections.load(Ordering::SeqCst) >= 2).then_some(())
    })
    .await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn the_gremlet_binary_enrolls_and_is_controlled_from_another_process() {
    let bin = tokio::task::spawn_blocking(gremlet_bin)
        .await
        .expect("build");
    assert!(bin.exists());
    let store = Arc::new(MemoryStore::new());
    let platform = Platform::start(store.clone(), any_port(), |_| {}).await;
    let home = tempfile::tempdir().expect("tempdir");
    let state_dir = home.path().join("worker");
    let token_file = home.path().join("token");
    let token = store.add_enrollment_token(
        OrganizationId::new(),
        1,
        SystemTime::now() + Duration::from_secs(600),
    );
    std::fs::write(&token_file, format!("{token}\n")).expect("token file");

    let output = |output: std::process::Output| {
        (
            output.status,
            String::from_utf8_lossy(&output.stdout).into_owned(),
        )
    };
    let (status, stdout) = output(
        gremlet(&state_dir)
            .args(["enroll", "--key-store", "file", "--server", &platform.url()])
            .arg("--token-file")
            .arg(&token_file)
            .output()
            .await
            .expect("enroll"),
    );
    assert!(status.success(), "gremlet worker enroll: {status} {stdout}");
    assert!(stdout.contains("Enrolled as worker"), "{stdout}");
    let state = StateDir::new(&state_dir)
        .load()
        .expect("state")
        .expect("saved");
    let id: WorkerId = state.worker_id.parse().expect("worker id");

    let (status, stdout) = output(
        gremlet(&state_dir)
            .arg("doctor")
            .output()
            .await
            .expect("doctor"),
    );
    assert!(
        status.success(),
        "gremlet worker doctor: {status}\n{stdout}"
    );
    assert!(!stdout.contains("FAIL"), "{stdout}");

    let mut running = gremlet(&state_dir)
        .args([
            "run",
            "--reconnect-min-ms",
            "100",
            "--reconnect-max-ms",
            "500",
        ])
        .spawn()
        .expect("spawn run");
    online(&store, id, None).await;
    let stdout = eventually(
        "gremlet worker status to see the worker connected",
        || async {
            let (status, stdout) = output(
                gremlet(&state_dir)
                    .arg("status")
                    .output()
                    .await
                    .expect("status"),
            );
            (status.success() && stdout.contains("Connection:   connected")).then_some(stdout)
        },
    )
    .await;
    assert!(stdout.contains("Running:      yes"), "{stdout}");
    assert!(stdout.contains("Availability: accepting"), "{stdout}");

    let (status, stdout) = output(
        gremlet(&state_dir)
            .arg("pause")
            .output()
            .await
            .expect("pause"),
    );
    assert!(status.success(), "gremlet worker pause: {status} {stdout}");
    assert!(stdout.contains("Availability: paused"), "{stdout}");
    availability(&store, id, WorkerAvailability::Paused).await;

    let (status, _) = output(
        gremlet(&state_dir)
            .arg("stop")
            .output()
            .await
            .expect("stop"),
    );
    assert!(status.success());
    let exited = tokio::time::timeout(WAIT, running.wait())
        .await
        .expect("exits")
        .expect("wait");
    assert!(exited.success(), "gremlet worker run after stop: {exited}");
    let (status, stdout) = output(
        gremlet(&state_dir)
            .arg("status")
            .output()
            .await
            .expect("status"),
    );
    assert!(status.success());
    assert!(stdout.contains("Running:      no"), "{stdout}");
    let (status, _) = output(
        gremlet(&state_dir)
            .arg("pause")
            .output()
            .await
            .expect("pause"),
    );
    assert!(
        !status.success(),
        "pausing a worker that is not running fails"
    );
    platform.kill();
}
