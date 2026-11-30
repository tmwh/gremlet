use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// A value that must never reach a log or an event, such as an API key.
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The value, for handing to the harness process and nothing else.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

/// What the harness signs in with (section 10.4).
#[derive(Debug, Clone)]
pub enum Credential {
    /// The login the member created in the account home with the harness's own sign-in.
    Subscription { provider: String },
    /// Delivered for one attempt and handed to the harness process; never written to the home.
    ApiKey { provider: String, key: Secret },
}

/// One account on one worker: the Gremlet-owned directory passed as the harness's config root
/// (sections 3.1 and 10.4). Never shared between members, never copied to another machine.
#[derive(Debug, Clone)]
pub struct AccountHome {
    pub label: String,
    pub dir: PathBuf,
    pub credential: Credential,
}

/// How the member signs in, in the sign-in terminal (section 3.9).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "method")]
pub enum LoginMethod {
    /// A URL opened in a browser, then a code pasted back into the terminal.
    Browser { provider: String },
    /// A URL and a user code entered in a browser on any device.
    DeviceCode { provider: String },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AccountStatus {
    pub signed_in: bool,
    /// Who, in a form safe to show (an email or an account label). Never a token.
    pub identity_hint: Option<String>,
    pub plan: Option<String>,
    pub limits: Vec<LimitWindow>,
    pub notes: Vec<String>,
}

/// One limit window of an account (sections 3.9 and 13.3).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LimitWindow {
    pub name: String,
    pub used_fraction: Option<f64>,
    pub resets_at: Option<String>,
    pub status: Option<String>,
}
