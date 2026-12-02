//! End to end: the sign-in terminal and account presence (AGT-4, WRK-5; architecture section
//! 10.4) between an in-process gateway on an in-memory store and a real worker whose accounts
//! sign in with the stub harness. No provider is involved: the stub's sign-in asks for a code
//! and writes a fake login into the account home. This is the automated stand-in for US-07.1,
//! which is a manual test with a real harness.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::Value;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::{self, Message};
use tokio_util::sync::CancellationToken;

use gremlet_core::id::{AccountId, MemberId, OrganizationId, TerminalId, WorkerId};
use gremlet_core::model::{Harness, PresenceState};
use gremlet_core::worker::{AccountReport, SignInTerminal, parse_terminal_ticket, terminal_ticket};
use gremlet_gateway::{Gateway, GatewayConfig, MemoryStore, TERMINAL_PROTOCOL, normalize_code};
use gremlet_harness::HarnessAdapter;
use gremlet_harness::stub::StubAdapter;
use gremlet_worker::{Accounts, KeyStore, RunOptions, StateDir, Status, Worker, pair};

const WAIT: Duration = Duration::from_secs(60);

fn stub_bin() -> &'static Path {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    binary(
        "gremlet-harness",
        "gremlet-stub-harness",
        "GREMLET_STUB_HARNESS_BIN",
        &BIN,
    )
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

struct Setup {
    _dir: tempfile::TempDir,
    state: PathBuf,
    store: Arc<MemoryStore>,
    gateway: Gateway,
    addr: std::net::SocketAddr,
    org: OrganizationId,
    worker: WorkerId,
    stop: CancellationToken,
}

impl Drop for Setup {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

/// A gateway, and a paired worker connected to it whose accounts sign in with the stub.
async fn setup() -> Setup {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("bound");
    let mut config = GatewayConfig::new("test-instance", Some(format!("http://{addr}")));
    config.heartbeat_interval = Duration::from_millis(100);
    config.pairing_poll_interval = Duration::from_millis(20);
    let store = Arc::new(MemoryStore::new());
    let gateway = Gateway::new(config, store.clone());
    let router = gateway.router();
    tokio::spawn(async move { axum::serve(listener, router).await.expect("serve") });

    let dir = tempfile::tempdir().expect("dir");
    let state = dir.path().join("state");
    let state_dir = StateDir::new(state.clone());
    let (code_tx, code_rx) = tokio::sync::oneshot::channel();
    let url = format!("http://{addr}");
    let pairing_dir = state_dir.clone();
    let pairing = tokio::spawn(async move {
        pair(&url, &pairing_dir, KeyStore::File, |code| {
            let _ = code_tx.send(code.clone());
        })
        .await
    });
    let code = code_rx.await.expect("a code");
    let credential = store
        .confirm_pairing(
            &normalize_code(&code.code),
            OrganizationId::new(),
            SystemTime::now(),
        )
        .expect("confirm");
    pairing.await.expect("join").expect("paired");

    let stub: Arc<dyn HarnessAdapter> = Arc::new(StubAdapter::new(
        stub_bin(),
        dir.path().join("unused-script.json"),
    ));
    let accounts = Accounts::new(&state, BTreeMap::from([("claude_code".to_owned(), stub)]));
    let options = RunOptions {
        reconnect_min: Duration::from_millis(20),
        reconnect_max: Duration::from_millis(200),
    };
    let worker = Worker::load(state_dir, options)
        .expect("load")
        .with_accounts(accounts);
    let mut status = worker.status();
    let stop = CancellationToken::new();
    tokio::spawn(worker.run(stop.clone()));
    tokio::time::timeout(
        WAIT,
        status.wait_for(|s| matches!(s, Status::Connected { .. })),
    )
    .await
    .expect("connects in time")
    .expect("status");
    Setup {
        _dir: dir,
        state,
        store,
        gateway,
        addr,
        org: credential.organization_id,
        worker: credential.worker_id,
        stop,
    }
}

impl Setup {
    /// A sign-in terminal for a new account, as account.sign_in creates it; its ticket.
    fn terminal(&self, account: AccountId) -> (TerminalId, String) {
        let terminal_id = TerminalId::new();
        let ticket = terminal_ticket(self.org, &terminal_id.uuid().simple().to_string());
        let (_, hash) = parse_terminal_ticket(&ticket).expect("ticket");
        self.store.add_sign_in_terminal(
            SignInTerminal {
                terminal_id,
                organization_id: self.org,
                worker_id: self.worker,
                account_id: account,
                member_id: MemberId::new(),
                harness: "claude_code".to_owned(),
                provider: "anthropic".to_owned(),
            },
            hash,
            SystemTime::now() + Duration::from_secs(60),
        );
        (terminal_id, ticket)
    }

