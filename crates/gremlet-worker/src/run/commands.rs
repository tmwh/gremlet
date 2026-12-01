//! Background commands (RUN-9, sections 5.8 and 9.8): processes an agent starts through the
//! toolset that outlive its turn and its run. The runtime starts each in a process group of its
//! own, so stopping or killing the harness's group leaves them running. Their exit is a
//! `command_exit` signal that resolves the team's wait. A worker that restarts loses them; each
//! is then reported with the status `lost`, so the team learns of it instead of waiting forever.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use gremlet_harness::{ProcessSpec, Signal, WorkspaceHandle};
use gremlet_proto::v1;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::AsyncRead;
use tokio::sync::mpsc;

use super::{Inner, Key, lock};

const STOP_GRACE: Duration = Duration::from_secs(5);
const TAIL_BYTES: u64 = 4096;
const LOCAL_TOOLS: [&str; 4] = [
    "command_start_background",
    "command_status",
    "command_stop",
    "command_list",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Record {
    id: String,
    workspace_id: String,
    run_id: String,
    attempt: u32,
    name: String,
    command: String,
    started_at: String,
    /// `running`, `exited`, `stopped`, or `lost`.
    state: String,
    exit_code: Option<i32>,
}

struct Entry {
    record: Record,
    logs: PathBuf,
    stop: Option<mpsc::UnboundedSender<()>>,
    exited: Arc<tokio::sync::Notify>,
}

pub(super) struct Commands {
    path: PathBuf,
    entries: Mutex<BTreeMap<String, Entry>>,
}

/// The MCP definitions of the worker-local tools.
pub(super) fn definitions() -> Vec<Value> {
    let id =
        json!({"type": "object", "properties": {"id": {"type": "string"}}, "required": ["id"]});
    vec![
        json!({
            "name": "command_start_background",
            "description": "Start a shell command in the workspace that keeps running after this turn and this run end. Its exit wakes the issue. The only way to leave something running.",
            "inputSchema": {"type": "object", "properties": {
                "command": {"type": "string", "description": "A shell command line, run with /bin/sh -c where the session started."},
                "name": {"type": "string", "description": "A short label for the command."}
            }, "required": ["command"]},
        }),
        json!({"name": "command_status", "description": "The state, exit code, and last output of a background command.", "inputSchema": id}),
        json!({"name": "command_stop", "description": "Stop a background command: terminate it, and kill it if it does not exit.", "inputSchema": id}),
        json!({"name": "command_list", "description": "The background commands of this workspace.", "inputSchema": {"type": "object"}}),
    ]
}

pub(super) fn is_local(name: &str) -> bool {
    LOCAL_TOOLS.contains(&name)
}

fn result(value: &Value, is_error: bool) -> Value {
    let text = match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    };
    json!({"content": [{"type": "text", "text": text}], "isError": is_error})
}

