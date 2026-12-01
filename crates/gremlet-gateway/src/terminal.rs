//! The client's end of a terminal (architecture sections 7.8 and 10.4): a member's client
//! opens a WebSocket with the single-use ticket an operation gave them, and the gateway relays
//! bytes between it and the worker's PTY. A sign-in terminal runs the harness's sign-in command
//! and ends with it. A workspace terminal is a shell in an issue's workspace: it outlives a
//! dropped connection for the grace, during which its member reattaches with a new ticket, and
//! ends when it is idle too long, when its member, its issue, or its workspace closes it, or
//! when the worker goes away. The bytes are relayed, never recorded or logged.

use std::time::{Duration, Instant, SystemTime};

use axum::extract::ws::{Message, WebSocket};
use axum::extract::{Path, State, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use tokio::sync::mpsc;

use gremlet_core::id::{OrganizationId, TerminalId, WorkerId};
use gremlet_core::worker::{SignInTerminal, parse_terminal_ticket};
use gremlet_proto::v1::{
    TerminalClose, TerminalInput, TerminalOpen, TerminalResize, platform_frame,
};

use gremlet_ops::terminals::{AttachedTerminal, CloseReason, TerminalSettings};

use crate::Gateway;

/// How often a workspace terminal's relay checks its idle time, its grace, and its record.
const TICK: Duration = Duration::from_secs(1);
/// How often a workspace terminal's relay reads whether its record was closed.
const RECORD_CHECK: Duration = Duration::from_secs(2);

/// The WebSocket subprotocol of a sign-in terminal. The client offers it together with its
/// ticket, and the gateway answers with it alone.
pub const TERMINAL_PROTOCOL: &str = "gremlet-terminal.v1";

const DEFAULT_COLS: u32 = 80;
const DEFAULT_ROWS: u32 = 24;

/// A text message from the client: the terminal's new size.
#[derive(Deserialize)]
struct Resize {
    cols: u32,
    rows: u32,
}

/// The ticket among the offered subprotocols, when the terminal's protocol is offered too.
fn offered_ticket(headers: &HeaderMap) -> Option<String> {
    let offered: Vec<&str> = headers
        .get_all(header::SEC_WEBSOCKET_PROTOCOL)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .collect();
    if !offered.contains(&TERMINAL_PROTOCOL) {
        return None;
    }
    offered
        .into_iter()
        .find(|protocol| protocol.starts_with("gst_"))
        .map(str::to_owned)
}

pub(crate) async fn open(
    State(gateway): State<Gateway>,
    Path(terminal_id): Path<String>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    let Some(ticket) = offered_ticket(&headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            "offer the gremlet-terminal.v1 subprotocol and the ticket",
        )
            .into_response();
    };
    let (Ok(terminal_id), Some((organization_id, ticket_hash))) = (
        terminal_id.parse::<TerminalId>(),
        parse_terminal_ticket(&ticket),
    ) else {
        return (StatusCode::NOT_FOUND, "no such terminal").into_response();
    };
    let opened = gateway
        .store()
        .open_sign_in_terminal(organization_id, terminal_id, ticket_hash, SystemTime::now())
        .await;
    let terminal = match opened {
        Ok(Some(terminal)) => terminal,
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                "no such terminal, or its ticket was used or expired",
            )
                .into_response();
        }
        Err(error) => {
            tracing::error!(%error, "could not open a sign-in terminal");
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    };
    let (output_tx, output) = mpsc::unbounded_channel();
    gateway
        .terminals()
        .insert(terminal_id.to_string(), (terminal.worker_id, output_tx));
    let open = TerminalOpen {
        terminal_id: terminal_id.to_string(),
        account_id: terminal.account_id.to_string(),
        harness: terminal.harness.clone(),
        provider: terminal.provider.clone(),
        cols: DEFAULT_COLS,
        rows: DEFAULT_ROWS,
        ..TerminalOpen::default()
    };
    if !gateway.send_to_worker(
        terminal.worker_id,
        platform_frame::Frame::TerminalOpen(open),
    ) {
        gateway.terminals().remove(&terminal_id.to_string());
        return (
            StatusCode::CONFLICT,
            "the worker is not connected; sign in again when it is",
        )
            .into_response();
    }
    tracing::info!(
        terminal_id = %terminal.terminal_id,
        account_id = %terminal.account_id,
        worker_id = %terminal.worker_id,
        member_id = %terminal.member_id,
        "sign-in terminal opened"
    );
    upgrade
        .protocols([TERMINAL_PROTOCOL])
        .on_upgrade(move |socket| relay(gateway, terminal, output, socket))
}

