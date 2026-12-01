//! Local accounts, sessions, and first-run setup (architecture section 10.1).

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use gremlet_core::id::{MemberId, OrganizationId, SessionId, UserId};
use gremlet_core::model::{ClientKind, Role};
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::{MembershipRow, SessionRow, UserRow};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::platform::internal;

/// A new session token: the value given to the client once, and the hash stored.
pub struct SessionToken {
    pub token: String,
    pub hash: Vec<u8>,
}

/// 256 random bits, base64url-encoded (section 10.1).
pub fn new_session_token() -> SessionToken {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("the operating system provides randomness");
    let token = URL_SAFE_NO_PAD.encode(bytes);
    SessionToken {
        hash: token_hash(&token),
        token,
    }
}

pub(crate) fn token_hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

/// A setup code a person can type: 20 characters from an alphabet without
/// look-alikes, about 100 bits.
pub(crate) fn new_setup_code() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
    let mut bytes = [0u8; 20];
    getrandom::fill(&mut bytes).expect("the operating system provides randomness");
    let code: String = bytes
        .iter()
        .map(|b| char::from(ALPHABET[usize::from(*b) % ALPHABET.len()]))
        .collect();
    format!(
        "{}-{}-{}-{}",
        &code[0..5],
        &code[5..10],
        &code[10..15],
        &code[15..20]
    )
}

pub(crate) fn setup_code_hash(code: &str) -> Vec<u8> {
    let normalized: String = code
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    Sha256::digest(normalized.as_bytes()).to_vec()
}

fn argon2() -> Argon2<'static> {
    let params = Params::new(19_456, 2, 1, None).expect("the OWASP parameters are valid");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

/// Argon2id with the OWASP parameters (19 MiB, 2 passes, 1 lane), stored in the
/// PHC string with the hash so they can be raised later.
pub(crate) async fn hash_password(password: String) -> Result<String> {
    tokio::task::spawn_blocking(move || {
        argon2()
            .hash_password(password.as_bytes())
            .map(|hash| hash.to_string())
            .map_err(internal)
    })
    .await
    .map_err(internal)?
}

/// Verifies a password against a stored hash, or against a fixed decoy when there
/// is none, so that an unknown email costs the same time as a wrong password.
pub(crate) async fn verify_password(stored: Option<String>, password: String) -> bool {
    static DECOY: OnceLock<String> = OnceLock::new();
    tokio::task::spawn_blocking(move || {
        let decoy = DECOY.get_or_init(|| {
            argon2()
                .hash_password(b"gremlet decoy password")
                .map(|hash| hash.to_string())
                .unwrap_or_default()
        });
        let real = stored.is_some();
        let text = stored.as_deref().unwrap_or(decoy);
        let Ok(parsed) = PasswordHash::new(text) else {
            return false;
        };
        argon2()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok()
            && real
    })
    .await
    .unwrap_or(false)
}

const FAILURE_WINDOW: Duration = Duration::from_secs(15 * 60);
const FAILURES_PER_ACCOUNT: usize = 10;
const FAILURES_PER_ADDRESS: usize = 50;

/// Failed sign-in attempts in the last 15 minutes, per account and per address.
/// In memory: each replica counts its own, which bounds guessing by the number of
/// replicas. A shared limit moves to Postgres with the multi-replica bus.
#[derive(Default)]
pub(crate) struct RateLimiter {
    failures: Mutex<HashMap<String, Vec<Instant>>>,
}

impl RateLimiter {
    fn keys(account: &str, address: &str) -> [(String, usize); 2] {
        [
            (
                format!("account:{}", account.to_lowercase()),
                FAILURES_PER_ACCOUNT,
            ),
            (format!("address:{address}"), FAILURES_PER_ADDRESS),
        ]
    }

    /// Refuses while either key has used up its failures.
    pub(crate) fn check(&self, account: &str, address: &str) -> Result<()> {
        let now = Instant::now();
        let mut failures = self
            .failures
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        failures.retain(|_, times| {
            times.retain(|time| now.duration_since(*time) < FAILURE_WINDOW);
            !times.is_empty()
        });
        for (key, limit) in Self::keys(account, address) {
            if let Some(times) = failures.get(&key).filter(|times| times.len() >= limit) {
                let oldest = times.iter().min().copied().unwrap_or(now);
                let wait = FAILURE_WINDOW
                    .saturating_sub(now.duration_since(oldest))
                    .as_secs()
                    .max(1);
                return Err(Error::rate_limited(
                    "too many failed attempts; try again later",
                    wait,
                ));
            }
        }
        Ok(())
    }

    pub(crate) fn failed(&self, account: &str, address: &str) {
        let mut failures = self
            .failures
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for (key, _) in Self::keys(account, address) {
            failures.entry(key).or_default().push(Instant::now());
        }
    }

    pub(crate) fn succeeded(&self, account: &str) {
        let mut failures = self
            .failures
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        failures.remove(&format!("account:{}", account.to_lowercase()));
    }
}

