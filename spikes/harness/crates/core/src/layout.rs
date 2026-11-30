//! Directory layout of the spike's stand-in for a worker root (section 10.4).
//!
//!   <root>/accounts/<harness>-<label>/   account homes
//!   <root>/ws/<harness>-<issue>/         workspaces (machine A; machine B uses /workspace)
//!   <root>/meta/<harness>-<issue>/       per-session meta directory, shadow git, run directories
//!   <root>/state/<harness>-<issue>.json  what the tests remember between processes
//!   <results>/<machine>/<harness>/       test reports and event logs

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::contract::{Account, Credential, Host, Secret, SessionCx};
use crate::profile::{AccountSpec, SpikeAdapter};

#[derive(Debug, Clone)]
pub struct Spike {
    pub machine: String,
    pub root: PathBuf,
    pub results: PathBuf,
    /// When set, the workspace root is exactly this path (machine B: /workspace).
    pub workspace_override: Option<PathBuf>,
    pub host: Host,
}

/// Facts the tests carry from one process to the next, and across machines inside the bundle.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IssueState {
    pub harness_session_id: Option<String>,
    pub account_label: String,
    /// Test oracles: the nonce of S1, the subagents' marker words, and so on.
    pub oracle: BTreeMap<String, String>,
    pub history: Vec<String>,
}

impl Spike {
    pub fn from_env() -> Result<Spike> {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        let home = PathBuf::from(var("HOME").context("HOME is not set")?);
        let user = var("USER").or_else(|| var("LOGNAME")).unwrap_or_else(|| "unknown".into());
        let machine = var("GREMLET_SPIKE_MACHINE").unwrap_or_else(|| "a".into());
        let root = var("GREMLET_SPIKE_ROOT").map(PathBuf::from).unwrap_or_else(|| home.join(".gremlet-spike"));
        let results = var("GREMLET_SPIKE_RESULTS").map(PathBuf::from).unwrap_or_else(|| root.join("results"));
        let workspace_override = var("GREMLET_SPIKE_WORKSPACE").map(PathBuf::from);
        let mut base_env = BTreeMap::new();
        for key in ["PATH", "LANG", "LC_ALL", "TMPDIR", "TERM", "SHELL"] {
            if let Some(v) = var(key) {
                base_env.insert(key.to_string(), v);
            }
        }
        base_env.insert("HOME".into(), home.to_string_lossy().into_owned());
        base_env.insert("USER".into(), user.clone());
        base_env.insert("LOGNAME".into(), user.clone());
        let host = Host { os: std::env::consts::OS.to_string(), user, home, base_env, secrets: Vec::new() };
        Ok(Spike { machine, root, results, workspace_override, host })
    }

    pub fn account(&mut self, adapter: &dyn SpikeAdapter, label: Option<&str>) -> Result<Account> {
        let specs = adapter.accounts();
        let spec: &AccountSpec = match label {
            None => specs.first().context("the adapter lists no account")?,
            Some(l) => specs.iter().find(|s| s.label == l).with_context(|| {
                format!("unknown account {l:?}; known: {}", specs.iter().map(|s| s.label).collect::<Vec<_>>().join(", "))
            })?,
        };
        let name = adapter.descriptor().name;
        let home = self.root.join("accounts").join(format!("{name}-{}", spec.label));
        std::fs::create_dir_all(&home)?;
        set_private(&home)?;
        let credential = match spec.key_env {
            None => Credential::Subscription { provider: spec.provider.to_string() },
            Some(env) => {
                let key = std::env::var(env).ok().filter(|v| !v.is_empty());
                let Some(key) = key else { bail!("account {:?} needs the API key in {env}", spec.label) };
                self.host.secrets.push(Secret(key.clone()));
                Credential::ApiKey { provider: spec.provider.to_string(), key: Secret(key) }
            }
        };
        Ok(Account { label: spec.label.to_string(), home, credential })
    }

    pub fn workspace_root(&self, harness: &str, issue: &str) -> PathBuf {
        match &self.workspace_override {
            Some(p) => p.clone(),
            None => self.root.join("ws").join(format!("{harness}-{issue}")),
        }
    }

    pub fn meta_dir(&self, harness: &str, issue: &str) -> PathBuf {
        self.root.join("meta").join(format!("{harness}-{issue}"))
    }

    pub fn state_path(&self, harness: &str, issue: &str) -> PathBuf {
        self.root.join("state").join(format!("{harness}-{issue}.json"))
    }

    pub fn results_dir(&self, harness: &str) -> PathBuf {
        self.results.join(&self.machine).join(harness)
    }

    pub fn load_state(&self, harness: &str, issue: &str) -> Result<IssueState> {
        let path = self.state_path(harness, issue);
        if !path.exists() {
            return Ok(IssueState::default());
        }
        Ok(serde_json::from_slice(&std::fs::read(&path)?)?)
    }

    pub fn save_state(&self, harness: &str, issue: &str, state: &IssueState) -> Result<()> {
        let path = self.state_path(harness, issue);
        std::fs::create_dir_all(path.parent().unwrap())?;
        std::fs::write(&path, serde_json::to_vec_pretty(state)?)?;
        Ok(())
    }

    pub fn session_cx(&self, harness: &str, issue: &str, account: Account, state: &IssueState) -> Result<SessionCx> {
        let workspace_root = self.workspace_root(harness, issue);
        let meta_dir = self.meta_dir(harness, issue);
        std::fs::create_dir_all(&workspace_root)?;
        std::fs::create_dir_all(&meta_dir)?;
        Ok(SessionCx {
            host: self.host.clone(),
            workspace_root: workspace_root.canonicalize()?,
            account,
            meta_dir: meta_dir.canonicalize()?,
            session_key: format!("gremlet-{harness}-{issue}"),
            harness_session_id: state.harness_session_id.clone(),
        })
    }
}

pub fn set_private(dir: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    Ok(())
}
