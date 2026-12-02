//! A fake push service for tests (feature `testing`): it records every push it is sent and
//! answers by the endpoint's path, so a test can have one subscription delivered, one that
//! fails, one the service no longer knows, and one that never answers. [`BrowserKeys`] are a
//! browser's subscription keys, which open what was pushed to them.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use ring::agreement;
use ring::rand::{SecureRandom as _, SystemRandom};

use crate::webpush::{self, AUTH_SECRET_LEN};

/// One push the fake received.
#[derive(Debug, Clone)]
pub struct ReceivedPush {
    /// The endpoint's path, without the leading slash.
    pub path: String,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

/// A running fake push service, stopped when dropped.
pub struct FakePushService {
    addr: SocketAddr,
    received: Arc<Mutex<Vec<ReceivedPush>>>,
    holding: Arc<Mutex<Held>>,
    task: tokio::task::JoinHandle<()>,
}

/// The pushes to a `hang` endpoint the fake still holds, and whether it answers any of them
/// now. The fake's handler future is dropped when the client gives up, so a push leaves the
/// count by itself when its sender stopped waiting.
struct Held {
    unanswered: usize,
    released: tokio::sync::watch::Sender<bool>,
}

/// One push the fake holds: counted in while it is unanswered, and out when the handler
/// finishes or the client gives up.
struct HeldPush(Arc<Mutex<Held>>);

impl Drop for HeldPush {
    fn drop(&mut self) {
        let mut held = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        held.unanswered = held.unanswered.saturating_sub(1);
    }
}

/// What each request of the fake is served with.
#[derive(Clone)]
struct State_ {
    received: Received,
    holding: Arc<Mutex<Held>>,
}

impl Drop for FakePushService {
    fn drop(&mut self) {
        self.task.abort();
    }
}

type Received = Arc<Mutex<Vec<ReceivedPush>>>;

async fn push(
    State(state): State<State_>,
    Path(path): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> StatusCode {
    let State_ { received, holding } = state;
    received
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(ReceivedPush {
            path: path.clone(),
            headers,
            body: body.to_vec(),
        });
    if path.starts_with("hang") {
        let mut released = {
            let mut held = holding
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            held.unanswered += 1;
            held.released.subscribe()
        };
        let _held = HeldPush(holding.clone());
        let _ = released.wait_for(|open| *open).await;
    }
    if path.starts_with("fail") {
        StatusCode::INTERNAL_SERVER_ERROR
    } else if path.starts_with("gone") {
        StatusCode::GONE
    } else {
        StatusCode::CREATED
    }
}

impl FakePushService {
    /// Starts the fake on a loopback port. An endpoint whose path starts with `hang` holds its
    /// push unanswered until the test releases it, `fail` answers 500, `gone` answers 410, and
    /// any other answers 201.
    pub async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await
            .expect("a port for the fake push service");
        let addr = listener.local_addr().expect("the fake's address");
        let received = Received::default();
        let holding = Arc::new(Mutex::new(Held {
            unanswered: 0,
            released: tokio::sync::watch::channel(false).0,
        }));
        let state = State_ {
            received: received.clone(),
            holding: holding.clone(),
        };
        let app = Router::new().route("/{path}", post(push)).with_state(state);
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Self {
            addr,
            received,
            holding,
            task,
        }
    }

    /// The endpoint URL of a subscription at `path`.
    pub fn endpoint(&self, path: &str) -> String {
        format!("http://{}/{path}", self.addr)
    }

    /// How many pushes to a `hang` endpoint the fake holds unanswered now.
    pub fn unanswered(&self) -> usize {
        self.holding
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .unanswered
    }

    /// Answers every push to a `hang` endpoint from now on, and those it still holds.
    pub fn release(&self) {
        let released = self
            .holding
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _ = released.released.send(true);
    }

    /// Every push received so far, in order.
    pub fn received(&self) -> Vec<ReceivedPush> {
        self.received
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

/// A browser's subscription keys.
pub struct BrowserKeys {
    private: agreement::EphemeralPrivateKey,
    /// The uncompressed P-256 public key: the subscription's `p256dh`.
    pub p256dh: Vec<u8>,
    /// The subscription's `auth` secret.
    pub auth: [u8; AUTH_SECRET_LEN],
}

impl BrowserKeys {
    pub fn new() -> Self {
        let rng = SystemRandom::new();
        let private = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng)
            .expect("a P-256 key");
        let p256dh = private
            .compute_public_key()
            .expect("its public key")
            .as_ref()
            .to_vec();
        let mut auth = [0; AUTH_SECRET_LEN];
        rng.fill(&mut auth).expect("an auth secret");
        Self {
            private,
            p256dh,
            auth,
        }
    }

    /// Opens one push message sent to these keys, as the browser does.
    pub fn open(self, body: &[u8]) -> Result<Vec<u8>, webpush::WebPushError> {
        webpush::decrypt(self.private, &self.p256dh, &self.auth, body)
    }
}

impl Default for BrowserKeys {
    fn default() -> Self {
        Self::new()
    }
}