fn now() -> String {
    time::OffsetDateTime::from(SystemTime::now())
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

impl Commands {
    /// Load the registry; commands an earlier process left running are lost, and are returned as
    /// the signals that report them.
    pub(super) fn load(path: PathBuf) -> (Self, Vec<v1::Signal>) {
        let records: Vec<Record> = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let mut lost = Vec::new();
        let mut entries = BTreeMap::new();
        for mut record in records {
            if record.state == "running" {
                record.state = "lost".into();
                lost.push(exit_signal(&record, ""));
            }
            entries.insert(
                record.id.clone(),
                Entry {
                    logs: PathBuf::new(),
                    record,
                    stop: None,
                    exited: Arc::new(tokio::sync::Notify::new()),
                },
            );
        }
        let commands = Self {
            path,
            entries: Mutex::new(entries),
        };
        commands.save();
        (commands, lost)
    }

    fn save(&self) {
        let records: Vec<Record> = lock(&self.entries)
            .values()
            .map(|e| e.record.clone())
            .collect();
        if let Err(error) = serde_json::to_vec_pretty(&records)
            .map_err(std::io::Error::other)
            .and_then(|bytes| std::fs::write(&self.path, bytes))
        {
            tracing::warn!(%error, "could not save the background commands");
        }
    }

    /// Answer one call of a worker-local tool.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn call(
        &self,
        inner: &Arc<Inner>,
        workspace_id: &str,
        handle: &WorkspaceHandle,
        cwd: Option<PathBuf>,
        starter: Option<Key>,
        name: &str,
        arguments: &Value,
    ) -> Value {
        let id = arguments
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match name {
            "command_start_background" => {
                let Some(command) = arguments
                    .get("command")
                    .and_then(Value::as_str)
                    .filter(|c| !c.trim().is_empty())
                else {
                    return result(&json!("command_start_background needs a command."), true);
                };
                let Some((run_id, attempt)) = starter else {
                    return result(&json!("No run has used this workspace yet."), true);
                };
                let label = arguments
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                match self
                    .start(
                        inner,
                        workspace_id,
                        handle,
                        cwd,
                        (run_id, attempt),
                        label,
                        command,
                    )
                    .await
                {
                    Ok(id) => result(&json!({"id": id, "state": "running"}), false),
                    Err(error) => result(
                        &json!(format!("The command could not be started: {error}")),
                        true,
                    ),
                }
            }
            "command_status" => match self.status(workspace_id, id) {
                Some(status) => result(&status, false),
                None => result(
                    &json!(format!("No background command {id} in this workspace.")),
                    true,
                ),
            },
            "command_stop" => {
                let stop = {
                    let entries = lock(&self.entries);
                    match entries
                        .get(id)
                        .filter(|e| e.record.workspace_id == workspace_id)
                    {
                        Some(entry) => entry.stop.clone().map(|stop| (stop, entry.exited.clone())),
                        None => {
                            return result(
                                &json!(format!("No background command {id} in this workspace.")),
                                true,
                            );
                        }
                    }
                };
                if let Some((stop, exited)) = stop {
                    let notified = exited.notified();
                    if stop.send(()).is_ok() {
                        let _ = tokio::time::timeout(STOP_GRACE * 2, notified).await;
                    }
                }
                result(&self.status(workspace_id, id).unwrap_or(Value::Null), false)
            }
            "command_list" => {
                let list: Vec<Value> = lock(&self.entries)
                    .values()
                    .filter(|e| e.record.workspace_id == workspace_id)
                    .map(|e| json!({"id": e.record.id, "name": e.record.name, "command": e.record.command, "state": e.record.state, "exit_code": e.record.exit_code}))
                    .collect();
                result(&Value::Array(list), false)
            }
            _ => result(&json!(format!("No local tool {name}.")), true),
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn start(
        &self,
        inner: &Arc<Inner>,
        workspace_id: &str,
        handle: &WorkspaceHandle,
        cwd: Option<PathBuf>,
        starter: Key,
        name: &str,
        command: &str,
    ) -> Result<String, String> {
        let id = format!("cmd_{}", uuid::Uuid::now_v7().simple());
        let logs = inner
            .config
            .root
            .join("meta")
            .join(workspace_id)
            .join("commands");
        tokio::fs::create_dir_all(&logs)
            .await
            .map_err(|e| e.to_string())?;
        let spec = ProcessSpec {
            program: PathBuf::from("/bin/sh"),
            args: vec!["-c".into(), command.to_owned()],
            env: inner
                .attempt(&starter.0, starter.1)
                .map(|attempt| lock(&attempt.process_env).clone())
                .unwrap_or_default(),
            cwd,
        };
        let confinement = lock(&inner.state).confined.get(workspace_id).cloned();
        let spec = gremlet_harness::confine::confine(spec, confinement.as_deref())
            .map_err(|e| e.to_string())?;
        let mut child = inner
            .config
            .runtime
            .spawn(handle, spec)
            .await
            .map_err(|e| e.to_string())?;
        drop(child.take_stdin());
        let mut copies = Vec::new();
        for (stream, suffix) in [(child.take_stdout(), "out"), (child.take_stderr(), "err")] {
            if let Some(stream) = stream {
                copies.push(tokio::spawn(copy_to(
                    stream,
                    logs.join(format!("{id}.{suffix}")),
                )));
            }
        }
        let record = Record {
            id: id.clone(),
            workspace_id: workspace_id.to_owned(),
            run_id: starter.0,
            attempt: starter.1,
            name: name.to_owned(),
            command: command.to_owned(),
            started_at: now(),
            state: "running".into(),
            exit_code: None,
        };
        let (stop, mut stopped) = mpsc::unbounded_channel();
        let exited = Arc::new(tokio::sync::Notify::new());
        lock(&self.entries).insert(
            id.clone(),
            Entry {
                record,
                logs: logs.clone(),
                stop: Some(stop),
                exited: exited.clone(),
            },
        );
        self.save();
        tracing::info!(%id, workspace_id, "started a background command");
        let inner = inner.clone();
        let monitor_id = id.clone();
        tokio::spawn(async move {
            let mut stop_requested = false;
            let status = loop {
                tokio::select! {
                    status = child.wait() => break status,
                    Some(()) = stopped.recv(), if !stop_requested => {
                        stop_requested = true;
                        let _ = child.signal(Signal::Terminate);
                        let wait = tokio::time::timeout(STOP_GRACE, child.wait()).await;
                        match wait {
                            Ok(status) => break status,
                            Err(_) => { let _ = child.signal(Signal::Kill); }
                        }
                    }
                }
            };
            for copy in copies {
                let _ = copy.await;
            }
            let code = status.ok().and_then(|s| s.code);
            let commands = &inner.commands;
            let signal = {
                let mut entries = lock(&commands.entries);
                let Some(entry) = entries.get_mut(&monitor_id) else {
                    return;
                };
                entry.record.state = if stop_requested { "stopped" } else { "exited" }.into();
                entry.record.exit_code = code;
                entry.stop = None;
                exit_signal(&entry.record, &tail(&entry.logs, &monitor_id))
            };
            commands.save();
            exited.notify_waiters();
            tracing::info!(id = %monitor_id, ?code, "a background command exited");
            inner.signal(signal).await;
        });
        Ok(id)
    }

    fn status(&self, workspace_id: &str, id: &str) -> Option<Value> {
        let entries = lock(&self.entries);
        let entry = entries
            .get(id)
            .filter(|e| e.record.workspace_id == workspace_id)?;
        Some(json!({
            "id": entry.record.id,
            "name": entry.record.name,
            "command": entry.record.command,
            "state": entry.record.state,
            "exit_code": entry.record.exit_code,
            "started_at": entry.record.started_at,
            "output_tail": tail(&entry.logs, id),
        }))
    }

    /// The workspaces that have a command still running.
    pub(super) fn live_workspaces(&self) -> BTreeSet<String> {
        lock(&self.entries)
            .values()
            .filter(|e| e.stop.is_some())
            .map(|e| e.record.workspace_id.clone())
            .collect()
    }

    /// Stop every command of a workspace that is being destroyed, and forget them.
    pub(super) async fn stop_workspace(&self, workspace_id: &str) {
        let running: Vec<(mpsc::UnboundedSender<()>, Arc<tokio::sync::Notify>)> =
            lock(&self.entries)
                .values()
                .filter(|e| e.record.workspace_id == workspace_id)
                .filter_map(|e| e.stop.clone().map(|s| (s, e.exited.clone())))
                .collect();
        for (stop, exited) in running {
            let notified = exited.notified();
            if stop.send(()).is_ok() {
                let _ = tokio::time::timeout(STOP_GRACE * 2, notified).await;
            }
        }
        lock(&self.entries).retain(|_, e| e.record.workspace_id != workspace_id);
        self.save();
    }
}

async fn copy_to(mut from: Box<dyn AsyncRead + Send + Unpin>, path: PathBuf) {
    match tokio::fs::File::create(&path).await {
        Ok(mut file) => {
            let _ = tokio::io::copy(&mut from, &mut file).await;
        }
        Err(error) => {
            tracing::warn!(%error, path = %path.display(), "could not log a background command")
        }
    }
}

/// The last few KiB of a command's output, standard output then standard error.
fn tail(logs: &Path, id: &str) -> String {
    let mut text = String::new();
    for suffix in ["out", "err"] {
        let Ok(bytes) = std::fs::read(logs.join(format!("{id}.{suffix}"))) else {
            continue;
        };
        let start = bytes
            .len()
            .saturating_sub(usize::try_from(TAIL_BYTES).unwrap_or(usize::MAX));
        text.push_str(&String::from_utf8_lossy(&bytes[start..]));
    }
    text
}

fn exit_signal(record: &Record, output_tail: &str) -> v1::Signal {
    let payload = json!({
        "command_id": record.id,
        "name": record.name,
        "workspace_id": record.workspace_id,
        "status": record.state,
        "exit_code": record.exit_code,
        "output_tail": output_tail,
    });
    v1::Signal {
        run_id: record.run_id.clone(),
        attempt: record.attempt,
        signal_id: uuid::Uuid::now_v7().to_string(),
        kind: "command_exit".into(),
        at: Some(SystemTime::now().into()),
        payload_json: serde_json::to_vec(&payload).unwrap_or_default(),
    }
}
