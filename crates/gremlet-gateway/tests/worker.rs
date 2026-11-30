//! End to end: an in-process gateway on an in-memory store, and a real worker,
//! both the library and the `gremlet` binary. Pair, connect, heartbeat, crash
//! the gateway, restart it, reconnect, revoke.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use ed25519_dalek::{Signer as _, SigningKey};
use tokio::io::{AsyncBufReadExt as _, BufReader};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use gremlet_gateway::store::{Liveness, WorkerStatus};
use gremlet_gateway::{
    ConfirmError, Gateway, GatewayConfig, MemoryStore, WorkerPlacement, WorkerStore,
};
use gremlet_proto::auth_message;
use gremlet_proto::v1::TokenRequest;
use gremlet_worker::{
    Api, ApiError, KeyStore, PairError, RunError, RunOptions, StateDir, Status, Worker, pair,
};

const INSTANCE: &str = "test-instance";
const WAIT: Duration = Duration::from_secs(20);

fn config(addr: SocketAddr) -> GatewayConfig {
    let mut config = GatewayConfig::new(INSTANCE, format!("http://{addr}"));
    config.heartbeat_interval = Duration::from_millis(100);
    config.offline_after = Duration::from_secs(2);
    config.pairing_poll_timeout = Duration::from_secs(2);
    config.pairing_poll_interval = Duration::from_millis(20);
    config
}

/// A gateway in its own runtime, so that dropping the runtime kills it the way
/// a process dies: every task and socket gone at once, nothing written.
struct Platform {
    runtime: Option<tokio::runtime::Runtime>,
    gateway: Gateway,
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
        let gateway = Gateway::new(config, store);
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
            addr,
        }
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

