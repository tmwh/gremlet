//! A [`WorkspaceRuntime`] for plain directories on this machine. The contract suite and the stub
//! run on it; the worker's own host-directory runtime with worktrees (section 7.2) is M1 work.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use async_trait::async_trait;
use tokio::io::{AsyncRead, AsyncWrite};

use crate::error::{Error, IoContext, Result};
use crate::runtime::{
    ChildProcess, ExitStatus, IsolationLevel, ProcessSpec, Signal, WorkspaceHandle, WorkspacePaths,
    WorkspaceRuntime, WorkspaceSpec,
};

/// The worker's own variables that a harness started outside a run (to read an account's status)
/// needs to find its login, the macOS keychain being per user; nothing else of the worker's
/// environment is passed.
pub fn login_env() -> BTreeMap<String, String> {
    ["HOME", "USER", "LOGNAME", "PATH", "TMPDIR"]
        .into_iter()
        .filter_map(|k| std::env::var(k).ok().map(|v| (k.to_string(), v)))
        .collect()
}

/// Workspaces are `<root>/ws/<key>`. Processes get `base_env` plus their spec's `env` and
/// nothing else, and run in a process group of their own.
#[derive(Debug, Clone)]
pub struct HostRuntime {
    root: PathBuf,
    base_env: BTreeMap<String, String>,
}

impl HostRuntime {
    pub fn new(root: impl Into<PathBuf>, base_env: BTreeMap<String, String>) -> Self {
        Self {
            root: root.into(),
            base_env,
        }
    }

    fn dir(&self, key: &str) -> PathBuf {
        self.root.join("ws").join(key)
    }
}

#[async_trait]
impl WorkspaceRuntime for HostRuntime {
    async fn ensure(&self, spec: &WorkspaceSpec) -> Result<WorkspaceHandle> {
        if spec.key.is_empty() || spec.key.contains(['/', '\\']) || spec.key.starts_with('.') {
            return Err(Error::Invalid(format!("workspace key {:?}", spec.key)));
        }
        let dir = self.dir(&spec.key);
        tokio::fs::create_dir_all(&dir)
            .await
            .context(|| format!("create {}", dir.display()))?;
        Ok(WorkspaceHandle {
            key: spec.key.clone(),
        })
    }

    async fn spawn(&self, ws: &WorkspaceHandle, cmd: ProcessSpec) -> Result<Box<dyn ChildProcess>> {
        let cwd = cmd.cwd.clone().unwrap_or_else(|| self.dir(&ws.key));
        Ok(Box::new(spawn_host(&cmd, &self.base_env, &cwd)?))
    }

    /// The worker user's own shell, unconfined: the user's home and identity, the base
    /// environment, and nothing of a run.
    fn shell(&self, _ws: &WorkspaceHandle, dir: &Path) -> Option<ProcessSpec> {
        let program = std::env::var_os("SHELL")
            .map(PathBuf::from)
            .filter(|shell| shell.is_absolute())
            .unwrap_or_else(|| PathBuf::from("/bin/sh"));
        let mut env = login_env();
        env.extend(self.base_env.clone());
        env.insert("TERM".to_owned(), "xterm-256color".to_owned());
        Some(ProcessSpec {
            program,
            args: vec!["-i".to_owned()],
            env,
            cwd: Some(dir.to_path_buf()),
        })
    }

    fn paths(&self, ws: &WorkspaceHandle) -> WorkspacePaths {
        let dir = self.dir(&ws.key);
        WorkspacePaths {
            inside: dir.clone(),
            outside: dir,
        }
    }

    async fn suspend(&self, _ws: &WorkspaceHandle) -> Result<()> {
        Ok(())
    }

    async fn destroy(&self, ws: &WorkspaceHandle) -> Result<()> {
        let dir = self.dir(&ws.key);
        match tokio::fs::remove_dir_all(&dir).await {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            other => other.context(|| format!("remove {}", dir.display())),
        }
    }

    fn isolation(&self) -> IsolationLevel {
        IsolationLevel::HostDir
    }
}

/// Start a process on this machine with an environment built from `base_env` and the spec.
pub fn spawn_host(
    cmd: &ProcessSpec,
    base_env: &BTreeMap<String, String>,
    cwd: &Path,
) -> Result<HostChild> {
    let mut command = tokio::process::Command::new(&cmd.program);
    command
        .args(&cmd.args)
        .env_clear()
        .envs(base_env)
        .envs(&cmd.env)
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    command.process_group(0);
    let child = command
        .spawn()
        .context(|| format!("start {}", cmd.program.display()))?;
    Ok(HostChild { child })
}

pub struct HostChild {
    child: tokio::process::Child,
}

#[async_trait]
impl ChildProcess for HostChild {
    fn take_stdin(&mut self) -> Option<Box<dyn AsyncWrite + Send + Unpin>> {
        self.child
            .stdin
            .take()
            .map(|s| Box::new(s) as Box<dyn AsyncWrite + Send + Unpin>)
    }

    fn take_stdout(&mut self) -> Option<Box<dyn AsyncRead + Send + Unpin>> {
        self.child
            .stdout
            .take()
            .map(|s| Box::new(s) as Box<dyn AsyncRead + Send + Unpin>)
    }

    fn take_stderr(&mut self) -> Option<Box<dyn AsyncRead + Send + Unpin>> {
        self.child
            .stderr
            .take()
            .map(|s| Box::new(s) as Box<dyn AsyncRead + Send + Unpin>)
    }

    fn signal(&self, signal: Signal) -> Result<()> {
        let Some(pid) = self.child.id() else {
            return Ok(());
        };
        let name = match signal {
            Signal::Terminate => "TERM",
            Signal::Kill => "KILL",
        };
        std::process::Command::new("kill")
            .args(["-s", name, "--", &format!("-{pid}")])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .context(|| format!("signal process group {pid}"))?;
        Ok(())
    }

    async fn wait(&mut self) -> Result<ExitStatus> {
        let status = self
            .child
            .wait()
            .await
            .context(|| "wait for the harness process".to_string())?;
        Ok(ExitStatus {
            code: status.code(),
        })
    }
}
