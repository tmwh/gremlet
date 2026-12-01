//! A harness as a child process that speaks JSON lines on stdin and stdout.
//!
//! The environment is built from nothing (section 7.6): the host's base environment plus what the
//! adapter's ProcessSpec adds. Every line in either direction is copied to `native.jsonl` in the
//! run directory, with registered secrets replaced.

use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{mpsc, Mutex};

use crate::contract::{Host, ProcessSpec};

#[derive(Debug)]
pub enum NativeLine {
    Json(Value),
    /// A stdout line that is not JSON.
    Text(String),
    Eof,
}

#[derive(Clone)]
pub struct Tee {
    file: Arc<Mutex<tokio::fs::File>>,
    secrets: Arc<Vec<String>>,
}

impl Tee {
    pub async fn open(path: &Path, host: &Host) -> Result<Tee> {
        let file = tokio::fs::OpenOptions::new().create(true).append(true).open(path).await?;
        let secrets = host.secrets.iter().map(|s| s.0.clone()).filter(|s| !s.is_empty()).collect();
        Ok(Tee { file: Arc::new(Mutex::new(file)), secrets: Arc::new(secrets) })
    }
    pub fn scrub(&self, text: &str) -> String {
        let mut out = text.to_string();
        for s in self.secrets.iter() {
            out = out.replace(s.as_str(), "<redacted>");
        }
        out
    }
    pub async fn write(&self, direction: &str, line: &str) {
        let mut f = self.file.lock().await;
        let _ = f.write_all(format!("{direction} {}\n", self.scrub(line)).as_bytes()).await;
    }
}

#[derive(Clone)]
pub struct JsonlWriter {
    stdin: Arc<Mutex<Option<ChildStdin>>>,
    tee: Tee,
}

impl JsonlWriter {
    pub async fn send(&self, value: &Value) -> Result<()> {
        let line = serde_json::to_string(value)?;
        self.tee.write(">", &line).await;
        let mut guard = self.stdin.lock().await;
        let stdin = guard.as_mut().context("the harness's stdin is closed")?;
        stdin.write_all(line.as_bytes()).await?;
        stdin.write_all(b"\n").await?;
        stdin.flush().await?;
        Ok(())
    }
    pub async fn close(&self) {
        self.stdin.lock().await.take();
    }
}

pub struct JsonlChild {
    pub pid: u32,
    pub writer: JsonlWriter,
    pub tee: Tee,
    child: Child,
}

pub fn command(host: &Host, spec: &ProcessSpec) -> Command {
    let mut cmd = Command::new(&spec.program);
    cmd.args(&spec.args);
    cmd.env_clear();
    cmd.envs(&host.base_env);
    cmd.envs(&spec.env);
    if let Some(cwd) = &spec.cwd {
        cmd.current_dir(cwd);
    }
    cmd
}

/// Run a short command to completion and capture its output. For status and version commands.
pub async fn run_capture(host: &Host, spec: &ProcessSpec, timeout: Duration) -> Result<(i32, String, String)> {
    let mut cmd = command(host, spec);
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    let child = cmd.spawn().with_context(|| format!("spawn {}", spec.program.display()))?;
    let out = tokio::time::timeout(timeout, child.wait_with_output())
        .await
        .with_context(|| format!("{} did not exit in {timeout:?}", spec.program.display()))??;
    Ok((
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    ))
}

impl JsonlChild {
    /// Spawn in its own process group. stderr goes to `stderr.log` in the run directory.
    pub async fn spawn(host: &Host, spec: &ProcessSpec, run_dir: &Path) -> Result<(JsonlChild, mpsc::UnboundedReceiver<NativeLine>)> {
        tokio::fs::create_dir_all(run_dir).await?;
        // S13: the whole harness process under a seatbelt profile that denies writes under one path.
        let wrapped;
        let spec = match std::env::var("GREMLET_SPIKE_SEATBELT_DENY") {
            Ok(deny) => {
                let profile = format!("(version 1)(allow default)(deny file-write* (subpath {deny:?}))");
                let mut args = vec!["-p".to_string(), profile, spec.program.to_string_lossy().into_owned()];
                args.extend(spec.args.iter().cloned());
                wrapped = ProcessSpec { program: "/usr/bin/sandbox-exec".into(), args, ..spec.clone() };
                &wrapped
            }
            Err(_) => spec,
        };
        let tee = Tee::open(&run_dir.join("native.jsonl"), host).await?;
        // The command line is recorded without the environment: a key may be in it.
        tee.write("#", &format!("spawn {} {}", spec.program.display(), spec.args.join(" "))).await;
        let stderr = std::fs::OpenOptions::new().create(true).append(true).open(run_dir.join("stderr.log"))?;
        let mut cmd = command(host, spec);
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::from(stderr)).process_group(0).kill_on_drop(true);
        let mut child = cmd.spawn().with_context(|| format!("spawn {}", spec.program.display()))?;
        let pid = child.id().context("no pid")?;
        let stdin = child.stdin.take().context("no stdin")?;
        let stdout = child.stdout.take().context("no stdout")?;
        let (tx, rx) = mpsc::unbounded_channel();
        let reader_tee = tee.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            loop {
                match lines.next_line().await {
                    Ok(Some(line)) => {
                        if line.trim().is_empty() {
                            continue;
                        }
                        reader_tee.write("<", &line).await;
                        let item = match serde_json::from_str::<Value>(&line) {
                            Ok(v) => NativeLine::Json(v),
                            Err(_) => NativeLine::Text(line),
                        };
                        if tx.send(item).is_err() {
                            break;
                        }
                    }
                    _ => {
                        reader_tee.write("#", "stdout closed").await;
                        let _ = tx.send(NativeLine::Eof);
                        break;
                    }
                }
            }
        });
        let writer = JsonlWriter { stdin: Arc::new(Mutex::new(Some(stdin))), tee: tee.clone() };
        Ok((JsonlChild { pid, writer, tee, child }, rx))
    }

    pub fn signal_group(&self, signal: i32) {
        signal_group(self.pid, signal);
    }

    /// Close stdin, wait for the grace period, then kill the process group.
    pub async fn shutdown(&mut self, grace: Duration) -> Result<Option<i32>> {
        self.writer.close().await;
        match tokio::time::timeout(grace, self.child.wait()).await {
            Ok(status) => Ok(status?.code()),
            Err(_) => {
                self.signal_group(libc::SIGTERM);
                if let Ok(status) = tokio::time::timeout(Duration::from_secs(2), self.child.wait()).await {
                    return Ok(status?.code());
                }
                self.signal_group(libc::SIGKILL);
                Ok(self.child.wait().await?.code())
            }
        }
    }
}

pub fn signal_group(pid: u32, signal: i32) {
    // The child was started with process_group(0), so its pid is its group id.
    unsafe {
        libc::killpg(pid as i32, signal);
    }
}
