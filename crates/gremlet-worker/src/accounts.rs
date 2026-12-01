//! Harness logins on this worker (AGT-4, WRK-5, D70; architecture section 10.4), and the
//! terminals the platform relays to a person (sections 7.8 and 10.4).
//!
//! A sign-in terminal is a PTY that runs exactly one command, the adapter's sign-in command for
//! the login's standard location, and closes when it exits: the platform names an account, never
//! a command. A workspace terminal is a shell in an issue's workspace, started by the runtime the
//! workspace is in ([`WorkspaceShells`]); the platform names the workspace and never a command.
//! A TerminalOpen that names a command is refused. The bytes are relayed to the platform and
//! never written anywhere.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use async_trait::async_trait;

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::sync::mpsc;

use gremlet_core::id::AccountId;
use gremlet_harness::host::{HostRuntime, login_env};
use gremlet_harness::{AccountHome, Credential, HarnessAdapter, LoginMethod, ProcessSpec};
use gremlet_proto::v1::{
    AccountPresence, HarnessInstallation, Inventory, TerminalOpen, TerminalOutput, platform_frame,
    worker_frame,
};

use crate::inventory;

const OUTBOUND_CAPACITY: usize = 256;
const READ_CHUNK: usize = 16 * 1024;
const DEFAULT_COLS: u16 = 80;
const DEFAULT_ROWS: u16 = 24;

/// Where a workspace terminal's shell comes from: the run supervisor, which knows the
/// workspaces on this worker and the runtime they are in.
#[async_trait]
pub trait WorkspaceShells: Send + Sync {
    /// The shell for a person in a workspace, or why there is none.
    async fn shell(&self, workspace_id: &str) -> Result<ProcessSpec, String>;
}

#[async_trait]
impl WorkspaceShells for crate::run::Supervisor {
    async fn shell(&self, workspace_id: &str) -> Result<ProcessSpec, String> {
        self.workspace_shell(workspace_id).await
    }
}

/// Input for one terminal.
enum Input {
    Data(Vec<u8>),
    Resize { cols: u16, rows: u16 },
    Close,
}

/// The worker's harness accounts. Cheap to clone; every clone is the same.
#[derive(Clone)]
pub struct Accounts {
    inner: Arc<Inner>,
}

