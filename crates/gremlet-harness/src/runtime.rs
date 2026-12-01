use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncWrite};

use crate::account::AccountHome;
use crate::error::Result;

/// The workspace runtime interface of section 7.1. The worker reaches every kind of workspace
/// through it, and an adapter starts its harness with [`WorkspaceRuntime::spawn`].
#[async_trait]
pub trait WorkspaceRuntime: Send + Sync {
    /// Create the workspace if it does not exist; idempotent.
    async fn ensure(&self, spec: &WorkspaceSpec) -> Result<WorkspaceHandle>;
    /// Start a process inside the workspace with the given argv, env, and cwd.
    async fn spawn(&self, ws: &WorkspaceHandle, cmd: ProcessSpec) -> Result<Box<dyn ChildProcess>>;
    /// The path of the workspace root as the harness sees it, and as the worker sees it.
    fn paths(&self, ws: &WorkspaceHandle) -> WorkspacePaths;
    /// Stop processes and release compute; keep the files.
    async fn suspend(&self, ws: &WorkspaceHandle) -> Result<()>;
    /// Delete everything.
    async fn destroy(&self, ws: &WorkspaceHandle) -> Result<()>;
    fn isolation(&self) -> IsolationLevel;
    /// The runtime an attempt's harness starts its processes with, when it is not this one:
    /// those processes see `home`, the harness's login home as the worker resolved it (D70), and
    /// no other process does. `login_files` names the files in it that hold the login itself
    /// ([`crate::HarnessAdapter::login_files`]), which a run that does not use the login must not
    /// read. `None` when every process sees the same files.
    fn for_attempt(
        self: Arc<Self>,
        home: &AccountHome,
        login_files: &[&str],
    ) -> Option<Arc<dyn WorkspaceRuntime>> {
        let _ = (home, login_files);
        None
    }
    /// The command that starts an interactive shell in `dir`, the workspace's directory as the
    /// worker sees it, for a person's workspace terminal (section 7.8), to run on a PTY. It
    /// carries none of a run's secrets and no harness login. `None` when this runtime opens
    /// no shell.
    fn shell(&self, ws: &WorkspaceHandle, dir: &Path) -> Option<ProcessSpec> {
        let _ = (ws, dir);
        None
    }
    /// Mount each `(source, target)` of `binds` read-only into every process of the workspace
    /// from now on, replacing what an earlier call bound: a relative target is under the
    /// workspace root as the harness sees it, an absolute one is that path. This is how a
    /// reader copy is shared (section 7.7). False when this runtime cannot bind, and the caller
    /// confines the processes another way.
    fn bind_read_only(&self, ws: &WorkspaceHandle, binds: &[(PathBuf, PathBuf)]) -> bool {
        let _ = (ws, binds);
        false
    }
}

/// A process started in a workspace: piped standard streams, a way to signal its whole process
/// group, and its exit status.
#[async_trait]
pub trait ChildProcess: Send {
    fn take_stdin(&mut self) -> Option<Box<dyn AsyncWrite + Send + Unpin>>;
    fn take_stdout(&mut self) -> Option<Box<dyn AsyncRead + Send + Unpin>>;
    fn take_stderr(&mut self) -> Option<Box<dyn AsyncRead + Send + Unpin>>;
    /// Signal the process group.
    fn signal(&self, signal: Signal) -> Result<()>;
    async fn wait(&mut self) -> Result<ExitStatus>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    Terminate,
    Kill,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExitStatus {
    /// None when a signal ended the process.
    pub code: Option<i32>,
}

/// What a workspace is made from. The key is unique per workspace on a worker (an issue id).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceSpec {
    pub key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WorkspaceHandle {
    pub key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspacePaths {
    pub inside: PathBuf,
    pub outside: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IsolationLevel {
    HostDir,
    Container,
    MicroVm,
}

/// A process to start. The runtime builds its environment from nothing plus `env`
/// (section 7.6).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    /// Defaults to the workspace root.
    pub cwd: Option<PathBuf>,
}

impl ProcessSpec {
    /// A copy-and-paste shell line, for the sign-in terminal. Environment values are shown, so a
    /// spec that is displayed never carries a secret in `env`.
    pub fn shell_line(&self) -> String {
        let mut parts: Vec<String> = self
            .env
            .iter()
            .map(|(k, v)| format!("{k}={}", shell_quote(v)))
            .collect();
        parts.push(shell_quote(&self.program.to_string_lossy()));
        parts.extend(self.args.iter().map(|a| shell_quote(a)));
        parts.join(" ")
    }
}

fn shell_quote(s: &str) -> String {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./=:@%+,".contains(c))
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_line_quotes_what_needs_it() {
        let spec = ProcessSpec {
            program: PathBuf::from("/opt/h/bin"),
            args: vec!["login".into(), "it's".into()],
            env: BTreeMap::from([("HOME_DIR".to_string(), "/a b".to_string())]),
            cwd: None,
        };
        assert_eq!(
            spec.shell_line(),
            "HOME_DIR='/a b' /opt/h/bin login 'it'\\''s'"
        );
    }
}
