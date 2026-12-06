//! JSON-RPC over the app-server's standard streams: requests with ids and their responses,
//! notifications, and the server's own requests (approvals), which the adapter answers.
//! Messages carry no `"jsonrpc"` field (docs/research/harness-codex-cli.md, section 3.1).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gremlet_harness::process::{JsonlWriter, NativeLine};
use gremlet_harness::{Error, Result};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

/// What the app-server sent that is not a response to one of our requests.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Incoming {
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    Notification {
        method: String,
        params: Value,
    },
}

#[derive(Clone)]
pub(crate) struct Rpc {
    writer: JsonlWriter,
    pending: Pending,
    next: Arc<AtomicU64>,
}

impl Rpc {
    /// Reads `lines` in a task: responses complete their calls, everything else goes to the
    /// returned channel, which closes when the process's output ends.
    pub(crate) fn new(
        writer: JsonlWriter,
        mut lines: mpsc::UnboundedReceiver<NativeLine>,
    ) -> (Self, mpsc::UnboundedReceiver<Incoming>) {
        let pending: Pending = Arc::default();
        let (tx, rx) = mpsc::unbounded_channel();
        let reader = pending.clone();
        tokio::spawn(async move {
            while let Some(line) = lines.recv().await {
                match line {
                    NativeLine::Json(v) => route(v, &reader, &tx),
                    NativeLine::Text(_) => {}
                    NativeLine::Eof => break,
                }
            }
            for (_, call) in lock(&reader).drain() {
                let _ = call.send(Err("the app-server exited".into()));
            }
        });
        let rpc = Self {
            writer,
            pending,
            next: Arc::new(AtomicU64::new(1)),
        };
        (rpc, rx)
    }

    pub(crate) async fn call(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value> {
        self.ask(method, params, timeout)
            .await?
            .map_err(|message| Error::Protocol(format!("{method}: {message}")))
    }

    /// As `call`, with the app-server's own refusal of the request, the inner error, kept apart
    /// from a failure to get any answer.
    pub(crate) async fn ask(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<std::result::Result<Value, String>> {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        lock(&self.pending).insert(id, tx);
        self.writer
            .send(&json!({"id": id, "method": method, "params": params}))
            .await?;
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(answer)) => Ok(answer),
            Ok(Err(_)) => Err(Error::Protocol(format!("{method}: the app-server exited"))),
            Err(_) => {
                lock(&self.pending).remove(&id);
                Err(Error::Protocol(format!(
                    "{method}: no response in {timeout:?}"
                )))
            }
        }
    }

    pub(crate) async fn notify(&self, method: &str) -> Result<()> {
        self.writer.send(&json!({"method": method})).await
    }

    pub(crate) async fn respond(&self, id: Value, result: Value) -> Result<()> {
        self.writer.send(&json!({"id": id, "result": result})).await
    }

    pub(crate) async fn refuse(&self, id: Value, message: &str) -> Result<()> {
        self.writer
            .send(&json!({"id": id, "error": {"code": -32601, "message": message}}))
            .await
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn route(v: Value, pending: &Pending, tx: &mpsc::UnboundedSender<Incoming>) {
    let id = v.get("id").cloned();
    let Some(method) = v["method"].as_str().map(str::to_string) else {
        let Some(call) = id
            .and_then(|id| id.as_u64())
            .and_then(|n| lock(pending).remove(&n))
        else {
            return;
        };
        let result = match v.get("error") {
            Some(error) => Err(error["message"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| error.to_string())),
            None => Ok(v["result"].clone()),
        };
        let _ = call.send(result);
        return;
    };
    let params = v["params"].clone();
    let _ = tx.send(match id {
        Some(id) => Incoming::Request { id, method, params },
        None => Incoming::Notification { method, params },
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn responses_complete_calls_and_the_rest_is_routed() {
        let pending: Pending = Arc::default();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let (done, mut result) = oneshot::channel();
        lock(&pending).insert(7, done);
        route(json!({"id": 7, "result": {"ok": true}}), &pending, &tx);
        assert_eq!(result.try_recv().unwrap(), Ok(json!({"ok": true})));

        let (done, mut result) = oneshot::channel();
        lock(&pending).insert(8, done);
        route(
            json!({"id": 8, "error": {"code": -32600, "message": "no active turn"}}),
            &pending,
            &tx,
        );
        assert_eq!(
            result.try_recv().unwrap(),
            Err("no active turn".to_string())
        );

        route(
            json!({"id": 0, "method": "item/commandExecution/requestApproval", "params": {"x": 1}}),
            &pending,
            &tx,
        );
        route(
            json!({"method": "turn/started", "params": {"y": 2}}),
            &pending,
            &tx,
        );
        assert_eq!(
            rx.try_recv().unwrap(),
            Incoming::Request {
                id: json!(0),
                method: "item/commandExecution/requestApproval".into(),
                params: json!({"x": 1})
            }
        );
        assert_eq!(
            rx.try_recv().unwrap(),
            Incoming::Notification {
                method: "turn/started".into(),
                params: json!({"y": 2})
            }
        );
    }
}
