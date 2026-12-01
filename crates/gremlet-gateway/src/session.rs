//! One worker's WebSocket session: Hello and Welcome, heartbeats, token
//! refresh, and the end of the connection (sections 4.3 and 4.6).

use std::time::{Duration, SystemTime};

use axum::extract::ws::{Message, WebSocket};
use prost::Message as _;
use tokio::time::{Instant, sleep_until, timeout};
use uuid::Uuid;

use gremlet_proto::v1::{
    AccountPresence, AvailabilityState, Close, CloseCode, FetchShape, Hello, Limits, PlatformFrame,
    RepositoryHolding, RunReconcile, RunReconcileAction, TokenRefresh, Unsupported, Welcome,
    WorkerFrame, platform_frame, worker_frame,
};
use gremlet_proto::{PROTOCOL_VERSION, WORKER_FRAME_FIELDS, negotiate, unknown_field};

use crate::{Gateway, http};
use gremlet_core::id::WorkerId;
use gremlet_core::model::{PresenceState, WorkerAvailability};
use gremlet_core::worker::{AccountReport, Connection, Presence, WorkerCredential};

/// How long a closing side waits for the other to close.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

/// Feature strings this gateway accepts.
const FEATURES: &[&str] = &[gremlet_proto::features::AVAILABILITY];

fn availability(state: AvailabilityState) -> WorkerAvailability {
    match state {
        AvailabilityState::Unspecified | AvailabilityState::Accepting => {
            WorkerAvailability::Accepting
        }
        AvailabilityState::Paused => WorkerAvailability::Paused,
        AvailabilityState::Draining => WorkerAvailability::Draining,
    }
}

