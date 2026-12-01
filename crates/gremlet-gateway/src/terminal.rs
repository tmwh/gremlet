//! The client's end of a sign-in terminal (architecture section 10.4): a member's client
//! opens a WebSocket with the single-use ticket account.sign_in gave them, and the gateway
//! relays bytes between it and the worker that runs the harness's sign-in command. The
//! bytes are relayed, never recorded or logged.

use std::time::SystemTime;

use axum::extract::ws::{Message, WebSocket};
use axum::extract::{Path, State, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use tokio::sync::mpsc;

use gremlet_core::id::TerminalId;
use gremlet_core::worker::{SignInTerminal, parse_sign_in_ticket};
use gremlet_proto::v1::{
    TerminalClose, TerminalInput, TerminalOpen, TerminalResize, platform_frame,
};

use crate::Gateway;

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
        parse_sign_in_ticket(&ticket),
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
