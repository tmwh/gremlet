//! Workspace preparation (section 7.2): the directory an issue's runs work in, made through the
//! [`WorkspaceRuntime`].
//!
//! [`WorkspacePreparer`] is the seam where the workspace policy of section 7.7 (W1: blobless and
//! sparse fetches, parking, the shared checkout) plugs in. Until it does, [`PlainWorktrees`]
//! keeps one bare mirror per repository under `<root>/repos` and adds one git worktree per
//! repository to the workspace, on the branch the platform named. A workspace without
//! repositories is a plain folder (NCW-1). A workspace that already exists is left as it is, so
//! every run of an issue works in the same tree (RUN-7).

use std::path::{Path, PathBuf};
use std::process::Stdio;

use async_trait::async_trait;
use gremlet_harness::{WorkspaceHandle, WorkspaceRuntime, WorkspaceSpec};
use gremlet_proto::v1;
use sha2::{Digest as _, Sha256};

/// Why a workspace could not be prepared.
#[derive(Debug, thiserror::Error)]
pub enum PrepareError {
    /// The runtime refused or failed.
    #[error(transparent)]
    Runtime(#[from] gremlet_harness::Error),
    /// A git command failed.
    #[error("git {command}: {message}")]
    Git {
        /// The git sub-command.
        command: String,
        /// What git printed on standard error.
        message: String,
    },
    /// The specification cannot be honoured on this worker.
    #[error("{0}")]
    Invalid(String),
}

/// Makes and removes the workspace of one issue.
#[async_trait]
pub trait WorkspacePreparer: Send + Sync {
    /// Create the workspace if it does not exist and bring its repositories in. Idempotent: a
    /// workspace that exists is returned as it is.
    async fn prepare(
        &self,
        runtime: &dyn WorkspaceRuntime,
        spec: &v1::WorkspaceSpec,
    ) -> Result<WorkspaceHandle, PrepareError>;

    /// Delete the workspace and whatever the preparer keeps for it.
    async fn release(
        &self,
        runtime: &dyn WorkspaceRuntime,
        workspace: &WorkspaceHandle,
    ) -> Result<(), PrepareError>;
}

/// Plain git worktrees from bare mirrors kept under `repos`.
#[derive(Debug, Clone)]
pub struct PlainWorktrees {
    repos: PathBuf,
}

impl PlainWorktrees {
    /// Mirrors are kept in `repos`.
    pub fn new(repos: impl Into<PathBuf>) -> Self {
        Self {
            repos: repos.into(),
        }
    }

    fn mirror(&self, url: &str) -> PathBuf {
        let digest = Sha256::digest(url.as_bytes());
        let name: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
        self.repos.join(format!("{name}.git"))
    }

    async fn sync_mirror(&self, url: &str) -> Result<PathBuf, PrepareError> {
        let mirror = self.mirror(url);
        if mirror.join("HEAD").exists() {
            git(&mirror, &["fetch", "--quiet", "--prune", "origin"]).await?;
        } else {
            tokio::fs::create_dir_all(&self.repos).await.map_err(|e| {
                PrepareError::Invalid(format!("create {}: {e}", self.repos.display()))
            })?;
            let target = mirror.display().to_string();
            git(&self.repos, &["clone", "--quiet", "--mirror", url, &target]).await?;
        }
        Ok(mirror)
    }
}

#[async_trait]
impl WorkspacePreparer for PlainWorktrees {
    async fn prepare(
        &self,
        runtime: &dyn WorkspaceRuntime,
        spec: &v1::WorkspaceSpec,
    ) -> Result<WorkspaceHandle, PrepareError> {
        if !matches!(spec.runtime.as_str(), "" | "host_dir") {
            return Err(PrepareError::Invalid(format!(
                "this worker has no {:?} runtime",
                spec.runtime
            )));
        }
        let workspace = runtime
            .ensure(&WorkspaceSpec {
                key: spec.workspace_id.clone(),
            })
            .await?;
        let root = runtime.paths(&workspace).outside;
        for repository in &spec.repositories {
            let path = checkout_path(repository)?;
            let checkout = root.join(&path);
            if checkout.join(".git").exists() {
                continue;
            }
            let mirror = self.sync_mirror(&repository.url).await?;
            let branch = if repository.branch.is_empty() {
                format!("gremlet/{}", spec.workspace_id)
            } else {
                repository.branch.clone()
            };
            let base = if repository.base_ref.is_empty() {
                "HEAD"
            } else {
                repository.base_ref.as_str()
            };
            let target = checkout.display().to_string();
            let exists = git(
                &mirror,
                &[
                    "rev-parse",
                    "--verify",
                    "--quiet",
                    &format!("refs/heads/{branch}"),
                ],
            )
            .await
            .is_ok();
            if exists {
                git(&mirror, &["worktree", "add", "--quiet", &target, &branch]).await?;
            } else {
                git(
                    &mirror,
                    &["worktree", "add", "--quiet", "-b", &branch, &target, base],
                )
                .await?;
            }
        }
        Ok(workspace)
    }

    async fn release(
        &self,
        runtime: &dyn WorkspaceRuntime,
        workspace: &WorkspaceHandle,
    ) -> Result<(), PrepareError> {
        runtime.destroy(workspace).await?;
        let Ok(mut entries) = tokio::fs::read_dir(&self.repos).await else {
            return Ok(());
        };
        while let Ok(Some(entry)) = entries.next_entry().await {
            let _ = git(&entry.path(), &["worktree", "prune"]).await;
        }
        Ok(())
    }
}

/// Where a repository goes in the workspace: its path, else the last part of its URL.
fn checkout_path(repository: &v1::RepositorySpec) -> Result<PathBuf, PrepareError> {
    let path = if repository.path.is_empty() {
        let name = repository
            .url
            .trim_end_matches('/')
            .rsplit(['/', ':'])
            .next()
            .unwrap_or_default();
        name.strip_suffix(".git").unwrap_or(name).to_owned()
    } else {
        repository.path.clone()
    };
    let relative = Path::new(&path);
    let plain = relative
        .components()
        .all(|c| matches!(c, std::path::Component::Normal(_)));
    if path.is_empty() || !plain {
        return Err(PrepareError::Invalid(format!(
            "repository path {path:?} is not relative to the workspace"
        )));
    }
    Ok(relative.to_path_buf())
}

async fn git(dir: &Path, args: &[&str]) -> Result<(), PrepareError> {
    let output = tokio::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .output()
        .await
        .map_err(|e| PrepareError::Git {
            command: args.first().copied().unwrap_or_default().to_owned(),
            message: e.to_string(),
        })?;
    if output.status.success() {
        return Ok(());
    }
    Err(PrepareError::Git {
        command: args.first().copied().unwrap_or_default().to_owned(),
        message: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkouts_go_under_the_workspace_root_only() {
        let spec = |url: &str, path: &str| v1::RepositorySpec {
            url: url.into(),
            path: path.into(),
            ..Default::default()
        };
        assert_eq!(
            checkout_path(&spec("git@host:org/app.git", "")).ok(),
            Some(PathBuf::from("app"))
        );
        assert_eq!(
            checkout_path(&spec("/srv/repos/tool/", "")).ok(),
            Some(PathBuf::from("tool"))
        );
        assert_eq!(
            checkout_path(&spec("x", "src/app")).ok(),
            Some(PathBuf::from("src/app"))
        );
        assert!(checkout_path(&spec("x", "../escape")).is_err());
        assert!(checkout_path(&spec("x", "/abs")).is_err());
    }
}
