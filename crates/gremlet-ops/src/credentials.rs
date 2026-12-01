//! Credentials beyond the session (architecture section 10.1, ADR-0041): personal access tokens,
//! the audiences and scopes that bound what a token may call, and what only a session may do.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use gremlet_core::id::{ApiTokenId, OrganizationId};
use gremlet_core::principal::Principal;
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth::token_hash;
use crate::operation::{Capability, Effect, OperationDef};

/// The prefix of a personal access token, followed by the organization's id as 32 hex digits, an
/// underscore, and 256 random bits in URL-safe base64.
pub const PERSONAL_TOKEN_PREFIX: &str = "gremlet_pat_";

/// The prefixes of every token the platform issues: personal access tokens, and the OAuth access,
/// refresh, authorization-code, and device-code tokens. A secret holds none of them, so a
/// member's token never reaches a run.
pub const TOKEN_PREFIXES: [&str; 5] = [
    PERSONAL_TOKEN_PREFIX,
    "gremlet_oat_",
    "gremlet_ort_",
    "gremlet_oac_",
    "gremlet_odc_",
];

/// Whether a value holds a token the platform issued.
pub fn holds_token(value: &str) -> bool {
    TOKEN_PREFIXES.iter().any(|prefix| value.contains(prefix))
}

/// Whether a bearer credential is a token rather than a session: a token names its own
/// organization.
pub fn is_token(credential: &str) -> bool {
    credential.starts_with(PERSONAL_TOKEN_PREFIX)
}

/// Where a token may be used.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Audience {
    /// The REST API, the change stream, and `GET /v1/session`: the CLI and scripts.
    Api,
    /// The remote MCP server at `/mcp`.
    Mcp,
}

impl Audience {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Api => "api",
            Self::Mcp => "mcp",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        [Self::Api, Self::Mcp]
            .into_iter()
            .find(|audience| audience.as_str() == text)
    }
}

/// The scope that allows every read within what the member may see. The other scopes are the
/// capability groups, each allowing that group's reads and writes.
pub const READ_SCOPE: &str = "read";

/// Whether a scope exists.
pub fn is_scope(scope: &str) -> bool {
    scope == READ_SCOPE
        || Capability::ALL
            .iter()
            .any(|capability| capability.as_str() == scope)
}

/// Operations only a signed-in session may call: those that mint, approve, or extend a
/// credential, and those that change what a person may do. A token never calls them, so it can
/// never make another credential or widen anyone's access.
pub const SESSION_ONLY: &[&str] = &[
    "api_token.create",
    "enrollment_token.create",
    "worker_pairing.confirm",
    "member.revoke_credentials",
];

/// What a member's credential lets them call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Grant {
    /// A signed-in session: everything the member's role allows.
    Session,
    /// A personal access token: what the member's role allows, within its scopes.
    Token {
        id: ApiTokenId,
        audiences: Vec<Audience>,
        scopes: Vec<String>,
        expires_at: Timestamp,
    },
}

impl Grant {
    /// Refuses an operation the credential may not call, whatever the member's role.
    pub fn allows(&self, def: &OperationDef) -> Result<()> {
        let Self::Token { scopes, .. } = self else {
            return Ok(());
        };
        if SESSION_ONLY.contains(&def.name) {
            return Err(Error::forbidden(format!(
                "only a signed-in session can call {}: a token never makes a credential or \
                 changes what anyone may do",
                def.name
            )));
        }
        let needed = def.capability.as_str();
        let read = def.effect == Effect::Read;
        if scopes
            .iter()
            .any(|scope| scope == needed || (read && scope == READ_SCOPE))
        {
            return Ok(());
        }
        Err(Error::forbidden(format!(
            "this token's scopes do not include {needed}{}, which {} needs",
            if read { " or read" } else { "" },
            def.name
        )))
    }

    /// Whether the credential may open the change stream, which carries what the member reads.
    pub fn reads(&self) -> bool {
        match self {
            Self::Session => true,
            Self::Token { scopes, .. } => scopes
                .iter()
                .any(|scope| scope == READ_SCOPE || scope == Capability::Issues.as_str()),
        }
    }
}

/// An authenticated request: the member, and what their credential lets them call.
#[derive(Clone, Debug)]
pub struct Caller {
    pub principal: Principal,
    pub grant: Grant,
}

