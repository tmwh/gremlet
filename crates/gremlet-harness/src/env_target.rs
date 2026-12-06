//! A contract-suite [`Target`] for a real, pinned harness, configured from the environment. Each
//! real adapter crate builds one in its `tests/contract.rs`; the suite runs it only when
//! `GREMLET_CONTRACT_HARNESS` names it and `CI` is not set (see the crate's README).
//!
//! - `GREMLET_CONTRACT_BIN`: the pinned harness binary, passed to the adapter factory.
//! - `GREMLET_CONTRACT_ACCOUNT_HOME`: an account home the member already signed in to. Without it,
//!   every run uses an API-key account in a fresh home under the test's directory, which needs
//!   `GREMLET_CONTRACT_API_KEY` (the scheduled job's way).
//! - `GREMLET_CONTRACT_MODEL`, `GREMLET_CONTRACT_MODEL_SMALL`, `GREMLET_CONTRACT_MODEL_LARGE`:
//!   the lead's and the two roster models, overriding the target's defaults.
//! - `GREMLET_CONTRACT_EFFORT`: the reasoning effort of all three, overriding the target's.
//! - `GREMLET_CONTRACT_PROVIDER`: the provider of the account's credential, overriding the
//!   target's, such as oh-my-pi's `openai-codex` for a subscription login.
//! - `GREMLET_CONTRACT_API_KEY`: an API key for S7's second half, and for every run when no
//!   account home is given.
//! - `GREMLET_CONTRACT_SHIM`: the `gremlet-stub-harness` binary that serves the logging MCP
//!   server; by default the nearest one in a directory above the test binary (build it first with
//!   `cargo build -p gremlet-harness --bin gremlet-stub-harness`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use async_trait::async_trait;

use crate::account::{AccountHome, Credential, Secret};
use crate::contract::HarnessAdapter;
use crate::run::McpServer;
use crate::suite::{Models, Target};

type Factory = dyn Fn(Option<PathBuf>) -> Arc<dyn HarnessAdapter> + Send + Sync;

/// A real harness under the contract suite. Building one never fails, so that the suite's tests
/// exist (and skip) where nothing is configured; a missing setting fails the selected run.
pub struct EnvTarget {
    name: String,
    provider: String,
    models: Models,
    factory: Box<Factory>,
    owner_config: Vec<PathBuf>,
    run_timeout: Duration,
}

impl EnvTarget {
    /// `name` is the adapter's name; `factory` builds the adapter from `GREMLET_CONTRACT_BIN`
    /// when it is set; `owner_config` are the member's own configuration files of this
    /// harness, relative to the home directory, which the runs must leave alone.
    pub fn new(
        name: &str,
        provider: &str,
        models: Models,
        owner_config: &[&str],
        factory: impl Fn(Option<PathBuf>) -> Arc<dyn HarnessAdapter> + Send + Sync + 'static,
    ) -> Self {
        let env = |key: &str, default: String| std::env::var(key).unwrap_or(default);
        Self {
            name: name.into(),
            provider: provider.into(),
            models: Models {
                lead: env("GREMLET_CONTRACT_MODEL", models.lead),
                small: env("GREMLET_CONTRACT_MODEL_SMALL", models.small),
                large: env("GREMLET_CONTRACT_MODEL_LARGE", models.large),
                effort: std::env::var("GREMLET_CONTRACT_EFFORT")
                    .ok()
                    .or(models.effort),
            },
            factory: Box::new(factory),
            owner_config: owner_config.iter().map(PathBuf::from).collect(),
            run_timeout: Duration::from_secs(420),
        }
    }

    fn shim_program() -> PathBuf {
        if let Some(path) = std::env::var_os("GREMLET_CONTRACT_SHIM") {
            return PathBuf::from(path);
        }
        let exe = std::env::current_exe().unwrap_or_default();
        exe.ancestors()
            .map(|dir| dir.join("gremlet-stub-harness"))
            .find(|candidate| candidate.is_file())
            .unwrap_or_else(|| PathBuf::from("gremlet-stub-harness"))
    }
}

#[async_trait]
impl Target for EnvTarget {
    fn name(&self) -> &str {
        &self.name
    }

    fn uses_models(&self) -> bool {
        true
    }

    async fn adapter(&self, _scratch: &Path) -> Result<Arc<dyn HarnessAdapter>> {
        Ok((self.factory)(
            std::env::var_os("GREMLET_CONTRACT_BIN").map(PathBuf::from),
        ))
    }

    fn provider(&self) -> String {
        std::env::var("GREMLET_CONTRACT_PROVIDER").unwrap_or_else(|_| self.provider.clone())
    }

    fn models(&self) -> Models {
        self.models.clone()
    }

    async fn member_home(&self, _scratch: &Path) -> Result<PathBuf> {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .context("HOME is not set")
    }

    fn owner_config(&self, member_home: &Path) -> Vec<PathBuf> {
        self.owner_config
            .iter()
            .map(|rel| member_home.join(rel))
            .collect()
    }

    async fn account_home(&self, slot: &str, scratch: &Path) -> Result<AccountHome> {
        let Some(dir) = std::env::var_os("GREMLET_CONTRACT_ACCOUNT_HOME").map(PathBuf::from) else {
            let key = self.api_key().context(
                "set GREMLET_CONTRACT_ACCOUNT_HOME to a signed-in account home or GREMLET_CONTRACT_API_KEY to a key",
            )?;
            let dir = scratch.join("api-key-account");
            tokio::fs::create_dir_all(&dir).await?;
            return Ok(AccountHome {
                label: format!("{slot}-api-key"),
                dir,
                credential: Credential::ApiKey {
                    provider: self.provider(),
                    key,
                },
            });
        };
        Ok(AccountHome {
            label: format!("{slot}-sub"),
            dir,
            credential: Credential::Subscription {
                provider: self.provider(),
            },
        })
    }

    fn api_key(&self) -> Option<Secret> {
        std::env::var("GREMLET_CONTRACT_API_KEY")
            .ok()
            .map(Secret::new)
    }

    fn logging_shim(&self, log: &Path) -> McpServer {
        let command = Self::shim_program();
        // Without it every toolset case reports the toolset as uncallable, which reads like a
        // harness fault: say what is actually missing.
        let on_path = std::env::var_os("PATH").is_some_and(|path| {
            std::env::split_paths(&path).any(|dir| dir.join(&command).is_file())
        });
        assert!(
            command.is_file() || on_path,
            "the contract suite's logging MCP server is missing: build the gremlet-stub-harness \
             binary and point GREMLET_CONTRACT_SHIM at it (looked for {})",
            command.display()
        );
        McpServer {
            key: "gremlet".into(),
            command,
            args: vec!["mcp-shim".into(), "--log".into(), log.display().to_string()],
        }
    }

    fn login_input(&self) -> Option<String> {
        None
    }

    fn run_timeout(&self) -> Duration {
        self.run_timeout
    }
}
