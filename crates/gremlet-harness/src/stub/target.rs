use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use async_trait::async_trait;
use tokio::io::AsyncWriteExt;

use super::StubAdapter;
use crate::account::{AccountHome, Credential, LoginMethod, Secret};
use crate::contract::HarnessAdapter;
use crate::run::McpServer;
use crate::suite::{Models, Target};

/// The script the contract suite runs the stub with: one entry per prompt of the suite.
pub const CONTRACT_SCRIPT: &str = include_str!("contract-script.json");

const PROVIDER: &str = "stub";
const LOGIN_CODE: &str = "STUB-CODE";

/// The contract suite's target for the stub harness. It never spends a model turn, so it always
/// runs, in CI included. `program` is the `gremlet-stub-harness` binary.
#[derive(Debug, Clone)]
pub struct StubTarget {
    program: PathBuf,
}

impl StubTarget {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
        }
    }
}

#[async_trait]
impl Target for StubTarget {
    fn name(&self) -> &str {
        "stub"
    }

    fn uses_models(&self) -> bool {
        false
    }

    async fn adapter(&self, scratch: &Path) -> Result<Arc<dyn HarnessAdapter>> {
        let script = scratch.join("stub-script.json");
        tokio::fs::write(&script, CONTRACT_SCRIPT).await?;
        Ok(Arc::new(StubAdapter::new(&self.program, script)))
    }

    fn provider(&self) -> String {
        PROVIDER.into()
    }

    fn models(&self) -> Models {
        Models {
            lead: "stub-lead".into(),
            small: "stub-small".into(),
            large: "stub-large".into(),
            effort: None,
        }
    }

    async fn member_home(&self, scratch: &Path) -> Result<PathBuf> {
        let home = scratch.join("member-home");
        tokio::fs::create_dir_all(home.join(".stub")).await?;
        tokio::fs::write(home.join(".stub/config.json"), "{\"theme\":\"dark\"}\n").await?;
        Ok(home)
    }

    fn owner_config(&self, member_home: &Path) -> Vec<PathBuf> {
        vec![member_home.join(".stub")]
    }

    async fn account_home(&self, slot: &str, scratch: &Path) -> Result<AccountHome> {
        let home = AccountHome {
            label: format!("{slot}-sub"),
            dir: scratch.join(slot).join("accounts").join("stub-sub"),
            credential: Credential::Subscription {
                provider: PROVIDER.into(),
            },
        };
        if home.dir.join("login.json").exists() {
            return Ok(home);
        }
        tokio::fs::create_dir_all(&home.dir).await?;
        let spec = StubAdapter::new(&self.program, "").login_command(
            &home,
            LoginMethod::Browser {
                provider: PROVIDER.into(),
            },
        );
        let mut child = tokio::process::Command::new(&spec.program)
            .args(&spec.args)
            .env_clear()
            .envs(&spec.env)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .context("start the stub's sign-in")?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(format!("{LOGIN_CODE}\n").as_bytes())
                .await?;
        }
        ensure!(child.wait().await?.success(), "the stub's sign-in failed");
        Ok(home)
    }

    fn api_key(&self) -> Option<Secret> {
        Some(Secret::new("STUB-KEY-7f3a91"))
    }

    fn logging_shim(&self, log: &Path) -> McpServer {
        McpServer {
            key: "gremlet".into(),
            command: self.program.clone(),
            args: vec!["mcp-shim".into(), "--log".into(), log.display().to_string()],
        }
    }

    fn login_input(&self) -> Option<String> {
        Some(LOGIN_CODE.into())
    }

    fn run_timeout(&self) -> Duration {
        Duration::from_secs(30)
    }
}