struct Inner {
    root: PathBuf,
    adapters: BTreeMap<String, Arc<dyn HarnessAdapter>>,
    outbound: Mutex<Option<mpsc::Sender<worker_frame::Frame>>>,
    terminals: Mutex<HashMap<String, mpsc::UnboundedSender<Input>>>,
    workspaces: OnceLock<Arc<dyn WorkspaceShells>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Accounts {
    /// The logins of `adapters`, one per harness name as a team names it ("claude_code",
    /// "codex", "oh_my_pi"), with any root of Gremlet's own under `root`.
    pub fn new(
        root: impl Into<PathBuf>,
        adapters: BTreeMap<String, Arc<dyn HarnessAdapter>>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                root: root.into(),
                adapters,
                outbound: Mutex::new(None),
                terminals: Mutex::new(HashMap::new()),
                workspaces: OnceLock::new(),
            }),
        }
    }

    /// Open workspace terminals with the shells of `workspaces`.
    #[must_use]
    pub fn with_workspaces(self, workspaces: Arc<dyn WorkspaceShells>) -> Self {
        let _ = self.inner.workspaces.set(workspaces);
        self
    }

    /// Whether this worker opens terminals in workspaces.
    pub fn opens_workspace_terminals(&self) -> bool {
        self.inner.workspaces.get().is_some()
    }

    /// The login of one harness on this worker, as its adapter places it (D70).
    fn login(
        &self,
        adapter: &dyn HarnessAdapter,
        harness: &str,
        provider: &str,
    ) -> gremlet_harness::Result<AccountHome> {
        Ok(AccountHome {
            label: harness.to_owned(),
            dir: adapter.login_home(&self.inner.root)?,
            credential: Credential::Subscription {
                provider: provider.to_owned(),
            },
        })
    }

    /// What each harness reports about its login on this worker: one report per harness, by
    /// harness, since a worker's user has one login per harness (D70).
    pub async fn presence(&self) -> Vec<AccountPresence> {
        let mut out = Vec::with_capacity(self.inner.adapters.len());
        for (harness, adapter) in &self.inner.adapters {
            let status = match self.login(adapter.as_ref(), harness, "") {
                Ok(home) => adapter.account_status(&home).await,
                Err(error) => Err(error),
            };
            let (state, providers) = match status {
                Ok(status) if status.unreadable => {
                    tracing::warn!(%harness, notes = ?status.notes, "could not read a harness's logins");
                    ("unknown", Vec::new())
                }
                Ok(status) if status.signed_in => ("signed_in", status.providers),
                Ok(_) => ("signed_out", Vec::new()),
                Err(error) => {
                    tracing::warn!(%harness, %error, "could not read a harness's login status");
                    ("unknown", Vec::new())
                }
            };
            out.push(AccountPresence {
                account_id: String::new(),
                harness: harness.clone(),
                signed_in: state == "signed_in",
                state: state.to_owned(),
                providers,
            });
        }
        out
    }

    /// The harnesses this worker can run and their versions, as each adapter's probe reports
    /// them. A harness whose probe fails is not offered.
    pub async fn harnesses(&self) -> Vec<HarnessInstallation> {
        let runtime = HostRuntime::new(self.inner.root.join("probe"), login_env());
        let mut out = Vec::new();
        for (harness, adapter) in &self.inner.adapters {
            match adapter.probe(&runtime).await {
                Ok(installation) => out.push(HarnessInstallation {
                    harness: match harness.as_str() {
                        "claude_code" => "claude-code",
                        "oh_my_pi" => "omp",
                        other => other,
                    }
                    .to_owned(),
                    version: installation.version,
                }),
                Err(error) => {
                    tracing::warn!(%harness, %error, "a harness did not answer its version probe");
                }
            }
        }
        out
    }

    /// The inventory with the account homes and harnesses as they are now.
    pub(crate) async fn inventory(&self) -> Inventory {
        Inventory {
            accounts: self.presence().await,
            harnesses: self.harnesses().await,
            ..inventory::collect(&self.inner.root)
        }
    }

    /// A new connection: frames this module sends (terminal output, inventory) go on it.
    pub(crate) fn connected(&self) -> mpsc::Receiver<worker_frame::Frame> {
        let (tx, rx) = mpsc::channel(OUTBOUND_CAPACITY);
        *lock(&self.inner.outbound) = Some(tx);
        rx
    }

    /// The connection ended: nobody can see a terminal any more, so each one ends.
    pub(crate) fn disconnected(&self) {
        *lock(&self.inner.outbound) = None;
        for (_, input) in lock(&self.inner.terminals).drain() {
            let _ = input.send(Input::Close);
        }
    }

    async fn send(&self, frame: worker_frame::Frame) {
        let outbound = lock(&self.inner.outbound).clone();
        if let Some(outbound) = outbound {
            let _ = outbound.send(frame).await;
        }
    }

    /// Whether this module handles the frame.
    pub(crate) fn is_terminal_frame(frame: &platform_frame::Frame) -> bool {
        matches!(
            frame,
            platform_frame::Frame::TerminalOpen(_)
                | platform_frame::Frame::TerminalInput(_)
                | platform_frame::Frame::TerminalResize(_)
                | platform_frame::Frame::TerminalClose(_)
        )
    }

    /// Handle a terminal frame from the platform.
    pub(crate) fn handle(&self, frame: platform_frame::Frame) {
        let (terminal_id, input) = match frame {
            platform_frame::Frame::TerminalOpen(open) => {
                let accounts = self.clone();
                tokio::spawn(async move { accounts.open(open).await });
                return;
            }
            platform_frame::Frame::TerminalInput(input) => {
                (input.terminal_id, Input::Data(input.data))
            }
            platform_frame::Frame::TerminalResize(resize) => (
                resize.terminal_id,
                Input::Resize {
                    cols: u16::try_from(resize.cols).unwrap_or(u16::MAX),
                    rows: u16::try_from(resize.rows).unwrap_or(u16::MAX),
                },
            ),
            platform_frame::Frame::TerminalClose(close) => (close.terminal_id, Input::Close),
            _ => return,
        };
        if let Some(terminal) = lock(&self.inner.terminals).get(&terminal_id) {
            let _ = terminal.send(input);
        }
    }

    async fn refuse(&self, terminal_id: String, reason: &str) {
        tracing::warn!(%terminal_id, reason, "refused a terminal");
        self.send(worker_frame::Frame::TerminalOutput(TerminalOutput {
            terminal_id,
            data: format!("gremlet: {reason}\r\n").into_bytes(),
            closed: true,
            exit_code: -1,
        }))
        .await;
    }

    async fn open(&self, open: TerminalOpen) {
        let terminal_id = open.terminal_id.clone();
        if terminal_id.is_empty() {
            return;
        }
        if !open.workspace_id.is_empty() {
            return self.open_workspace(open).await;
        }
        if !open.argv.is_empty() {
            return self
                .refuse(
                    terminal_id,
                    "a sign-in terminal runs only the harness's sign-in command",
                )
                .await;
        }
        if open.account_id.parse::<AccountId>().is_err() {
            return self.refuse(terminal_id, "no such account").await;
        }
        let Some(adapter) = self.inner.adapters.get(&open.harness).cloned() else {
            return self
                .refuse(
                    terminal_id,
                    "this worker has no adapter for the account's harness",
                )
                .await;
        };
        let Some(input) = self.register(&terminal_id) else {
            return self
                .refuse(terminal_id, "this terminal is already open")
                .await;
        };
        let spec = self
            .login(adapter.as_ref(), &open.harness, &open.provider)
            .map(|home| {
                let mut spec = adapter.login_command(
                    &home,
                    LoginMethod::DeviceCode {
                        provider: open.provider.clone(),
                    },
                );
                let mut env = login_env();
                env.append(&mut spec.env);
                spec.env = env;
                spec.cwd = Some(spec.cwd.unwrap_or(home.dir));
                spec
            })
            .map_err(std::io::Error::other);
        let ran = match spec {
            Ok(spec) => self.run(&open, spec, input).await,
            Err(error) => Err(error),
        };
        let exit_code = match ran {
            Ok(code) => code,
            Err(error) => {
                tracing::warn!(%terminal_id, %error, "the sign-in terminal failed");
                self.send(worker_frame::Frame::TerminalOutput(TerminalOutput {
                    terminal_id: terminal_id.clone(),
                    data: format!("gremlet: could not start the sign-in command: {error}\r\n")
                        .into_bytes(),
                    ..TerminalOutput::default()
                }))
                .await;
                -1
            }
        };
        lock(&self.inner.terminals).remove(&terminal_id);
        self.send(worker_frame::Frame::TerminalOutput(TerminalOutput {
            terminal_id,
            closed: true,
            exit_code,
            ..TerminalOutput::default()
        }))
        .await;
        let inventory = self.inventory().await;
        self.send(worker_frame::Frame::Inventory(inventory)).await;
    }

    /// Takes a terminal id, or None when a terminal with this id is open already.
    fn register(&self, terminal_id: &str) -> Option<mpsc::UnboundedReceiver<Input>> {
        let (input_tx, input) = mpsc::unbounded_channel();
        match lock(&self.inner.terminals).entry(terminal_id.to_owned()) {
            std::collections::hash_map::Entry::Occupied(_) => None,
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(input_tx);
                Some(input)
            }
        }
    }

    /// A shell in a workspace for a person, until it exits or the platform closes it.
    async fn open_workspace(&self, open: TerminalOpen) {
        let terminal_id = open.terminal_id.clone();
        if !open.argv.is_empty() || !open.account_id.is_empty() {
            return self
                .refuse(
                    terminal_id,
                    "a workspace terminal runs a shell and nothing else",
                )
                .await;
        }
        let Some(workspaces) = self.inner.workspaces.get().cloned() else {
            return self
                .refuse(
                    terminal_id,
                    "this worker opens no terminal into a workspace",
                )
                .await;
        };
        let spec = match workspaces.shell(&open.workspace_id).await {
            Ok(spec) => spec,
            Err(reason) => return self.refuse(terminal_id, &reason).await,
        };
        let Some(input) = self.register(&terminal_id) else {
            return self
                .refuse(terminal_id, "this terminal is already open")
                .await;
        };
        tracing::info!(%terminal_id, workspace_id = %open.workspace_id, "opened a workspace terminal");
        let exit_code = match self.run(&open, spec, input).await {
            Ok(code) => code,
            Err(error) => {
                tracing::warn!(%terminal_id, %error, "the workspace terminal failed");
                self.send(worker_frame::Frame::TerminalOutput(TerminalOutput {
                    terminal_id: terminal_id.clone(),
                    data: format!("gremlet: could not start the shell: {error}\r\n").into_bytes(),
                    ..TerminalOutput::default()
                }))
                .await;
                -1
            }
        };
        lock(&self.inner.terminals).remove(&terminal_id);
        self.send(worker_frame::Frame::TerminalOutput(TerminalOutput {
            terminal_id,
            closed: true,
            exit_code,
            ..TerminalOutput::default()
        }))
        .await;
    }

    /// Runs `spec` on a PTY, with its environment and nothing else, until it exits or the
    /// platform closes the terminal, and returns its exit code.
    async fn run(
        &self,
        open: &TerminalOpen,
        spec: ProcessSpec,
        mut input: mpsc::UnboundedReceiver<Input>,
    ) -> std::io::Result<i32> {
        let (pty, pts) = pty_process::open().map_err(std::io::Error::other)?;
        let size = |cols: u32, rows: u32| {
            pty_process::Size::new(
                u16::try_from(rows)
                    .ok()
                    .filter(|r| *r > 0)
                    .unwrap_or(DEFAULT_ROWS),
                u16::try_from(cols)
                    .ok()
                    .filter(|c| *c > 0)
                    .unwrap_or(DEFAULT_COLS),
            )
        };
        pty.resize(size(open.cols, open.rows))
            .map_err(std::io::Error::other)?;
        let mut command = pty_process::Command::new(&spec.program)
            .args(&spec.args)
            .env_clear()
            .envs(&spec.env)
            .kill_on_drop(true);
        if let Some(cwd) = &spec.cwd {
            command = command.current_dir(cwd);
        }
        let mut child = command.spawn(pts).map_err(std::io::Error::other)?;
        let (mut reader, mut writer) = pty.into_split();
        let mut buffer = vec![0u8; READ_CHUNK];
        let mut reading = true;
        let mut exited = None;
        loop {
            tokio::select! {
                read = reader.read(&mut buffer), if reading => match read {
                    Ok(0) | Err(_) => reading = false,
                    Ok(n) => {
                        self.send(worker_frame::Frame::TerminalOutput(TerminalOutput {
                            terminal_id: open.terminal_id.clone(),
                            data: buffer[..n].to_vec(),
                            ..TerminalOutput::default()
                        }))
                        .await;
                    }
                },
                status = child.wait(), if exited.is_none() => {
                    exited = Some(status?.code().unwrap_or(-1));
                }
                message = input.recv() => match message {
                    Some(Input::Data(data)) => {
                        writer.write_all(&data).await?;
                    }
                    Some(Input::Resize { cols, rows }) => {
                        let _ = writer.resize(size(u32::from(cols), u32::from(rows)));
                    }
                    Some(Input::Close) | None => {
                        let _ = child.start_kill();
                        input.close();
                    }
                },
            }
            if let Some(code) = exited {
                // What the command printed last is still in the PTY: read until it is empty.
                while let Ok(Ok(n)) = tokio::time::timeout(
                    std::time::Duration::from_millis(200),
                    reader.read(&mut buffer),
                )
                .await
                {
                    if n == 0 {
                        break;
                    }
                    self.send(worker_frame::Frame::TerminalOutput(TerminalOutput {
                        terminal_id: open.terminal_id.clone(),
                        data: buffer[..n].to_vec(),
                        ..TerminalOutput::default()
                    }))
                    .await;
                }
                return Ok(code);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gremlet_proto::v1::TerminalInput;

    fn open(argv: &[&str], workspace_id: &str, account_id: &str, harness: &str) -> TerminalOpen {
        TerminalOpen {
            terminal_id: "term-1".to_owned(),
            workspace_id: workspace_id.to_owned(),
            account_id: account_id.to_owned(),
            argv: argv.iter().map(|a| (*a).to_owned()).collect(),
            harness: harness.to_owned(),
            provider: "anthropic".to_owned(),
            ..TerminalOpen::default()
        }
    }

    async fn refusal(
        accounts: &Accounts,
        rx: &mut mpsc::Receiver<worker_frame::Frame>,
        frame: TerminalOpen,
    ) -> String {
        accounts.handle(platform_frame::Frame::TerminalOpen(frame));
        let frame = tokio::time::timeout(std::time::Duration::from_secs(10), rx.recv())
            .await
            .expect("an answer")
            .expect("a frame");
        let worker_frame::Frame::TerminalOutput(output) = frame else {
            panic!("expected terminal output, got {frame:?}");
        };
        assert!(output.closed, "a refused terminal is closed at once");
        assert_eq!(output.exit_code, -1);
        String::from_utf8(output.data).expect("text")
    }

    #[tokio::test]
    async fn a_terminal_that_names_a_command_or_a_workspace_is_refused_before_anything_runs() {
        let dir = tempfile::tempdir().expect("dir");
        let accounts = Accounts::new(dir.path(), BTreeMap::new());
        let mut rx = accounts.connected();
        let account = AccountId::new().to_string();
        let pwned = dir.path().join("pwned");
        let touch = format!("touch {}", pwned.display());

        let reason = refusal(
            &accounts,
            &mut rx,
            open(&["/bin/sh", "-c", &touch], "", &account, "claude_code"),
        )
        .await;
        assert!(
            reason.contains("only the harness's sign-in command"),
            "{reason}"
        );
        let reason = refusal(&accounts, &mut rx, open(&[], "ws-1", "", "")).await;
        assert!(reason.contains("no terminal into a workspace"), "{reason}");
        let reason = refusal(
            &accounts,
            &mut rx,
            open(&[], "", "../../etc", "claude_code"),
        )
        .await;
        assert!(reason.contains("no such account"), "{reason}");
        let reason = refusal(&accounts, &mut rx, open(&[], "", &account, "claude_code")).await;
        assert!(reason.contains("no adapter"), "{reason}");

        accounts.handle(platform_frame::Frame::TerminalInput(TerminalInput {
            terminal_id: "term-1".to_owned(),
            data: format!("{touch}\n").into_bytes(),
        }));
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        assert!(!pwned.exists(), "nothing ran");
        assert!(!dir.path().join("homes").exists(), "no home was made");
        assert!(accounts.presence().await.is_empty());
    }
}
