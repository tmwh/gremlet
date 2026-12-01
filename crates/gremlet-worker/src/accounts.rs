//! Harness accounts on this worker (AGT-4, WRK-5; architecture section 10.4): the account
//! homes under `<root>/accounts/<account id>/`, what each one's harness reports about it, and
//! the sign-in terminal, a PTY that runs exactly one command, the adapter's sign-in command,
//! in one account's home, and closes when it exits. It is not a shell: the platform names an
//! account, never a command, and a TerminalOpen that names a command or a workspace is
//! refused. The terminal's bytes are relayed to the platform and never written anywhere.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::sync::mpsc;

use gremlet_core::id::AccountId;
use gremlet_harness::host::{HostRuntime, login_env};
use gremlet_harness::{AccountHome, Credential, HarnessAdapter, LoginMethod};
use gremlet_proto::v1::{
    AccountPresence, HarnessInstallation, Inventory, TerminalOpen, TerminalOutput, platform_frame,
    worker_frame,
};

use crate::inventory;

/// The file Gremlet keeps in each account home, naming its account.
const ACCOUNT_FILE: &str = "gremlet-account.json";
const OUTBOUND_CAPACITY: usize = 256;
const READ_CHUNK: usize = 16 * 1024;
const DEFAULT_COLS: u16 = 80;
const DEFAULT_ROWS: u16 = 24;

/// What Gremlet writes into an account home: which account, harness, and provider it is.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct AccountFile {
    account_id: String,
    harness: String,
    provider: String,
}

/// Input for one sign-in terminal.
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
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Accounts {
    /// Account homes under `root/accounts`, signed in and checked through `adapters`, one per
    /// harness name as a team names it ("claude_code", "codex", "oh_my_pi").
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
            }),
        }
    }

    fn home_dir(&self, account_id: &str) -> PathBuf {
        self.inner.root.join("accounts").join(account_id)
    }

    /// Every account home on this worker and what its harness reports about it. Homes
    /// without Gremlet's account file (such as a run's default home) are not accounts.
    pub async fn presence(&self) -> Vec<AccountPresence> {
        let Ok(entries) = std::fs::read_dir(self.inner.root.join("accounts")) else {
            return Vec::new();
        };
        let mut files: Vec<(PathBuf, AccountFile)> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let text = std::fs::read_to_string(entry.path().join(ACCOUNT_FILE)).ok()?;
                let file: AccountFile = serde_json::from_str(&text).ok()?;
                (file.account_id.parse::<AccountId>().is_ok()
                    && entry.file_name().to_str() == Some(file.account_id.as_str()))
                .then(|| (entry.path(), file))
            })
            .collect();
        files.sort_by(|a, b| a.1.account_id.cmp(&b.1.account_id));
        let mut out = Vec::with_capacity(files.len());
        for (dir, file) in files {
            let state = match self.inner.adapters.get(&file.harness) {
                None => "unknown",
                Some(adapter) => {
                    let home = AccountHome {
                        label: file.account_id.clone(),
                        dir,
                        credential: Credential::Subscription {
                            provider: file.provider.clone(),
                        },
                    };
                    match adapter.account_status(&home).await {
                        Ok(status) if status.signed_in => "signed_in",
                        Ok(_) => "signed_out",
                        Err(error) => {
                            tracing::warn!(account_id = %file.account_id, %error, "could not read an account's status");
                            "unknown"
                        }
                    }
                }
            };
            out.push(AccountPresence {
                account_id: file.account_id,
                harness: file.harness,
                signed_in: state == "signed_in",
                state: state.to_owned(),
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

    /// The connection ended: nobody can see a sign-in terminal any more, so each one ends.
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
            return self
                .refuse(
                    terminal_id,
                    "this worker opens no terminal into a workspace",
                )
                .await;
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
        let (input_tx, input) = mpsc::unbounded_channel();
        let added = match lock(&self.inner.terminals).entry(terminal_id.clone()) {
            std::collections::hash_map::Entry::Occupied(_) => false,
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(input_tx);
                true
            }
        };
        if !added {
            return self
                .refuse(terminal_id, "this terminal is already open")
                .await;
        }
        let exit_code = match self.run(&open, adapter.as_ref(), input).await {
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

    /// Prepares the account's home, runs the adapter's sign-in command in it on a PTY until
    /// it exits, and returns its exit code.
    async fn run(
        &self,
        open: &TerminalOpen,
        adapter: &dyn HarnessAdapter,
        mut input: mpsc::UnboundedReceiver<Input>,
    ) -> std::io::Result<i32> {
        let dir = self.home_dir(&open.account_id);
        prepare_home(&dir, open)?;
        let home = AccountHome {
            label: open.account_id.clone(),
            dir: dir.clone(),
            credential: Credential::Subscription {
                provider: open.provider.clone(),
            },
        };
        let spec = adapter.login_command(
            &home,
            LoginMethod::DeviceCode {
                provider: open.provider.clone(),
            },
        );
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
        let mut child = pty_process::Command::new(&spec.program)
            .args(&spec.args)
            .env_clear()
            .envs(login_env())
            .envs(&spec.env)
            .current_dir(spec.cwd.as_deref().unwrap_or(&dir))
            .kill_on_drop(true)
            .spawn(pts)
            .map_err(std::io::Error::other)?;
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

/// Creates the account's home, readable by this worker's user alone, with Gremlet's account
/// file. Never the member's own harness configuration (section 10.4, rule 2).
fn prepare_home(dir: &Path, open: &TerminalOpen) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    let file = AccountFile {
        account_id: open.account_id.clone(),
        harness: open.harness.clone(),
        provider: open.provider.clone(),
    };
    std::fs::write(
        dir.join(ACCOUNT_FILE),
        serde_json::to_vec_pretty(&file).map_err(std::io::Error::other)?,
    )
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
        assert!(!dir.path().join("accounts").exists(), "no home was made");
        assert!(accounts.presence().await.is_empty());
    }
}
