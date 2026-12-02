//! One worker's WebSocket session: Hello and Welcome, heartbeats, token
//! refresh, run frames, and the end of the connection (sections 4.3 to 4.6).

use std::time::{Duration, SystemTime};

use axum::extract::ws::{Message, WebSocket};
use prost::Message as _;
use tokio::time::{Instant, sleep_until, timeout};
use uuid::Uuid;

use gremlet_proto::v1::{
    AccountPresence, AvailabilityState, Close, CloseCode, FetchShape, Hello, Inventory, Limits,
    PlatformFrame, RepositoryHolding, RunReconcile, RunReconcileAction, TokenRefresh, Unsupported,
    Welcome, WorkerFrame, platform_frame, worker_frame,
};
use gremlet_proto::{PROTOCOL_VERSION, WORKER_FRAME_FIELDS, negotiate, unknown_field};

use crate::runs::{self, Reply, RunSession};
use crate::{Gateway, http};
use gremlet_core::ErrorCode;
use gremlet_core::id::WorkerId;
use gremlet_core::model::{Harness, PresenceState, WorkerAvailability};
use gremlet_core::worker::{
    AccountReport, Capabilities, Connection, HarnessInstallation, Presence, StoreError,
    WorkerCredential,
};

/// How long a closing side waits for the other to close.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

