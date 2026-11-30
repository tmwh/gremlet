//! What the spike's tests need to know about a harness beyond the contract. Not part of the
//! contract: none of this survives into the worker.

use crate::contract::{Credential, Host, HarnessAdapter};
use crate::owner::OwnerPath;

#[derive(Debug, Clone)]
pub struct AccountSpec {
    /// Used in the account home's directory name: `accounts/<harness>-<label>`.
    pub label: &'static str,
    pub provider: &'static str,
    /// For an API-key account, the environment variable of the test process that holds the key.
    pub key_env: Option<&'static str>,
}

#[derive(Debug, Clone)]
pub struct Models {
    /// The smallest model the harness offers on this account: the lead and one subagent use it.
    pub smallest: String,
    /// A different model, used for exactly one subagent in S4 to prove per-subagent models.
    pub alternate: String,
    pub effort: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Workaround {
    /// Tests it applies to, such as "S3".
    pub tests: &'static [&'static str],
    pub text: &'static str,
}

pub trait SpikeProfile {
    /// The first entry is the default subscription account.
    fn accounts(&self) -> Vec<AccountSpec>;
    fn models(&self, credential: &Credential) -> Models;
    /// Everything the adapter does that the architecture document did not foresee.
    fn workarounds(&self) -> Vec<Workaround>;
    /// How this harness names its shell tool in tool.call events, lower case, for test matching.
    fn shell_tool_names(&self) -> Vec<&'static str>;
    /// The member's own configuration of this harness, which the spike must leave untouched.
    fn owner_paths(&self, host: &Host) -> Vec<OwnerPath>;
}

pub trait SpikeAdapter: HarnessAdapter + SpikeProfile {}
impl<T: HarnessAdapter + SpikeProfile> SpikeAdapter for T {}
