//! A harness process that speaks JSON lines on its standard streams, started through the
//! workspace runtime. Shared by the adapters whose harness has such a protocol (Claude Code's
//! stream-json, Codex CLI's app-server, oh-my-pi's RPC mode).
//!
//! Every line in both directions is appended to `native.jsonl` in the run directory (`>` for
//! what the adapter sent, `<` for what the harness wrote), and standard error goes to
//! `stderr.log`. The environment is never logged: an API key may be in it.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use futures_util::stream::BoxStream;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{Mutex, mpsc};

use crate::error::{Error, IoContext, Result};
use crate::event::AdapterOutput;
use crate::runtime::{ChildProcess, ProcessSpec, Signal, WorkspaceHandle, WorkspaceRuntime};

/// A session's outputs as the owned stream [`HarnessSession::events`](crate::HarnessSession::events)
/// returns: the receiver the adapter's mapper sends to, or an empty stream once it was taken.
pub fn output_stream(
    rx: Option<mpsc::UnboundedReceiver<AdapterOutput>>,
) -> BoxStream<'static, AdapterOutput> {
    match rx {
        Some(rx) => {
            futures_util::stream::unfold(
                rx,
                |mut rx| async move { rx.recv().await.map(|o| (o, rx)) },
            )
            .boxed()
        }
        None => futures_util::stream::empty().boxed(),
    }
}

/// One line of the harness's standard output.
#[derive(Debug, Clone, PartialEq)]
pub enum NativeLine {
    Json(Value),
    /// A line that is not JSON.
    Text(String),
    /// Standard output closed: the process exited or is exiting.
    Eof,
}

/// The running process.
pub struct JsonlProcess {
    child: Box<dyn ChildProcess>,
    writer: JsonlWriter,
}

/// Writes JSON lines to the harness's standard input. Cheap to clone; safe to use from several
/// tasks.
#[derive(Clone)]
pub struct JsonlWriter {
    stdin: Arc<Mutex<Option<Box<dyn AsyncWrite + Send + Unpin>>>>,
    log: NativeLog,
}

impl JsonlProcess {
    /// Start `spec` in the workspace and read its output.
    pub async fn spawn(
        runtime: &dyn WorkspaceRuntime,
        workspace: &WorkspaceHandle,
        spec: ProcessSpec,
        run_dir: &Path,
    ) -> Result<(Self, mpsc::UnboundedReceiver<NativeLine>)> {
        tokio::fs::create_dir_all(run_dir)
            .await
            .context(|| format!("create {}", run_dir.display()))?;
        let log = NativeLog::open(&run_dir.join("native.jsonl")).await?;
        log.write(
            '#',
            &format!("spawn {} {}", spec.program.display(), spec.args.join(" ")),
        )
        .await;
        let child = runtime.spawn(workspace, spec).await?;
        Self::attach(child, log, run_dir).await
    }

    /// Read an already started process, logging to `run_dir`.
    pub async fn from_child(
        child: Box<dyn ChildProcess>,
        run_dir: &Path,
    ) -> Result<(Self, mpsc::UnboundedReceiver<NativeLine>)> {
        tokio::fs::create_dir_all(run_dir)
            .await
            .context(|| format!("create {}", run_dir.display()))?;
        let log = NativeLog::open(&run_dir.join("native.jsonl")).await?;
        Self::attach(child, log, run_dir).await
    }

    async fn attach(
        mut child: Box<dyn ChildProcess>,
        log: NativeLog,
        run_dir: &Path,
    ) -> Result<(Self, mpsc::UnboundedReceiver<NativeLine>)> {
        let stdin = child
            .take_stdin()
            .ok_or_else(|| Error::Protocol("the harness has no standard input".into()))?;
        let stdout = child
            .take_stdout()
            .ok_or_else(|| Error::Protocol("the harness has no standard output".into()))?;
        if let Some(stderr) = child.take_stderr() {
            tokio::spawn(copy_to_file(stderr, run_dir.join("stderr.log")));
        }
        let (tx, rx) = mpsc::unbounded_channel();
        tokio::spawn(read_lines(stdout, tx, log.clone()));
        let writer = JsonlWriter {
            stdin: Arc::new(Mutex::new(Some(stdin))),
            log,
        };
        Ok((Self { child, writer }, rx))
    }

    pub fn writer(&self) -> JsonlWriter {
        self.writer.clone()
    }