async fn relay(
    gateway: Gateway,
    terminal: SignInTerminal,
    mut output: mpsc::UnboundedReceiver<gremlet_proto::v1::TerminalOutput>,
    mut socket: WebSocket,
) {
    let id = terminal.terminal_id.to_string();
    let worker = terminal.worker_id;
    let end = loop {
        tokio::select! {
            out = output.recv() => {
                let Some(out) = out else {
                    break Some(serde_json::json!({ "closed": true, "error": "the worker disconnected" }));
                };
                if !out.data.is_empty()
                    && socket.send(Message::Binary(out.data.into())).await.is_err()
                {
                    break None;
                }
                if out.closed {
                    break Some(serde_json::json!({ "closed": true, "exit_code": out.exit_code }));
                }
            }
            message = socket.recv() => {
                let frame = match message {
                    Some(Ok(Message::Binary(data))) => platform_frame::Frame::TerminalInput(TerminalInput {
                        terminal_id: id.clone(),
                        data: data.to_vec(),
                    }),
                    Some(Ok(Message::Text(text))) => match serde_json::from_str::<Resize>(&text) {
                        Ok(size) => platform_frame::Frame::TerminalResize(TerminalResize {
                            terminal_id: id.clone(),
                            cols: size.cols,
                            rows: size.rows,
                        }),
                        Err(_) => continue,
                    },
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                    None | Some(Err(_)) | Some(Ok(Message::Close(_))) => {
                        gateway.send_to_worker(
                            worker,
                            platform_frame::Frame::TerminalClose(TerminalClose { terminal_id: id.clone() }),
                        );
                        break None;
                    }
                };
                if !gateway.send_to_worker(worker, frame) {
                    break Some(serde_json::json!({ "closed": true, "error": "the worker disconnected" }));
                }
            }
        }
    };
    gateway.terminals().remove(&id);
    if let Some(end) = end {
        let _ = socket.send(Message::Text(end.to_string().into())).await;
        let _ = socket.send(Message::Close(None)).await;
    }
    tracing::info!(terminal_id = %id, "sign-in terminal closed");
}

/// Attach to a workspace terminal with its ticket: the first attach starts the shell on the
/// worker, a later one hands the connection to the terminal's relay on this replica.
pub(crate) async fn open_workspace(
    State(gateway): State<Gateway>,
    Path(terminal_id): Path<String>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    let Some(ticket) = offered_ticket(&headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            "offer the gremlet-terminal.v1 subprotocol and the ticket",
        )
            .into_response();
    };
    let (Ok(terminal_id), Some((organization_id, ticket_hash))) = (
        terminal_id.parse::<TerminalId>(),
        parse_terminal_ticket(&ticket),
    ) else {
        return (StatusCode::NOT_FOUND, "no such terminal").into_response();
    };
    let Some(platform) = gateway.runs().cloned() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "this replica relays no workspace terminals",
        )
            .into_response();
    };
    let attached = match platform
        .attach_workspace_terminal(organization_id, terminal_id, ticket_hash)
        .await
    {
        Ok(Some(attached)) => attached,
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                "no such terminal, or it is closed, or its ticket was used or expired",
            )
                .into_response();
        }
        Err(error) => {
            tracing::error!(%error, "could not attach to a workspace terminal");
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    };
    let id = terminal_id.to_string();
    if attached.first {
        let (output_tx, output) = mpsc::unbounded_channel();
        gateway
            .terminals()
            .insert(id.clone(), (attached.worker_id, output_tx));
        let open = TerminalOpen {
            terminal_id: id.clone(),
            workspace_id: attached.issue_id.to_string(),
            cols: DEFAULT_COLS,
            rows: DEFAULT_ROWS,
            ..TerminalOpen::default()
        };
        if !gateway.send_to_worker(
            attached.worker_id,
            platform_frame::Frame::TerminalOpen(open),
        ) {
            gateway.terminals().remove(&id);
            let _ = platform
                .close_workspace_terminal(organization_id, terminal_id, CloseReason::WorkerGone)
                .await;
            return (
                StatusCode::CONFLICT,
                "the worker that holds the workspace is not connected to this replica",
            )
                .into_response();
        }
        let (clients_tx, clients) = mpsc::unbounded_channel();
        gateway.attachers().insert(id.clone(), clients_tx);
        tracing::info!(
            terminal_id = %id,
            issue_id = %attached.issue_id,
            worker_id = %attached.worker_id,
            member_id = %attached.member_id,
            "workspace terminal opened"
        );
        let relay = WorkspaceRelay {
            gateway: gateway.clone(),
            settings: platform.terminal_settings(),
            platform,
            organization_id,
            attached,
        };
        tokio::spawn(relay.run(output, clients));
    }
    let Some(clients) = gateway.attachers().get(&id).cloned() else {
        return (
            StatusCode::CONFLICT,
            "the terminal is not relayed by this replica",
        )
            .into_response();
    };
    upgrade
        .protocols([TERMINAL_PROTOCOL])
        .on_upgrade(move |socket| async move {
            let _ = clients.send(socket);
        })
}

/// One workspace terminal on this replica: the worker's output, the client attached now if
/// any, and the clock of its idle time and grace.
struct WorkspaceRelay {
    gateway: Gateway,
    platform: std::sync::Arc<gremlet_ops::Platform>,
    settings: TerminalSettings,
    organization_id: OrganizationId,
    attached: AttachedTerminal,
}