/// How long a new session lasts.
pub(crate) fn session_lifetime(kind: ClientKind) -> time::Duration {
    match kind {
        ClientKind::Web => time::Duration::days(14),
        ClientKind::Cli | ClientKind::Native => time::Duration::days(90),
    }
}

pub(crate) const PASSWORD_MIN_CHARS: usize = 10;
pub(crate) const PASSWORD_MAX_CHARS: usize = 1024;

pub(crate) fn check_password_rules(password: &str) -> Result<()> {
    let length = password.chars().count();
    if !(PASSWORD_MIN_CHARS..=PASSWORD_MAX_CHARS).contains(&length) {
        return Err(Error::invalid_input(format!(
            "password must be {PASSWORD_MIN_CHARS} to {PASSWORD_MAX_CHARS} characters"
        )));
    }
    Ok(())
}

pub(crate) fn check_setup_organization(organization: &SetupOrganization) -> Result<()> {
    let name_length = organization.name.trim().chars().count();
    if !(1..=200).contains(&name_length) {
        return Err(Error::invalid_input(
            "organization.name must be 1 to 200 characters",
        ));
    }
    let slug_valid = organization.slug.len() <= 63
        && !organization.slug.is_empty()
        && organization.slug.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        });
    if !slug_valid {
        return Err(Error::invalid_input(
            "organization.slug must be lowercase letters and digits in groups joined by hyphens",
        ));
    }
    let prefix = organization.issue_prefix.as_bytes();
    let prefix_valid = (1..=10).contains(&prefix.len())
        && prefix[0].is_ascii_uppercase()
        && prefix
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    if !prefix_valid {
        return Err(Error::invalid_input(
            "organization.issue_prefix must be an uppercase letter and up to nine uppercase letters or digits",
        ));
    }
    Ok(())
}

pub(crate) fn check_client_name(client_name: Option<&str>) -> Result<()> {
    if client_name.is_some_and(|name| name.chars().count() > 200) {
        return Err(Error::invalid_input(
            "client_name must be at most 200 characters",
        ));
    }
    Ok(())
}

pub(crate) fn check_email(email: &str) -> Result<()> {
    let valid = email.len() <= 254
        && email.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty() && domain.contains('.') && !email.contains(char::is_whitespace)
        });
    if valid {
        Ok(())
    } else {
        Err(Error::invalid_input("email is not an email address"))
    }
}

/// Signs a person in with an email and a password.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SignInInput {
    /// The email address of the account.
    pub email: String,
    /// The account's password.
    pub password: String,
    /// The kind of client. `web` gets the session in a cookie; `cli` and `native` get a bearer token in the response.
    pub client: ClientKind,
    /// A name for the client, shown in the list of sessions, such as `MacBook Pro`.
    pub client_name: Option<String>,
}

/// The organization first-run setup creates.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetupOrganization {
    /// The display name.
    pub name: String,
    /// A URL-safe name: lowercase letters and digits in groups joined by hyphens.
    pub slug: String,
    /// The prefix of issue keys: an uppercase letter and up to nine uppercase letters or digits.
    pub issue_prefix: String,
}

/// Creates the first administrator of a new instance, with the setup code the server printed (INS-2).
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetupInput {
    /// The one-time setup code from the install script or the server's log.
    pub setup_code: String,
    /// The administrator's email address.
    pub email: String,
    /// The administrator's name.
    pub name: String,
    /// The administrator's password, 10 to 1024 characters.
    pub password: String,
    /// The first organization; the administrator becomes its owner.
    pub organization: SetupOrganization,
    /// The kind of client, as in sign-in.
    pub client: ClientKind,
    /// A name for the client, as in sign-in.
    pub client_name: Option<String>,
}

/// Whether the instance still needs first-run setup.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SetupStatus {
    /// True while no user exists: create the first administrator with `POST /v1/setup`.
    pub required: bool,
}

/// The token of an invitation link.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InvitationTokenInput {
    /// The token from the invitation link, the part after `/invite/`.
    pub token: String,
}

/// What an invitation offers, shown to the invited person before they accept.
#[derive(Debug, Serialize, JsonSchema)]
pub struct InvitationPreview {
    /// The name of the organization the invitation joins.
    pub organization_name: String,
    /// The role the invited person gets.
    pub role: Role,
    /// The email address the invitation is for, when it names one: only an account with
    /// this email can accept it.
    pub email: Option<String>,
    /// The name of the member who invited them.
    pub invited_by: String,
    /// When the link stops working.
    pub expires_at: Timestamp,
}

/// Accepts an invitation: joins the organization with the invitation's role and signs in.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AcceptInvitationInput {
    /// The token from the invitation link.
    pub token: String,
    /// The person's email address. For an invitation that names an email, it must be that one.
    pub email: String,
    /// The person's name, for a new account; ignored when the email already has an account.
    pub name: Option<String>,
    /// A new password, 10 to 1024 characters, or the existing account's password when the
    /// email already has an account on this instance.
    pub password: String,
    /// The kind of client, as in sign-in.
    pub client: ClientKind,
    /// A name for the client, as in sign-in.
    pub client_name: Option<String>,
}