    async fn connect(
        &self,
        terminal: TerminalId,
        protocols: &str,
    ) -> Result<
        tokio_tungstenite::WebSocketStream<
            tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
        >,
        tungstenite::Error,
    > {
        let mut request = format!("ws://{}/terminal/v1/sign-in/{terminal}", self.addr)
            .into_client_request()
            .expect("request");
        request.headers_mut().insert(
            "sec-websocket-protocol",
            HeaderValue::from_str(protocols).expect("header"),
        );
        let (socket, response) = tokio_tungstenite::connect_async(request).await?;
        assert_eq!(
            response
                .headers()
                .get("sec-websocket-protocol")
                .map(|v| v.to_str().ok()),
            Some(Some(TERMINAL_PROTOCOL)),
            "the gateway answers with the terminal protocol alone, never echoing the ticket"
        );
        Ok(socket)
    }
}

fn status(error: tungstenite::Error) -> u16 {
    match error {
        tungstenite::Error::Http(response) => response.status().as_u16(),
        other => panic!("expected an HTTP refusal, got {other}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_signs_in_through_a_terminal_that_runs_only_the_sign_in_command() {
    let setup = setup().await;
    assert_eq!(
        setup.store.accounts(setup.worker),
        [AccountReport {
            harness: Harness::ClaudeCode,
            state: PresenceState::SignedOut,
            providers: Vec::new(),
        }],
        "the worker reports each harness's login, signed out before any sign-in"
    );
    let account = AccountId::new();
    let (terminal, ticket) = setup.terminal(account);

    assert_eq!(
        status(
            setup
                .connect(terminal, TERMINAL_PROTOCOL)
                .await
                .expect_err("no ticket")
        ),
        401
    );
    let mut socket = setup
        .connect(terminal, &format!("{TERMINAL_PROTOCOL}, {ticket}"))
        .await
        .expect("the ticket opens the terminal");

    let mut seen = String::new();
    let mut typed = false;
    let end = tokio::time::timeout(WAIT, async {
        loop {
            match socket
                .next()
                .await
                .expect("the terminal ends with a message")
                .expect("message")
            {
                Message::Binary(bytes) => {
                    seen.push_str(&String::from_utf8_lossy(&bytes));
                    if !typed && seen.contains("paste the code here") {
                        typed = true;
                        let code = "4321; touch pwned\r".as_bytes().to_vec();
                        socket
                            .send(Message::Binary(code.into()))
                            .await
                            .expect("send");
                    }
                }
                Message::Text(text) => break serde_json::from_str::<Value>(&text).expect("json"),
                _ => {}
            }
        }
    })
    .await
    .expect("the sign-in ends in time");
    assert_eq!(
        end,
        serde_json::json!({ "closed": true, "exit_code": 0 }),
        "{seen}"
    );
    assert!(seen.contains("Signed in as member@example.test"), "{seen}");

    let home = setup.state.join("homes").join("stub");
    assert!(
        home.join("login.json").is_file(),
        "the login is where the harness keeps it"
    );
    assert!(
        !home.join("pwned").exists() && !setup.state.join("pwned").exists(),
        "what the member types goes to the sign-in command, not to a shell"
    );

    let reported = eventually("the worker to report the login signed in", || async {
        let accounts = setup.store.accounts(setup.worker);
        accounts
            .iter()
            .any(|a| a.state == PresenceState::SignedIn)
            .then_some(accounts)
    })
    .await;
    assert_eq!(
        reported,
        [AccountReport {
            harness: Harness::ClaudeCode,
            state: PresenceState::SignedIn,
            providers: vec!["anthropic".to_owned()],
        }]
    );

    assert_eq!(
        status(
            setup
                .connect(terminal, &format!("{TERMINAL_PROTOCOL}, {ticket}"))
                .await
                .expect_err("a used ticket")
        ),
        404,
        "a ticket opens its terminal once"
    );
    let _ = setup.gateway.config();
}

#[tokio::test(flavor = "multi_thread")]
async fn closing_the_client_ends_the_sign_in_command_and_a_ticket_opens_nothing_else() {
    let setup = setup().await;
    let account = AccountId::new();
    let (terminal, ticket) = setup.terminal(account);
    let (other, _) = setup.terminal(AccountId::new());
    assert_eq!(
        status(
            setup
                .connect(other, &format!("{TERMINAL_PROTOCOL}, {ticket}"))
                .await
                .expect_err("another terminal's ticket")
        ),
        404
    );
    let mut socket = setup
        .connect(terminal, &format!("{TERMINAL_PROTOCOL}, {ticket}"))
        .await
        .expect("open");
    tokio::time::timeout(WAIT, async {
        let mut seen = String::new();
        while !seen.contains("paste the code here") {
            if let Some(Ok(Message::Binary(bytes))) = socket.next().await {
                seen.push_str(&String::from_utf8_lossy(&bytes));
            }
        }
    })
    .await
    .expect("the prompt in time");
    socket.close(None).await.expect("close");
    drop(socket);

    let reported = eventually("the worker to report the home signed out", || async {
        let accounts = setup.store.accounts(setup.worker);
        (!accounts.is_empty()).then_some(accounts)
    })
    .await;
    assert_eq!(
        reported,
        [AccountReport {
            harness: Harness::ClaudeCode,
            state: PresenceState::SignedOut,
            providers: Vec::new(),
        }],
        "the sign-in command was ended before a login was stored"
    );
    let home = setup.state.join("homes").join("stub");
    assert!(!home.join("login.json").exists());
}

/// TMW-119 (section 4.3): a worker's Hello is its first frame as soon as the socket opens, even
/// when reading its harnesses and logins takes longer than the gateway waits for Hello. A
/// freshly paired worker reads them cold, which once got its first connection closed with "the
/// first frame must be Hello" before it reconnected.
#[cfg(unix)]
#[tokio::test]
async fn a_worker_whose_harnesses_answer_slowly_is_welcomed_on_its_first_connection() {
    use std::os::unix::fs::PermissionsExt as _;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("bound");
    let mut config = GatewayConfig::new("test-instance", Some(format!("http://{addr}")));
    config.pairing_poll_interval = Duration::from_millis(20);
    config.hello_timeout = Duration::from_millis(300);
    let store = Arc::new(MemoryStore::new());
    let gateway = Gateway::new(config, store.clone());
    let router = gateway.router();
    tokio::spawn(async move { axum::serve(listener, router).await.expect("serve") });

    let dir = tempfile::tempdir().expect("dir");
    let slow = dir.path().join("slow-stub");
    std::fs::write(
        &slow,
        format!(
            "#!/bin/sh\nsleep 0.5\nexec '{}' \"$@\"\n",
            stub_bin().display()
        ),
    )
    .expect("write");
    std::fs::set_permissions(&slow, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let state = dir.path().join("state");
    let state_dir = StateDir::new(state.clone());
    let (code_tx, code_rx) = tokio::sync::oneshot::channel();
    let url = format!("http://{addr}");
    let pairing_dir = state_dir.clone();
    let pairing = tokio::spawn(async move {
        pair(&url, &pairing_dir, KeyStore::File, |code| {
            let _ = code_tx.send(code.clone());
        })
        .await
    });
    let code = code_rx.await.expect("a code");
    store
        .confirm_pairing(
            &normalize_code(&code.code),
            OrganizationId::new(),
            SystemTime::now(),
        )
        .expect("confirm");
    pairing.await.expect("join").expect("paired");

    let stub: Arc<dyn HarnessAdapter> = Arc::new(StubAdapter::new(
        &slow,
        dir.path().join("unused-script.json"),
    ));
    let accounts = Accounts::new(&state, BTreeMap::from([("claude_code".to_owned(), stub)]));
    let options = RunOptions {
        reconnect_min: Duration::from_secs(30),
        reconnect_max: Duration::from_secs(30),
    };
    let worker = Worker::load(state_dir, options)
        .expect("load")
        .with_accounts(accounts);
    let mut status = worker.status();
    let stop = CancellationToken::new();
    tokio::spawn(worker.run(stop.clone()));
    let started = Instant::now();
    tokio::time::timeout(
        Duration::from_secs(20),
        status.wait_for(|s| matches!(s, Status::Connected { .. })),
    )
    .await
    .expect("welcomed on the first connection, not after a reconnect 30 s later")
    .expect("status");
    assert!(
        started.elapsed() >= Duration::from_secs(1),
        "the harnesses answered slowly, so the inventory took longer than the gateway's wait for Hello"
    );
    stop.cancel();
}