/// What a client sent, turned into the frame for the worker.
fn input_frame(id: &str, message: Message) -> Option<platform_frame::Frame> {
    match message {
        Message::Binary(data) => Some(platform_frame::Frame::TerminalInput(TerminalInput {
            terminal_id: id.to_owned(),
            data: data.to_vec(),
        })),
        Message::Text(text) => serde_json::from_str::<Resize>(&text).ok().map(|size| {
            platform_frame::Frame::TerminalResize(TerminalResize {
                terminal_id: id.to_owned(),
                cols: size.cols,
                rows: size.rows,
            })
        }),
        _ => None,
    }
}

impl WorkspaceRelay {
    fn worker(&self) -> WorkerId {
        self.attached.worker_id
    }

    async fn run(
        self,
        mut output: mpsc::UnboundedReceiver<gremlet_proto::v1::TerminalOutput>,
        mut clients: mpsc::UnboundedReceiver<WebSocket>,
    ) {
        let id = self.attached.terminal_id.to_string();
        let mut socket: Option<WebSocket> = None;
        let mut active = Instant::now();
        let mut detached = Some(Instant::now());
        let mut checked = Instant::now();
        let mut recorded = None;
        let mut tick = tokio::time::interval(TICK);
        let reason = loop {
            tokio::select! {
                out = output.recv() => {
                    let Some(out) = out else { break Some(CloseReason::WorkerGone) };
                    if !out.data.is_empty() {
                        active = Instant::now();
                        if let Some(client) = socket.as_mut()
                            && client.send(Message::Binary(out.data.into())).await.is_err()
                        {
                            socket = None;
                            detached = Some(Instant::now());
                            self.detach().await;
                        }
                    }
                    if out.closed {
                        break Some(CloseReason::Exited);
                    }
                }
                client = clients.recv() => {
                    let Some(client) = client else { break Some(CloseReason::Closed) };
                    if let Some(mut previous) = socket.replace(client) {
                        let end = serde_json::json!({ "detached": true, "error": "attached elsewhere" });
                        let _ = previous.send(Message::Text(end.to_string().into())).await;
                        let _ = previous.send(Message::Close(None)).await;
                    }
                    detached = None;
                    active = Instant::now();
                }
                message = async { socket.as_mut()?.recv().await }, if socket.is_some() => {
                    match message {
                        Some(Ok(Message::Close(_))) | Some(Err(_)) | None => {
                            socket = None;
                            detached = Some(Instant::now());
                            self.detach().await;
                        }
                        Some(Ok(message)) => {
                            if let Some(frame) = input_frame(&id, message) {
                                active = Instant::now();
                                if !self.gateway.send_to_worker(self.worker(), frame) {
                                    break Some(CloseReason::WorkerGone);
                                }
                            }
                        }
                    }
                }
                _ = tick.tick() => {
                    if active.elapsed() >= self.settings.idle {
                        break Some(CloseReason::Idle);
                    }
                    if detached.is_some_and(|since| since.elapsed() >= self.settings.grace) {
                        break Some(CloseReason::Disconnected);
                    }
                    if checked.elapsed() >= RECORD_CHECK {
                        checked = Instant::now();
                        if let Ok(Some(reason)) = self
                            .platform
                            .workspace_terminal_closed(self.organization_id, self.attached.terminal_id)
                            .await
                        {
                            recorded = Some(reason);
                            break None;
                        }
                    }
                }
            }
        };
        self.gateway.attachers().remove(&id);
        self.gateway.terminals().remove(&id);
        if reason != Some(CloseReason::Exited) && reason != Some(CloseReason::WorkerGone) {
            self.gateway.send_to_worker(
                self.worker(),
                platform_frame::Frame::TerminalClose(TerminalClose {
                    terminal_id: id.clone(),
                }),
            );
        }
        if let Some(reason) = reason
            && let Err(error) = self
                .platform
                .close_workspace_terminal(self.organization_id, self.attached.terminal_id, reason)
                .await
        {
            tracing::error!(terminal_id = %id, %error, "could not record a terminal's close");
        }
        if let Some(mut client) = socket {
            let reason = reason.map_or_else(
                || recorded.unwrap_or_else(|| CloseReason::Closed.as_str().to_owned()),
                |reason| reason.as_str().to_owned(),
            );
            let end = serde_json::json!({ "closed": true, "reason": reason });
            let _ = client.send(Message::Text(end.to_string().into())).await;
            let _ = client.send(Message::Close(None)).await;
        }
        tracing::info!(terminal_id = %id, "workspace terminal closed");
    }

    async fn detach(&self) {
        if let Err(error) = self
            .platform
            .detach_workspace_terminal(self.organization_id, self.attached.terminal_id)
            .await
        {
            tracing::warn!(%error, "could not record a terminal's detach");
        }
    }
}