/// A signed-in client session.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SessionView {
    /// The session's identifier.
    pub id: SessionId,
    /// The kind of client the session belongs to.
    pub kind: ClientKind,
    /// The name the client gave, if any.
    pub client_name: Option<String>,
    /// When the session was created.
    pub created_at: Timestamp,
    /// When the session expires unless it is revoked first.
    pub expires_at: Timestamp,
}

/// A person on the instance.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct UserView {
    /// The person's identifier.
    pub id: UserId,
    /// The person's email address.
    pub email: String,
    /// The person's name.
    pub name: String,
    /// Whether the person administers the instance. Grants nothing inside an organization.
    pub is_instance_admin: bool,
}

/// An organization the person belongs to, with their membership.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct MembershipView {
    /// The organization's identifier: send it as `Gremlet-Organization`.
    pub id: OrganizationId,
    /// The organization's URL-safe name.
    pub slug: String,
    /// The organization's display name.
    pub name: String,
    /// The prefix of the organization's issue keys.
    pub issue_prefix: String,
    /// The person's membership in the organization.
    pub member_id: MemberId,
    /// The person's role in the organization.
    pub role: Role,
}

/// The current session, its person, and their organizations; or, for a request signed with a
/// personal access token, the token, its person, and the one organization it is bound to.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SessionInfo {
    /// The session. Absent for a personal access token.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionView>,
    /// The personal access token the request was signed with. Absent for a session.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<crate::credentials::TokenView>,
    /// The signed-in person.
    pub user: UserView,
    /// The organizations the person belongs to, by name.
    pub organizations: Vec<MembershipView>,
}

/// A new session.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SignedIn {
    /// The session.
    pub session: SessionView,
    /// The signed-in person.
    pub user: UserView,
    /// The organizations the person belongs to, by name.
    pub organizations: Vec<MembershipView>,
    /// The bearer token, for `cli` and `native` clients only; shown once. Null for `web`, whose token is in the cookie.
    pub token: Option<String>,
}

/// A new session and the token to give the client, which the API layer puts in
/// the cookie (`web`) or leaves in the response body (`cli`, `native`).
pub struct SessionGrant {
    pub signed_in: SignedIn,
    pub token: String,
}

pub(crate) fn session_info(
    session: SessionRow,
    user: UserRow,
    memberships: Vec<MembershipRow>,
) -> Result<SessionInfo> {
    let session = SessionView {
        id: SessionId::from_uuid(session.id),
        kind: session.kind.parse().map_err(internal)?,
        client_name: session.client_name,
        created_at: session.created_at.into(),
        expires_at: session.expires_at.into(),
    };
    signed_in_as(Some(session), None, user, memberships)
}

pub(crate) fn token_info(
    token: crate::credentials::TokenView,
    user: UserRow,
    memberships: Vec<MembershipRow>,
) -> Result<SessionInfo> {
    signed_in_as(None, Some(token), user, memberships)
}

fn signed_in_as(
    session: Option<SessionView>,
    token: Option<crate::credentials::TokenView>,
    user: UserRow,
    memberships: Vec<MembershipRow>,
) -> Result<SessionInfo> {
    Ok(SessionInfo {
        session,
        token,
        user: UserView {
            id: UserId::from_uuid(user.id),
            email: user.email,
            name: user.name,
            is_instance_admin: user.is_instance_admin,
        },
        organizations: memberships
            .into_iter()
            .map(|row| {
                Ok(MembershipView {
                    id: OrganizationId::from_uuid(row.org_id),
                    slug: row.slug,
                    name: row.name,
                    issue_prefix: row.issue_prefix,
                    member_id: MemberId::from_uuid(row.member_id),
                    role: row.role.parse().map_err(internal)?,
                })
            })
            .collect::<Result<_>>()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_codes_are_typable_and_compared_loosely() {
        let code = new_setup_code();
        assert_eq!(code.len(), 23);
        assert_eq!(
            setup_code_hash(&code),
            setup_code_hash(&code.to_lowercase().replace('-', " "))
        );
        assert_ne!(setup_code_hash(&code), setup_code_hash(&new_setup_code()));
    }

    #[test]
    fn the_rate_limiter_counts_failures_per_account() {
        let limiter = RateLimiter::default();
        for _ in 0..FAILURES_PER_ACCOUNT {
            assert!(limiter.check("A@example.com", "10.0.0.1").is_ok());
            limiter.failed("a@example.com", "10.0.0.1");
        }
        let error = limiter
            .check("a@example.com", "10.0.0.2")
            .expect_err("limited");
        assert_eq!(error.code, gremlet_core::ErrorCode::RateLimited);
        assert!(error.retry_after.is_some_and(|seconds| seconds > 0));
        assert!(
            limiter.check("b@example.com", "10.0.0.1").is_ok(),
            "another account is not limited"
        );
        limiter.succeeded("a@example.com");
        assert!(limiter.check("a@example.com", "10.0.0.2").is_ok());
    }
}