/// Feature strings this gateway accepts.
const FEATURES: &[&str] = &[
    gremlet_proto::features::AVAILABILITY,
    gremlet_proto::features::WORKSPACE_SHARED,
    gremlet_proto::features::WORKSPACE_EXISTING,
    gremlet_proto::features::WORKSPACE_CLONE,
    gremlet_proto::features::WORKSPACE_PREFETCH,
    gremlet_proto::features::RUNTIME_CONTAINER,
    gremlet_proto::features::TERMINAL,
];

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
    let (replaced, mut outbound) = gateway.register(worker_id, connection_id);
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
                features: accepted(&hello.features),
                protocol_minor: protocol.minor,
            },
        )
        .await;
    if let Err(error) = connected {
        tracing::error!(%error, %worker_id, "could not record the connection");
        gateway.unregister(worker_id, connection_id);
        close(&mut socket, CloseCode::GoingAway, "storage failed").await;
        return;
    }
    let reconciled = match gateway.runs() {
        Some(platform) => match platform
            .reconcile_worker(&credential, &runs::held(&hello))
            .await
        {
            Ok(reconciliation) => Some(runs::welcome_runs(reconciliation)),
            Err(error) => {
                tracing::error!(%error, %worker_id, "could not reconcile the worker's runs");
                gateway.unregister(worker_id, connection_id);
                close(&mut socket, CloseCode::GoingAway, "storage failed").await;
                let _ = gateway
                    .store()
                    .disconnected(&credential, connection_id, SystemTime::now())
                    .await;
                return;
            }
        },
        None => None,
    };
    if let Some(inventory) = &hello.inventory
        && let Err(error) =
            set_accounts(&gateway, &credential, connection_id, &inventory.accounts).await
    {
        tracing::error!(%error, %worker_id, "could not record the account homes");
    }
    if let Some(inventory) = &hello.inventory
        && let Err(error) = gateway
            .store()
            .set_capabilities(
                &credential,
                connection_id,
                capabilities(inventory),
                SystemTime::now(),
            )
            .await
    {
        tracing::error!(%error, %worker_id, "could not record what the worker can run");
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
        platform_frame::Frame::Welcome(welcome(
            &gateway,
            &hello,
            protocol,
            connection_id,
            reconciled,
            credential.shared,
        )),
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
    let superseded = replaced.is_cancelled() || matches!(end, End::Close(CloseCode::Replaced, _));
    if let End::Close(code, message) = end {
        close(&mut socket, code, message).await;
    }
    if !superseded
        && let Some(platform) = gateway.runs()
        && let Err(error) = platform.runs().disconnected(&credential).await
    {
        tracing::error!(%error, %worker_id, "could not mark the worker's runs offline");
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
    reconciled: Option<(Vec<RunReconcile>, Vec<String>)>,
    shared: bool,
) -> Welcome {
    let config = gateway.config();
    // Without the run service no run reaches a worker, so every attempt a
    // worker reports is unknown to the platform.
    let (runs, lost_runs) = reconciled.unwrap_or_else(|| {
        let runs = hello
            .runs
            .iter()
            .map(|run| RunReconcile {
                run_id: run.run_id.clone(),
                attempt: run.attempt,
                action: RunReconcileAction::Unknown.into(),
                resume_from_seq: 0,
            })
            .collect();
        (runs, Vec::new())
    });
    Welcome {
        protocol: Some(protocol),
        features: accepted(&hello.features),
        min_worker_version: config.min_worker_version.clone(),
        recommended_worker_version: config.recommended_worker_version.clone(),
        limits: Some(Limits {
            max_frame_bytes: config.max_frame_bytes,
            event_window_events: 1024,
            event_window_bytes: 4 * 1024 * 1024,
            heartbeat_interval: duration(config.heartbeat_interval),
            offline_after: duration(config.offline_after),
        }),
        runs,
        lost_runs,
        connection_id: connection_id.to_string(),
        server_time: Some(SystemTime::now().into()),
        shared,
    }
}

/// The features of a Hello that this gateway accepts.
fn accepted(features: &[String]) -> Vec<String> {
    features
        .iter()
        .filter(|feature| FEATURES.contains(&feature.as_str()))
        .cloned()
        .collect()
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
        checkout_path: (!repository.checkout_path.is_empty()).then_some(repository.checkout_path),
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
    let mut run_session = gateway.runs().cloned().map(RunSession::new);
    let mut commands = run_session
        .as_ref()
        .map(|session| session.service().command_notifications());
    let mut poll_at = Instant::now();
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
            () = sleep_until(poll_at), if run_session.is_some() => {
                poll_at = Instant::now() + config.command_poll_interval;
                if let Some(session) = run_session.as_mut()
                    && let Some(end) = flush(session, credential, socket).await
                {
                    return end;
                }
            }
            changed = async {
                match commands.as_mut() {
                    Some(commands) => commands.changed().await.is_ok(),
                    None => std::future::pending().await,
                }
            } => {
                if !changed {
                    commands = None;
                    continue;
                }
                if let Some(session) = run_session.as_mut()
                    && let Some(end) = flush(session, credential, socket).await
                {
                    return end;
                }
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
                if let Some(end) = handle(
                    gateway,
                    credential,
                    connection_id,
                    &bytes,
                    socket,
                    run_session.as_ref(),
                )
                .await
                {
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
    run_session: Option<&RunSession>,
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
        worker_frame::Frame::Inventory(inventory) => {
            let accounts = presence(
                set_accounts(gateway, credential, connection_id, &inventory.accounts).await,
                worker_id,
                "account homes",
            );
            if accounts.is_some() {
                return accounts;
            }
            presence(
                gateway
                    .store()
                    .set_capabilities(
                        credential,
                        connection_id,
                        capabilities(&inventory),
                        SystemTime::now(),
                    )
                    .await,
                worker_id,
                "harnesses",
            )
        }
        worker_frame::Frame::TerminalOutput(output) => {
            gateway.terminal_output(worker_id, output);
            None
        }
        worker_frame::Frame::GitCredentialRequest(request) => {
            runs::git_credential(gateway.clone(), credential.clone(), request);
            None
        }
        worker_frame::Frame::CommandAck(_) if run_session.is_none() => None,
        frame @ (worker_frame::Frame::CommandAck(_)
        | worker_frame::Frame::EventBatch(_)
        | worker_frame::Frame::DeltaBatch(_)
        | worker_frame::Frame::RunStatus(_)
        | worker_frame::Frame::Signal(_)
        | worker_frame::Frame::ToolCall(_)
        | worker_frame::Frame::PermissionRequest(_))
            if run_session.is_some() =>
        {
            let session = run_session?;
            let kind = frame.kind();
            match session.handle(credential, frame).await {
                Ok(Reply::None) => None,
                Ok(Reply::Frame(frame)) => send(socket, frame).await.err().map(|()| End::Gone),
                Ok(Reply::Close(frame, message)) => {
                    tracing::warn!(%worker_id, message, "closing a session after a run frame");
                    if send(socket, frame).await.is_err() {
                        return Some(End::Gone);
                    }
                    Some(End::Close(CloseCode::ProtocolError, message))
                }
                Err(error) => {
                    // Unacknowledged, the frame is sent again.
                    tracing::error!(%error, %worker_id, kind, "could not handle a run frame");
                    None
                }
            }
        }
        other => {
            // Frames this gateway does not serve are answered as unsupported,
            // so that a newer worker learns it.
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

/// Records the harness logins a worker reports: through the platform when the gateway serves
/// one, so members see the change.
async fn set_accounts(
    gateway: &Gateway,
    credential: &WorkerCredential,
    connection_id: Uuid,
    accounts: &[AccountPresence],
) -> Result<Presence, StoreError> {
    let accounts = account_reports(accounts);
    match gateway.runs() {
        Some(platform) => {
            platform
                .report_accounts(credential, connection_id, accounts, SystemTime::now())
                .await
        }
        None => {
            gateway
                .store()
                .set_accounts(credential, connection_id, accounts, SystemTime::now())
                .await
        }
    }
}

/// The harness logins a worker reports, as the store keeps them: by harness, whatever account
/// id a report carries (D70). A report for a harness Gremlet does not know is left out; a
/// worker reports signed in, signed out, or unknown, and the store decides when signed out
/// means expired.
fn account_reports(accounts: &[AccountPresence]) -> Vec<AccountReport> {
    accounts
        .iter()
        .filter_map(|account| {
            let harness = account.harness.parse().ok()?;
            let state = match account.state.as_str() {
                "" if account.signed_in => PresenceState::SignedIn,
                "" => PresenceState::SignedOut,
                "signed_in" => PresenceState::SignedIn,
                "unknown" => PresenceState::Unknown,
                _ => PresenceState::SignedOut,
            };
            Some(AccountReport {
                harness,
                state,
                providers: account.providers.clone(),
            })
        })
        .collect()
}

/// Send the commands of the worker's outbox this connection has not sent yet, and end the
/// session when the worker was removed or the socket is gone. A storage failure is logged and
/// retried at the next poll.
async fn flush(
    session: &mut RunSession,
    credential: &WorkerCredential,
    socket: &mut WebSocket,
) -> Option<End> {
    let pending = match session.pending(credential).await {
        Ok(pending) => pending,
        Err(error) if error.code == ErrorCode::Forbidden => {
            return Some(End::Close(CloseCode::Revoked, "the worker was revoked"));
        }
        Err(error) => {
            tracing::error!(%error, worker_id = %credential.worker_id, "could not read the outbox");
            return None;
        }
    };
    if pending.is_empty() {
        return None;
    }
    let mut ids = Vec::with_capacity(pending.len());
    for (id, frame) in pending {
        let bytes = frame.encode_to_vec();
        if socket.send(Message::Binary(bytes.into())).await.is_err() {
            return Some(End::Gone);
        }
        ids.push(id);
    }
    if let Err(error) = session.sent(credential, &ids).await {
        tracing::error!(%error, worker_id = %credential.worker_id, "could not record sent commands");
    }
    None
}

/// What a worker's inventory says it can run. Harness names are accepted as the worker names
/// them (`claude-code`, `omp`) and as a team does.
fn capabilities(inventory: &Inventory) -> Capabilities {
    let harnesses = inventory
        .harnesses
        .iter()
        .filter_map(|installed| {
            let harness = match installed.harness.as_str() {
                "claude-code" | "claude_code" => Harness::ClaudeCode,
                "codex" => Harness::Codex,
                "omp" | "oh-my-pi" | "oh_my_pi" => Harness::OhMyPi,
                _ => return None,
            };
            let version = installed.version.trim();
            (!version.is_empty() && version.len() <= 100).then(|| HarnessInstallation {
                harness,
                version: version.to_owned(),
            })
        })
        .collect();
    Capabilities {
        harnesses,
        max_attempts: inventory.max_attempts,
    }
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

#[cfg(test)]
mod tests {
    use gremlet_ops::WorkspaceMode;

    #[test]
    fn the_workspace_features_are_the_ones_the_worker_view_reads() {
        assert_eq!(
            WorkspaceMode::Shared.feature(),
            Some(gremlet_proto::features::WORKSPACE_SHARED)
        );
        assert_eq!(
            WorkspaceMode::Existing.feature(),
            Some(gremlet_proto::features::WORKSPACE_EXISTING)
        );
        assert_eq!(
            WorkspaceMode::Clone.feature(),
            Some(gremlet_proto::features::WORKSPACE_CLONE)
        );
        assert_eq!(
            gremlet_ops::PREFETCH_FEATURE,
            gremlet_proto::features::WORKSPACE_PREFETCH
        );
    }
}