    /// Close standard input, which ends a harness that reads its input to the end; signal the
    /// process group to terminate, and kill it if it is still running after `grace`.
    pub async fn shutdown(&mut self, grace: Duration) -> Result<()> {
        self.writer.close().await;
        if tokio::time::timeout(grace, self.child.wait()).await.is_ok() {
            return Ok(());
        }
        self.child.signal(Signal::Terminate)?;
        if tokio::time::timeout(Duration::from_secs(2), self.child.wait())
            .await
            .is_ok()
        {
            return Ok(());
        }
        self.child.signal(Signal::Kill)?;
        self.child.wait().await?;
        Ok(())
    }
}

impl JsonlWriter {
    pub async fn send(&self, value: &Value) -> Result<()> {
        let line = serde_json::to_string(value)?;
        self.log.write('>', &line).await;
        let mut guard = self.stdin.lock().await;
        let stdin = guard
            .as_mut()
            .ok_or_else(|| Error::Protocol("the harness's standard input is closed".into()))?;
        stdin
            .write_all(format!("{line}\n").as_bytes())
            .await
            .context(|| "write to the harness".into())?;
        stdin
            .flush()
            .await
            .context(|| "write to the harness".into())
    }

    pub async fn close(&self) {
        if let Some(mut stdin) = self.stdin.lock().await.take() {
            let _ = stdin.shutdown().await;
        }
    }
}

#[derive(Clone)]
struct NativeLog {
    file: Arc<Mutex<tokio::fs::File>>,
}

impl NativeLog {
    async fn open(path: &Path) -> Result<Self> {
        let file = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .await
            .context(|| format!("open {}", path.display()))?;
        Ok(Self {
            file: Arc::new(Mutex::new(file)),
        })
    }

    /// Appends one line and waits until it is written: Tokio's file hands a write to a
    /// background task and returns before it lands, so without the flush a reader of the log
    /// after `Eof` could miss the last lines.
    async fn write(&self, direction: char, line: &str) {
        let mut file = self.file.lock().await;
        if file
            .write_all(format!("{direction} {line}\n").as_bytes())
            .await
            .is_ok()
        {
            let _ = file.flush().await;
        }
    }
}

async fn read_lines(
    stdout: Box<dyn AsyncRead + Send + Unpin>,
    tx: mpsc::UnboundedSender<NativeLine>,
    log: NativeLog,
) {
    let mut lines = BufReader::new(stdout).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        log.write('<', &line).await;
        let parsed = match serde_json::from_str::<Value>(&line) {
            Ok(value) => NativeLine::Json(value),
            Err(_) => NativeLine::Text(line),
        };
        if tx.send(parsed).is_err() {
            return;
        }
    }
    let _ = tx.send(NativeLine::Eof);
}

async fn copy_to_file(mut from: Box<dyn AsyncRead + Send + Unpin>, path: std::path::PathBuf) {
    if let Ok(mut file) = tokio::fs::File::create(&path).await {
        let _ = tokio::io::copy(&mut from, &mut file).await;
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::json;

    use super::*;
    use crate::host::HostRuntime;
    use crate::runtime::WorkspaceSpec;

    #[tokio::test]
    async fn lines_go_both_ways_and_into_the_native_log() {
        let dir = tempfile::tempdir().unwrap();
        let env = BTreeMap::from([(
            "PATH".to_string(),
            std::env::var("PATH").unwrap_or_default(),
        )]);
        let rt = HostRuntime::new(dir.path(), env);
        let ws = rt.ensure(&WorkspaceSpec { key: "w".into() }).await.unwrap();
        let spec = ProcessSpec {
            program: "sh".into(),
            args: vec!["-c".into(), "read l; echo \"$l\"; echo plain".into()],
            ..Default::default()
        };
        let run_dir = dir.path().join("run");
        let (mut process, mut rx) = JsonlProcess::spawn(&rt, &ws, spec, &run_dir).await.unwrap();
        process.writer().send(&json!({"a": 1})).await.unwrap();
        assert_eq!(rx.recv().await, Some(NativeLine::Json(json!({"a": 1}))));
        assert_eq!(rx.recv().await, Some(NativeLine::Text("plain".into())));
        assert_eq!(rx.recv().await, Some(NativeLine::Eof));
        process.shutdown(Duration::from_secs(2)).await.unwrap();
        let log = std::fs::read_to_string(run_dir.join("native.jsonl")).unwrap();
        assert!(log.contains("> {\"a\":1}"), "{log}");
        assert!(log.contains("< plain"), "{log}");
    }
}