/// The token behind `GET /v1/session` when a request is not signed in with a session.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct TokenView {
    /// The token's identifier. Not the token.
    pub id: ApiTokenId,
    /// Where the token may be used.
    pub audiences: Vec<Audience>,
    /// What the token may call, within what the member's role allows.
    pub scopes: Vec<String>,
    /// When the token stops being accepted unless it is revoked first.
    pub expires_at: Timestamp,
}

pub(crate) fn audiences(stored: &[String]) -> Result<Vec<Audience>> {
    stored
        .iter()
        .map(|text| {
            Audience::parse(text)
                .ok_or_else(|| Error::internal(format!("a token has the audience {text:?}")))
        })
        .collect()
}

/// A new personal access token: the value given to the member once, its hash, and the last
/// four characters the list shows.
pub(crate) struct NewToken {
    pub token: String,
    pub hash: Vec<u8>,
    pub last4: String,
}

pub(crate) fn new_personal_token(org: OrganizationId) -> NewToken {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("the operating system provides randomness");
    let token = format!(
        "{PERSONAL_TOKEN_PREFIX}{}_{}",
        org.uuid().simple(),
        URL_SAFE_NO_PAD.encode(bytes)
    );
    NewToken {
        hash: token_hash(&token),
        last4: token[token.len() - 4..].to_owned(),
        token,
    }
}

/// The organization a personal access token names, or None when it is not shaped like one.
pub(crate) fn personal_token_organization(token: &str) -> Option<OrganizationId> {
    let (organization, secret) = token.strip_prefix(PERSONAL_TOKEN_PREFIX)?.split_once('_')?;
    if organization.len() != 32 || secret.is_empty() {
        return None;
    }
    Uuid::try_parse(organization)
        .ok()
        .map(OrganizationId::from_uuid)
}

/// Requests with a bearer credential that was unknown, expired, or revoked, per address: past
/// the limit an address is refused for the rest of the window. In memory, like the sign-in
/// limit: each replica counts its own.
#[derive(Default)]
pub(crate) struct BearerFailures {
    failures: Mutex<HashMap<String, Vec<Instant>>>,
}

const BEARER_FAILURES_PER_ADDRESS: usize = 60;
const BEARER_FAILURE_WINDOW: Duration = Duration::from_secs(60);

impl BearerFailures {
    pub(crate) fn check(&self, address: &str) -> Result<()> {
        let now = Instant::now();
        let mut failures = self
            .failures
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        failures.retain(|_, times| {
            times.retain(|time| now.duration_since(*time) < BEARER_FAILURE_WINDOW);
            !times.is_empty()
        });
        let Some(times) = failures
            .get(address)
            .filter(|times| times.len() >= BEARER_FAILURES_PER_ADDRESS)
        else {
            return Ok(());
        };
        let oldest = times.iter().min().copied().unwrap_or(now);
        let wait = BEARER_FAILURE_WINDOW
            .saturating_sub(now.duration_since(oldest))
            .as_secs()
            .max(1);
        Err(Error::rate_limited(
            "too many requests with a credential that is not valid; try again later",
            wait,
        ))
    }

    pub(crate) fn failed(&self, address: &str) {
        self.failures
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .entry(address.to_owned())
            .or_default()
            .push(Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_personal_token_names_its_organization_and_holds_256_bits() {
        let org = OrganizationId::new();
        let new = new_personal_token(org);
        assert_eq!(personal_token_organization(&new.token), Some(org));
        assert!(is_token(&new.token));
        assert!(holds_token(&format!("export TOKEN={}", new.token)));
        assert_eq!(new.token.len(), PERSONAL_TOKEN_PREFIX.len() + 32 + 1 + 43);
        assert_eq!(new.hash, token_hash(&new.token));
        assert!(new.token.ends_with(&new.last4));
        assert_eq!(personal_token_organization("gremlet_pat_nothex_x"), None);
        assert_eq!(personal_token_organization("a-session-token"), None);
    }

    #[test]
    fn every_capability_is_a_scope() {
        for capability in Capability::ALL {
            assert!(is_scope(capability.as_str()));
        }
        assert!(is_scope(READ_SCOPE));
        assert!(!is_scope("admin"));
    }

    #[test]
    fn bearer_failures_are_limited_per_address() {
        let failures = BearerFailures::default();
        for _ in 0..BEARER_FAILURES_PER_ADDRESS {
            failures.check("198.51.100.1").unwrap();
            failures.failed("198.51.100.1");
        }
        assert!(failures.check("198.51.100.1").is_err());
        failures.check("198.51.100.2").unwrap();
    }
}
