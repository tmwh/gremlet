//! The desktop app's native half against an in-process gateway: the host
//! pairs this (temporary) computer, the test confirms the pairing in place of
//! a signed-in member, and the embedded worker connects, yields to another
//! process, and stops cleanly. Nothing here touches the real worker state or
//! the keychain: the host runs isolated in a temporary directory.

use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::net::TcpListener;
use uuid::Uuid;

use gremlet_desktop_host::{DesktopHost, HostError, Paths, WorkerPhase};
use gremlet_gateway::store::WorkerStatus;
use gremlet_gateway::{Gateway, GatewayConfig, MemoryStore, WorkerPlacement, WorkerStore};
use gremlet_worker::RunOptions;

const WAIT: Duration = Duration::from_secs(20);

async fn platform() -> (Gateway, Arc<MemoryStore>, String) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let mut config = GatewayConfig::new("test-instance", format!("http://{addr}"));
    config.heartbeat_interval = Duration::from_millis(100);
    config.pairing_poll_timeout = Duration::from_secs(2);
    config.pairing_poll_interval = Duration::from_millis(20);
    let store = Arc::new(MemoryStore::new());
    let gateway = Gateway::new(config, store.clone());
    let router = gateway.router();
    tokio::spawn(async move { axum::serve(listener, router).await.expect("serve") });
    (gateway, store, format!("http://{addr}"))
}

fn host(home: &std::path::Path) -> Arc<DesktopHost> {
    let options = RunOptions {
        reconnect_min: Duration::from_millis(50),
        reconnect_max: Duration::from_millis(300),
    };
    DesktopHost::new(Paths::isolated(home), options).expect("host")
}

async fn phase(host: &DesktopHost, wanted: WorkerPhase) {
    let mut changes = host.subscribe();
    tokio::time::timeout(WAIT, changes.wait_for(|view| view.phase == wanted))
        .await
        .unwrap_or_else(|_| panic!("timed out waiting for {wanted:?}, now {:?}", host.view()))
        .expect("host alive");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_host_pairs_runs_yields_to_another_process_and_stops_cleanly() {
    let (gateway, store, url) = platform().await;
    let home = tempfile::tempdir().expect("tempdir");
    let app = host(home.path());

    assert_eq!(app.instance_url().expect("settings"), None);
    assert!(matches!(
        app.start_pairing().await,
        Err(HostError::NoInstance)
    ));
    assert_eq!(app.set_instance_url(&format!("{url}/")).expect("set"), url);
    assert_eq!(app.instance_url().expect("settings"), Some(url.clone()));

    app.start_worker();
    assert_eq!(app.view().phase, WorkerPhase::NotPaired);

    let info = app.start_pairing().await.expect("pairing starts");
    assert!(!info.pairing_id.is_empty());
    assert!(!info.hostname.is_empty());
    assert!(!info.key_fingerprint.is_empty());
    assert_eq!(app.view().phase, WorkerPhase::Pairing);
    assert_eq!(app.view().pairing.as_ref(), Some(&info));
    assert!(matches!(
        app.start_pairing().await,
        Err(HostError::PairingInProgress)
    ));

    let confirmed = gateway
        .confirm_pairing(
            &info.code,
            WorkerPlacement {
                organization_id: Uuid::now_v7(),
                owner_member_id: Some(Uuid::now_v7()),
                ..WorkerPlacement::default()
            },
        )
        .await
        .expect("confirm");
    assert_eq!(
        gremlet_gateway::fingerprint(&confirmed.registration.public_key),
        info.key_fingerprint
    );

    phase(&app, WorkerPhase::Online).await;
    let view = app.view();
    assert_eq!(view.worker_id, Some(confirmed.id.to_string()));
    assert_eq!(view.server_url, Some(url.clone()));
    assert!(view.pairing.is_none());
    assert!(matches!(
        app.start_pairing().await,
        Err(HostError::AlreadyPaired)
    ));

    let second = host(home.path());
    second.start_worker();
    assert_eq!(second.view().phase, WorkerPhase::RunningElsewhere);
    second.shutdown().await;
    assert_eq!(
        app.view().phase,
        WorkerPhase::Online,
        "the first keeps running"
    );

    app.stop_worker().await;
    let deadline = Instant::now() + WAIT;
    while store
        .worker(confirmed.id)
        .await
        .expect("store")
        .expect("worker")
        .liveness
        .status
        == WorkerStatus::Online
    {
        assert!(Instant::now() < deadline, "the platform never saw it leave");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    app.shutdown().await;

    let again = host(home.path());
    again.start_worker();
    phase(&again, WorkerPhase::Online).await;
    again.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelling_a_pairing_leaves_the_computer_unpaired() {
    let (_gateway, _store, url) = platform().await;
    let home = tempfile::tempdir().expect("tempdir");
    let app = host(home.path());
    app.set_instance_url(&url).expect("set");

    app.start_pairing().await.expect("pairing starts");
    app.cancel_pairing();
    assert_eq!(app.view().phase, WorkerPhase::NotPaired);
    app.start_pairing().await.expect("a new pairing can start");
    app.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn pairing_with_an_unreachable_instance_reports_why() {
    let home = tempfile::tempdir().expect("tempdir");
    let app = host(home.path());
    app.set_instance_url("http://127.0.0.1:9").expect("set");
    let error = app.start_pairing().await.expect_err("nothing listens");
    assert!(!error.to_string().is_empty());
    assert_eq!(app.view().phase, WorkerPhase::NotPaired);
    assert!(app.view().detail.is_some());
    app.shutdown().await;
}