fn placement() -> WorkerPlacement {
    WorkerPlacement {
        organization_id: Uuid::now_v7(),
        owner_member_id: Some(Uuid::now_v7()),
        ..WorkerPlacement::default()
    }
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

async fn liveness(store: &MemoryStore, id: Uuid) -> Liveness {
    store
        .worker(id)
        .await
        .expect("store")
        .expect("worker exists")
        .liveness
}

/// Wait until the worker is online on a connection other than `not`, and has
/// sent heartbeats on it; returns that connection.
async fn online(store: &MemoryStore, id: Uuid, not: Option<Uuid>) -> Uuid {
    let (connection, connected_at) = eventually("the worker to be online", || async {
        let live = liveness(store, id).await;
        (live.status == WorkerStatus::Online && live.connection_id != not).then(|| {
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
) -> (gremlet_worker::WorkerState, gremlet_gateway::Worker) {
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
        .gateway
        .confirm_pairing(&code.code.to_lowercase(), placement())
        .await
        .expect("confirm");
    assert_eq!(
        gremlet_gateway::fingerprint(&worker.registration.public_key),
        code.key_fingerprint
    );
    let state = pairing.await.expect("join").expect("paired");
    assert_eq!(state.worker_id, worker.id.to_string());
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

    let first = online(&store, registered.id, None).await;
    status
        .wait_for(|s| matches!(s, Status::Connected { connection_id } if *connection_id == first.to_string()))
        .await
        .expect("status");

    // The gateway dies. The worker keeps running and waits to reconnect.
    let addr = platform.kill();
    status
        .wait_for(|s| {
            *s != Status::Connected {
                connection_id: first.to_string(),
            }
        })
        .await
        .expect("status");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!running.is_finished(), "the worker survives the gateway");

    // The gateway comes back on the same address; the worker reconnects.
    let platform = Platform::start(store.clone(), addr, |_| {}).await;
    let second = online(&store, registered.id, Some(first)).await;
    assert_ne!(first, second);

    // An orderly shutdown marks the worker offline and refuses reconnects.
    platform.gateway.shutdown();
    eventually("the worker to be offline", || async {
        (liveness(&store, registered.id).await.status == WorkerStatus::Offline).then_some(())
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        liveness(&store, registered.id).await.status,
        WorkerStatus::Offline
    );
    let addr = platform.kill();

    // A new replica; then the member revokes the worker. It stops and forgets
    // its key.
    let platform = Platform::start(store.clone(), addr, |_| {}).await;
    online(&store, registered.id, Some(second)).await;
    assert!(
        platform
            .gateway
            .revoke_worker(registered.id)
            .await
            .expect("revoke")
    );
    let result = tokio::time::timeout(WAIT, running)
        .await
        .expect("stops")
        .expect("join");
    assert!(matches!(result, Err(RunError::Revoked)), "{result:?}");
    assert_eq!(dir.load().expect("state"), None);
    eventually("the worker to be offline", || async {
        (liveness(&store, registered.id).await.status == WorkerStatus::Offline).then_some(())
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
    let unknown = api.challenge(&Uuid::now_v7().to_string()).await;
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
    let late = platform
        .gateway
        .confirm_pairing(&shown.expect("a code was shown"), placement())
        .await;
    assert!(matches!(late, Err(ConfirmError::Expired)), "{late:?}");
    let unknown = platform
        .gateway
        .confirm_pairing("2345-6789", placement())
        .await;
    assert!(
        matches!(unknown, Err(ConfirmError::UnknownCode)),
        "{unknown:?}"
    );
    platform.kill();
}

/// The `gremlet` binary, built once. `GREMLET_BIN` names a prebuilt one.
fn gremlet_bin() -> &'static Path {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    BIN.get_or_init(|| {
        if let Some(path) = std::env::var_os("GREMLET_BIN") {
            return PathBuf::from(path);
        }
        let output = std::process::Command::new(env!("CARGO"))
            .args([
                "build",
                "--locked",
                "-p",
                "gremlet-cli",
                "--bin",
                "gremlet",
                "--message-format=json",
            ])
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .stderr(Stdio::inherit())
            .output()
            .expect("cargo build runs");
        assert!(output.status.success(), "cargo build -p gremlet-cli failed");
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter(|message| {
                message["reason"] == "compiler-artifact" && message["target"]["name"] == "gremlet"
            })
            .find_map(|message| message["executable"].as_str().map(PathBuf::from))
            .expect("cargo reported the gremlet executable")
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
    let code = tokio::time::timeout(WAIT, async {
        while let Some(line) = lines.next_line().await.expect("read") {
            if let Some(code) = line.strip_prefix("Pairing code: ") {
                return code.to_owned();
            }
        }
        panic!("gremlet worker pair printed no code");
    })
    .await
    .expect("a code within the wait");
    let registered = platform
        .gateway
        .confirm_pairing(&code, placement())
        .await
        .expect("confirm");
    let status = tokio::time::timeout(WAIT, pairing.wait())
        .await
        .expect("exits")
        .expect("wait");
    assert!(status.success(), "gremlet worker pair: {status}");
    let state = StateDir::new(&state_dir)
        .load()
        .expect("state")
        .expect("saved");
    assert_eq!(state.worker_id, registered.id.to_string());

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
    let first = online(&store, registered.id, None).await;
    let version = liveness(&store, registered.id).await.worker_version;
    assert_eq!(version.as_deref(), Some(gremlet_worker::VERSION));

    // Kill the gateway; the worker process stays up and reconnects to the
    // restarted one.
    let addr = platform.kill();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(
        running.try_wait().expect("try_wait").is_none(),
        "the worker survives the gateway"
    );
    let platform = Platform::start(store.clone(), addr, |_| {}).await;
    let started = SystemTime::now();
    let second = online(&store, registered.id, Some(first)).await;
    assert!(
        liveness(&store, registered.id)
            .await
            .connected_at
            .expect("connected")
            >= started
    );
    assert_ne!(first, second);

    // Revoked: the process exits with code 3 and deletes its key.
    assert!(
        platform
            .gateway
            .revoke_worker(registered.id)
            .await
            .expect("revoke")
    );
    let status = tokio::time::timeout(WAIT, running.wait())
        .await
        .expect("exits")
        .expect("wait");
    assert_eq!(status.code(), Some(3));
    assert!(!state_dir.join("worker.key").exists());
    platform.kill();
}