/// How a session ended.
enum End {
    /// Close the socket after sending `Close` with this code.
    Close(CloseCode, &'static str),
    /// The worker went away or the socket failed.
    Gone,
}

pub(crate) async fn run(
    gateway: Gateway,
    credential: WorkerCredential,
    token_expires_at: SystemTime,
    mut socket: WebSocket,
) {
    let worker_id = credential.worker_id;
    let config = gateway.config().clone();
    let hello = match timeout(config.hello_timeout, socket.recv()).await {
        Ok(Some(Ok(Message::Binary(bytes)))) => {
            WorkerFrame::decode(bytes).ok().and_then(|f| f.frame)
        }
        _ => None,
    };
    let Some(worker_frame::Frame::Hello(hello)) = hello else {
        close(
            &mut socket,
            CloseCode::ProtocolError,
            "the first frame must be Hello",
        )
        .await;
        return;
    };
    if hello.worker_id != worker_id.to_string() {
        close(
            &mut socket,
            CloseCode::ProtocolError,
            "Hello names another worker",
        )
        .await;
        return;
    }
    let Some(protocol) = hello
        .protocol
        .and_then(|theirs| negotiate(PROTOCOL_VERSION, theirs))
    else {
        let frame = Close {
            code: CloseCode::UpgradeRequired.into(),
            message: "the worker protocol versions are incompatible".to_owned(),
            upgrade_url: config.upgrade_url.clone(),
        };
        let _ = send(&mut socket, platform_frame::Frame::Close(frame)).await;
        let _ = socket.send(Message::Close(None)).await;
        return;
    };

    let connection_id = Uuid::now_v7();
    let connected = gateway
        .store()
        .connected(
            &credential,
            Connection {
                connection_id,
                gateway_replica: config.replica_id.clone(),
                at: SystemTime::now(),
                worker_version: hello.worker_version.clone(),
                availability: availability(hello.availability()),
            },
        )
        .await;
    if let Err(error) = connected {
        tracing::error!(%error, %worker_id, "could not record the connection");
        close(&mut socket, CloseCode::GoingAway, "storage failed").await;
        return;
    }
    let (replaced, mut outbound) = gateway.register(worker_id, connection_id);
    if let Some(inventory) = &hello.inventory
        && let Err(error) = gateway
            .store()
            .set_accounts(
                &credential,
                connection_id,
                account_reports(&inventory.accounts),
                SystemTime::now(),
            )
            .await
    {
        tracing::error!(%error, %worker_id, "could not record the account homes");
    }
    tracing::info!(
        %worker_id,
        %connection_id,
        version = %hello.worker_version,
        hostname = hello.inventory.as_ref().map_or("", |i| i.hostname.as_str()),
        "worker connected"
    );

    let end = match send(
        &mut socket,
        platform_frame::Frame::Welcome(welcome(&gateway, &hello, protocol, connection_id)),
    )
    .await
    {
        Ok(()) => {
            serve(
                &gateway,
                &credential,
                connection_id,
                token_expires_at,
                &replaced,
                &mut outbound,
                &mut socket,
            )
            .await
        }
        Err(()) => End::Gone,
    };

    gateway.unregister(worker_id, connection_id);
    if let End::Close(code, message) = end {
        close(&mut socket, code, message).await;
    }
    if let Err(error) = gateway
        .store()
        .disconnected(&credential, connection_id, SystemTime::now())
        .await
    {
        tracing::error!(%error, %worker_id, "could not record the disconnection");
    }
    tracing::info!(%worker_id, %connection_id, "worker disconnected");
}

fn welcome(
    gateway: &Gateway,
    hello: &Hello,
    protocol: gremlet_proto::v1::ProtocolVersion,
    connection_id: Uuid,
) -> Welcome {
    let config = gateway.config();
    Welcome {
        protocol: Some(protocol),
        features: hello
            .features
            .iter()
            .filter(|feature| FEATURES.contains(&feature.as_str()))
            .cloned()
            .collect(),
        min_worker_version: config.min_worker_version.clone(),
        recommended_worker_version: config.recommended_worker_version.clone(),
        limits: Some(Limits {
            max_frame_bytes: config.max_frame_bytes,
            event_window_events: 1024,
            event_window_bytes: 4 * 1024 * 1024,
            heartbeat_interval: duration(config.heartbeat_interval),
            offline_after: duration(config.offline_after),
        }),
        // No run reaches a worker before the run lifecycle exists, so every
        // attempt a worker reports is unknown to the platform.
        runs: hello
            .runs
            .iter()
            .map(|run| RunReconcile {
                run_id: run.run_id.clone(),
                attempt: run.attempt,
                action: RunReconcileAction::Unknown.into(),
                resume_from_seq: 0,
            })
            .collect(),
        lost_runs: Vec::new(),
        connection_id: connection_id.to_string(),
        server_time: Some(SystemTime::now().into()),
    }
}

/// A repository a worker reported holding, as the store keeps it (section 7.7).
fn holding(repository: RepositoryHolding) -> gremlet_core::worker::RepositoryHolding {
    gremlet_core::worker::RepositoryHolding {
        fetch: match repository.fetch() {
            FetchShape::Full => "full",
            FetchShape::Shallow => "shallow",
            FetchShape::Blobless | FetchShape::Unspecified => "blobless",
        }
        .to_owned(),
        remote_url: repository.url,
        size_bytes: repository.size_bytes,
        last_fetch_at: repository
            .last_fetch_at
            .and_then(|t| SystemTime::try_from(t).ok()),
        clone_millis: repository.clone_millis,
        warm_checkout: repository.warm_checkout,
    }
}

fn duration(value: Duration) -> Option<prost_types::Duration> {
    prost_types::Duration::try_from(value).ok()
}

async fn serve(
    gateway: &Gateway,
    credential: &WorkerCredential,
    connection_id: Uuid,
    token_expires_at: SystemTime,
    replaced: &tokio_util::sync::CancellationToken,
    outbound: &mut tokio::sync::mpsc::UnboundedReceiver<platform_frame::Frame>,
    socket: &mut WebSocket,
) -> End {
    let config = gateway.config();
    let worker_id = credential.worker_id;
    let mut last_heard = Instant::now();
    let mut refresh_at = refresh_instant(token_expires_at, config.token_refresh_before);
    loop {
        tokio::select! {
            () = gateway.inner.shutdown.cancelled() => {
                return End::Close(CloseCode::GoingAway, "the gateway is shutting down");
            }
            () = replaced.cancelled() => {
                return End::Close(CloseCode::Replaced, "a newer connection took over");
            }
            Some(frame) = outbound.recv() => {
                if send(socket, frame).await.is_err() {
                    return End::Gone;
                }
            }
            () = sleep_until(last_heard + config.offline_after) => {
                tracing::warn!(%worker_id, "no frame within the offline limit");
                return End::Close(CloseCode::Timeout, "nothing heard within the offline limit");
            }
            () = sleep_until(refresh_at) => {
                match http::mint_token(gateway, worker_id).await {
                    Ok((access_token, expires_at)) => {
                        let refresh = TokenRefresh { access_token, expires_at: Some(expires_at.into()) };
                        if send(socket, platform_frame::Frame::TokenRefresh(refresh)).await.is_err() {
                            return End::Gone;
                        }
                        refresh_at = refresh_instant(expires_at, config.token_refresh_before);
                    }
                    Err(error) => {
                        tracing::error!(%error, %worker_id, "could not mint a token");
                        refresh_at = Instant::now() + Duration::from_secs(5);
                    }
                }
            }
            message = socket.recv() => {
                let bytes = match message {
                    None | Some(Err(_)) | Some(Ok(Message::Close(_))) => return End::Gone,
                    Some(Ok(Message::Binary(bytes))) => bytes,
                    Some(Ok(Message::Text(_))) => {
                        return End::Close(CloseCode::ProtocolError, "text messages are not used");
                    }
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => {
                        last_heard = Instant::now();
                        continue;
                    }
                };
                last_heard = Instant::now();
                if let Some(end) = handle(gateway, credential, connection_id, &bytes, socket).await {
                    return end;
                }
            }
        }
    }
}

fn refresh_instant(expires_at: SystemTime, before: Duration) -> Instant {
    let left = expires_at
        .duration_since(SystemTime::now())
        .unwrap_or_default()
        .saturating_sub(before);
    Instant::now() + left
}

async fn handle(
    gateway: &Gateway,
    credential: &WorkerCredential,
    connection_id: Uuid,
    bytes: &[u8],
    socket: &mut WebSocket,
) -> Option<End> {
    let worker_id: WorkerId = credential.worker_id;
    let Ok(frame) = WorkerFrame::decode(bytes) else {
        return Some(End::Close(CloseCode::ProtocolError, "malformed frame"));
    };
    let Some(frame) = frame.frame else {
        if let Some(field) = unknown_field(bytes, WORKER_FRAME_FIELDS) {
            let unsupported = Unsupported {
                frame_field: field,
                frame_kind: String::new(),
            };
            if send(socket, platform_frame::Frame::Unsupported(unsupported))
                .await
                .is_err()
            {
                return Some(End::Gone);
            }
        }
        return None;
    };
    match frame {
        worker_frame::Frame::Heartbeat(beat) => {
            let heard = gateway
                .store()
                .heartbeat(credential, connection_id, SystemTime::now())
                .await;
            if matches!(heard, Ok(Presence::Current)) {
                let holdings = beat.repositories.into_iter().map(holding).collect();
                if let Err(error) = gateway
                    .store()
                    .set_repositories(credential, connection_id, holdings, SystemTime::now())
                    .await
                {
                    tracing::warn!(%worker_id, %error, "could not record the worker's repositories");
                }
            }
            presence(heard, worker_id, "heartbeat")
        }
        worker_frame::Frame::Availability(frame) => {
            let availability = availability(frame.state());
            tracing::info!(%worker_id, availability = availability.as_str(), "worker availability changed");
            presence(
                gateway
                    .store()
                    .set_availability(credential, connection_id, availability)
                    .await,
                worker_id,
                "availability",
            )
        }
        worker_frame::Frame::Hello(_) => Some(End::Close(
            CloseCode::ProtocolError,
            "Hello was already sent",
        )),
        worker_frame::Frame::Close(close) => {
            tracing::info!(%worker_id, code = close.code, message = %close.message, "worker closed the connection");
            Some(End::Gone)
        }
        worker_frame::Frame::Unsupported(unsupported) => {
            tracing::warn!(%worker_id, field = unsupported.frame_field, kind = %unsupported.frame_kind, "worker does not support a frame");
            None
        }
        worker_frame::Frame::Inventory(inventory) => presence(
            gateway
                .store()
                .set_accounts(
                    credential,
                    connection_id,
                    account_reports(&inventory.accounts),
                    SystemTime::now(),
                )
                .await,
            worker_id,
            "account homes",
        ),
        worker_frame::Frame::TerminalOutput(output) => {
            gateway.terminal_output(worker_id, output);
            None
        }
        worker_frame::Frame::CommandAck(_) => None,
        other => {
            // Run frames arrive with the run lifecycle; until then they are
            // answered as unsupported so that a newer worker learns it.
            let unsupported = Unsupported {
                frame_field: unknown_field(bytes, &[]).unwrap_or_default(),
                frame_kind: other.kind().to_owned(),
            };
            send(socket, platform_frame::Frame::Unsupported(unsupported))
                .await
                .err()
                .map(|()| End::Gone)
        }
    }
}

/// The account homes a worker reports, as the store keeps them. A home named by something
/// that is not an account id is left out; a worker reports signed in, signed out, or unknown,
/// and the store decides when signed out means expired.
fn account_reports(accounts: &[AccountPresence]) -> Vec<AccountReport> {
    accounts
        .iter()
        .filter_map(|account| {
            let account_id = account.account_id.parse().ok()?;
            let state = match account.state.as_str() {
                "" if account.signed_in => PresenceState::SignedIn,
                "" => PresenceState::SignedOut,
                "signed_in" => PresenceState::SignedIn,
                "unknown" => PresenceState::Unknown,
                _ => PresenceState::SignedOut,
            };
            Some(AccountReport { account_id, state })
        })
        .collect()
}

/// How a session goes on after the store recorded a frame.
fn presence(
    recorded: Result<Presence, gremlet_core::worker::StoreError>,
    worker_id: WorkerId,
    what: &str,
) -> Option<End> {
    match recorded {
        Ok(Presence::Current) => None,
        Ok(Presence::Replaced) => Some(End::Close(
            CloseCode::Replaced,
            "a newer connection took over",
        )),
        Ok(Presence::Revoked) => Some(End::Close(CloseCode::Revoked, "the worker was revoked")),
        Ok(Presence::Unknown) => Some(End::Close(
            CloseCode::Revoked,
            "the worker no longer exists",
        )),
        Err(error) => {
            tracing::error!(%error, %worker_id, what, "could not record a frame");
            None
        }
    }
}

async fn send(socket: &mut WebSocket, frame: platform_frame::Frame) -> Result<(), ()> {
    let bytes = PlatformFrame::from(frame).encode_to_vec();
    socket
        .send(Message::Binary(bytes.into()))
        .await
        .map_err(|_| ())
}

async fn close(socket: &mut WebSocket, code: CloseCode, message: &str) {
    let frame = Close {
        code: code.into(),
        message: message.to_owned(),
        upgrade_url: String::new(),
    };
    let _ = send(socket, platform_frame::Frame::Close(frame)).await;
    let _ = socket.send(Message::Close(None)).await;
    // Wait for the worker to close its side, so that resetting a socket with
    // unread data cannot discard the Close the worker has not read yet.
    let _ = timeout(CLOSE_TIMEOUT, async {
        while let Some(Ok(message)) = socket.recv().await {
            if matches!(message, Message::Close(_)) {
                break;
            }
        }
    })
    .await;
}
