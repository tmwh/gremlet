//! The OAuth issuer for the CLI (architecture section 10.1, ADR-0041). Device sign-in (RFC 8628)
//! gives the CLI an access token for the REST API and a refresh token, both bound to the member
//! who approved it in the organization they chose. A refresh rotates the pair within its family,
//! and a refresh token presented a second time ends the whole family.

use gremlet_core::id::{MemberId, OAuthAuthorizationId, OrganizationId};
use gremlet_db::{DevicePoll, NewDeviceRequest, NewOAuthToken, Refresh};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::Platform;
use crate::auth::token_hash;
use crate::credentials::{self, Audience, DEVICE_CODE_PREFIX, SCOPES};
use crate::platform::internal;

/// The CLI, the one client that may use device sign-in.
pub const CLI_CLIENT_ID: &str = "gremlet-cli";

/// What the device screen and the list of sign-ins call the CLI.
pub const CLI_CLIENT_NAME: &str = "Gremlet CLI";

/// The web app's page where a person types the code the CLI shows.
pub const DEVICE_PATH: &str = "/device";

/// How long a device code and its user code wait for a person.
const DEVICE_LIFETIME: Duration = Duration::minutes(10);
/// How long the CLI waits between polls, at first.
const POLL_INTERVAL_S: i32 = 5;
/// How many requests one address may have waiting at once.
const PENDING_PER_ADDRESS: i64 = 20;
/// How long an access token is accepted.
const ACCESS_LIFETIME: Duration = Duration::hours(1);
/// How long a refresh token is accepted after it was given.
const REFRESH_LIFETIME: Duration = Duration::days(30);
/// How long a sign-in lasts before the person signs in again.
pub(crate) const FAMILY_LIFETIME: Duration = Duration::days(90);

/// The characters of a user code: no look-alikes, as in pairing and setup codes.
const USER_CODE_ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
const USER_CODE_LENGTH: usize = 8;

/// An answer an OAuth endpoint gives instead of a token (RFC 6749 section 5.2, RFC 8628 section
/// 3.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OAuthError {
    /// The error code, such as invalid_grant or authorization_pending.
    pub error: &'static str,
    /// One sentence on what went wrong and what to do.
    pub description: String,
    /// The HTTP status: 400, 401 for invalid_client, 429 over a rate limit, 500 for a failure
    /// inside the platform.
    pub status: u16,
    /// For 429: whole seconds until a retry can succeed.
    pub retry_after: Option<u64>,
}

impl OAuthError {
    pub(crate) fn new(error: &'static str, description: impl Into<String>) -> Self {
        Self {
            error,
            description: description.into(),
            status: 400,
            retry_after: None,
        }
    }

    fn unknown_client() -> Self {
        Self {
            status: 401,
            ..Self::new(
                "invalid_client",
                format!("only {CLI_CLIENT_ID} may sign in with a device code"),
            )
        }
    }
}

impl From<gremlet_core::Error> for OAuthError {
    fn from(error: gremlet_core::Error) -> Self {
        match error.retry_after {
            Some(retry_after) if error.code == gremlet_core::ErrorCode::RateLimited => Self {
                status: 429,
                retry_after: Some(retry_after),
                ..Self::new("slow_down", error.message)
            },
            _ => Self {
                status: 500,
                ..Self::new("server_error", "the platform could not answer; try again")
            },
        }
    }
}

/// A device sign-in that waits for a person (RFC 8628 section 3.2).
#[derive(Debug, Clone, Serialize)]
pub struct DeviceAuthorization {
    /// What the CLI polls the token endpoint with. Not shown to anyone.
    pub device_code: String,
    /// What the person types on the device page, such as ABCD-EFGH.
    pub user_code: String,
    /// The device page.
    pub verification_uri: String,
    /// The device page with the code filled in.
    pub verification_uri_complete: String,
    /// Seconds until both codes expire.
    pub expires_in: u64,
    /// Seconds to wait between polls.
    pub interval: u64,
}

/// What the token endpoint is asked for, as its form fields (RFC 6749 sections 4.1.3 and 6,
/// RFC 7636 section 4.5, RFC 8707 section 2.2, RFC 8628 section 3.4).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct TokenRequest {
    pub grant_type: Option<String>,
    pub client_id: Option<String>,
    pub device_code: Option<String>,
    pub refresh_token: Option<String>,
    pub code: Option<String>,
    pub code_verifier: Option<String>,
    pub redirect_uri: Option<String>,
    pub resource: Option<String>,
}

/// The device grant's form value of grant_type.
pub const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// The organization a token acts in.
#[derive(Debug, Clone, Serialize)]
pub struct TokenOrganization {
    pub id: OrganizationId,
    pub slug: String,
    pub name: String,
}

/// An access token and its refresh token (RFC 6749 section 5.1), with the organization and
/// member they act as.
#[derive(Debug, Clone, Serialize)]
pub struct TokenGrant {
    pub access_token: String,
    pub token_type: &'static str,
    /// Seconds until the access token expires.
    pub expires_in: u64,
    pub refresh_token: String,
    /// The granted scopes, separated by spaces.
    pub scope: String,
    pub organization: TokenOrganization,
    pub member_id: MemberId,
    /// The sign-in the tokens belong to, as oauth_authorization.list names it.
    pub authorization_id: OAuthAuthorizationId,
}

/// The hash a user code is stored and looked up by: its letters and digits, upper-cased,
/// without separators. None when it cannot be a user code.
pub(crate) fn user_code_hash(code: &str) -> Option<Vec<u8>> {
    let code: String = code
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect();
    (code.len() == USER_CODE_LENGTH && code.bytes().all(|b| USER_CODE_ALPHABET.contains(&b)))
        .then(|| Sha256::digest(code.as_bytes()).to_vec())
}

/// A new user code, shown as ABCD-EFGH.
fn new_user_code() -> String {
    let mut bytes = [0u8; USER_CODE_LENGTH];
    getrandom::fill(&mut bytes).expect("the operating system provides randomness");
    let code: String = bytes
        .iter()
        .map(|b| char::from(USER_CODE_ALPHABET[usize::from(*b) % USER_CODE_ALPHABET.len()]))
        .collect();
    format!("{}-{}", &code[..4], &code[4..])
}

/// The scopes a CLI asks for: every scope when it names none.
pub(crate) fn requested_scopes(scope: Option<&str>) -> Result<Vec<String>, OAuthError> {
    let Some(scope) = scope.map(str::trim).filter(|scope| !scope.is_empty()) else {
        return Ok(SCOPES.iter().map(|scope| scope.name.to_owned()).collect());
    };
    let mut scopes = Vec::new();
    for name in scope.split_ascii_whitespace() {
        if credentials::scope(name).is_none() {
            return Err(OAuthError::new(
                "invalid_scope",
                format!("there is no scope {name:?}"),
            ));
        }
        scopes.push(name.to_owned());
    }
    scopes.sort();
    scopes.dedup();
    Ok(scopes)
}

impl Platform {
    /// Starts a device sign-in for the CLI from this address. `base` is the instance's address,
    /// which the device page is under.
    pub async fn start_device_sign_in(
        &self,
        client_id: Option<&str>,
        scope: Option<&str>,
        address: &str,
        base: &str,
    ) -> Result<DeviceAuthorization, OAuthError> {
        if client_id != Some(CLI_CLIENT_ID) {
            return Err(OAuthError::unknown_client());
        }
        let scopes = requested_scopes(scope)?;
        self.device_starts.check(address)?;
        self.device_starts.failed(address);
        let device_code = format!("{DEVICE_CODE_PREFIX}{}", credentials::random_secret());
        let user_code = new_user_code();
        let user_code_hash =
            user_code_hash(&user_code).ok_or_else(|| internal("a new user code is not one"))?;
        let created = self
            .db()
            .create_device_request(
                &NewDeviceRequest {
                    id: Uuid::now_v7(),
                    device_code_hash: &token_hash(&device_code),
                    user_code_hash: &user_code_hash,
                    client_id: CLI_CLIENT_ID,
                    scopes: &scopes,
                    requested_from: address,
                    interval_s: POLL_INTERVAL_S,
                    expires_at: OffsetDateTime::now_utc() + DEVICE_LIFETIME,
                },
                PENDING_PER_ADDRESS,
            )
            .await
            .map_err(internal)?;
        if !created {
            return Err(OAuthError {
                status: 429,
                retry_after: Some(60),
                ..OAuthError::new(
                    "slow_down",
                    "this address has too many sign-ins waiting; finish or let them expire first",
                )
            });
        }
        let base = base.trim_end_matches('/');
        Ok(DeviceAuthorization {
            device_code,
            verification_uri: format!("{base}{DEVICE_PATH}"),
            verification_uri_complete: format!("{base}{DEVICE_PATH}?code={user_code}"),
            user_code,
            expires_in: DEVICE_LIFETIME.whole_seconds().unsigned_abs(),
            interval: POLL_INTERVAL_S.unsigned_abs().into(),
        })
    }

    /// Answers the token endpoint: the device grant and the refresh grant. A request is always
    /// read first, so a valid device code or refresh token is never refused. A failed grant is
    /// counted against its address alone, never the client id, which every CLI shares, and an
    /// address past the limit has its further failures answered 429.
    pub async fn grant_token(
        &self,
        request: TokenRequest,
        address: &str,
    ) -> Result<TokenGrant, OAuthError> {
        let granted = match request.grant_type.as_deref() {
            Some(DEVICE_GRANT) => self.device_grant(&request).await,
            Some("authorization_code") => self.authorization_code_grant(&request).await,
            Some("refresh_token") => self.refresh_grant(&request).await,
            Some(other) => Err(OAuthError::new(
                "unsupported_grant_type",
                format!(
                    "this server gives tokens for the authorization code, device code and \
                     refresh token grants, not {other}"
                ),
            )),
            None => Err(OAuthError::new("invalid_request", "grant_type is missing")),
        };
        if granted.as_ref().is_err_and(|error| {
            matches!(
                error.error,
                "invalid_grant" | "invalid_client" | "invalid_request"
            )
        }) {
            self.token_failures.check(address)?;
            self.token_failures.failed(address);
        }
        granted
    }

    async fn device_grant(&self, request: &TokenRequest) -> Result<TokenGrant, OAuthError> {
        if request.client_id.as_deref() != Some(CLI_CLIENT_ID) {
            return Err(OAuthError::unknown_client());
        }
        let device_code = request
            .device_code
            .as_deref()
            .ok_or_else(|| OAuthError::new("invalid_request", "device_code is missing"))?;
        let hash = token_hash(device_code);
        let org_id = match self
            .db()
            .poll_device_request(&hash)
            .await
            .map_err(internal)?
        {
            DevicePoll::Approved { org_id } => org_id,
            DevicePoll::Pending => {
                return Err(OAuthError::new(
                    "authorization_pending",
                    "nobody has approved this sign-in yet",
                ));
            }
            DevicePoll::SlowDown => {
                return Err(OAuthError::new(
                    "slow_down",
                    "polled sooner than the interval; wait five seconds longer between polls",
                ));
            }
            DevicePoll::Denied => {
                return Err(OAuthError::new("access_denied", "the sign-in was denied"));
            }
            DevicePoll::Expired => {
                return Err(OAuthError::new(
                    "expired_token",
                    "the code expired before its token was given; sign in again",
                ));
            }
            DevicePoll::Consumed => {
                return Err(OAuthError::new(
                    "invalid_grant",
                    "this device code was already exchanged for a token",
                ));
            }
            DevicePoll::Unknown => {
                return Err(OAuthError::new(
                    "invalid_grant",
                    "this device code is not one this server gave",
                ));
            }
        };
        let mut tenant = self.tenant(org_id).await?;
        let approved = tenant
            .consume_device_request(&hash)
            .await
            .map_err(internal)?
            .ok_or_else(|| {
                OAuthError::new(
                    "invalid_grant",
                    "this device code was already exchanged for a token",
                )
            })?;
        let now = OffsetDateTime::now_utc();
        let family = OAuthAuthorizationId::new();
        let grant = self
            .give_tokens(
                &mut tenant,
                approved.member_id,
                &approved.client_id,
                family.uuid(),
                &[Audience::Api.as_str().to_owned()],
                &approved.scopes,
                now,
                now + FAMILY_LIFETIME,
            )
            .await?;
        tenant.commit().await.map_err(internal)?;
        Ok(grant)
    }

    async fn refresh_grant(&self, request: &TokenRequest) -> Result<TokenGrant, OAuthError> {
        let refresh_token = request
            .refresh_token
            .as_deref()
            .ok_or_else(|| OAuthError::new("invalid_request", "refresh_token is missing"))?;
        let invalid = || {
            OAuthError::new(
                "invalid_grant",
                "the refresh token is not valid: it expired, was revoked, or this sign-in \
                 ended; sign in again",
            )
        };
        if !refresh_token.starts_with(credentials::REFRESH_TOKEN_PREFIX) {
            return Err(invalid());
        }
        let org = credentials::token_organization(refresh_token).ok_or_else(invalid)?;
        let mut tenant = self.tenant(org.uuid()).await?;
        let refreshed = match tenant
            .refresh_oauth_token(&token_hash(refresh_token))
            .await
            .map_err(internal)?
        {
            Refresh::Rotated(refreshed) => refreshed,
            Refresh::Reused => {
                tenant.commit().await.map_err(internal)?;
                return Err(OAuthError::new(
                    "invalid_grant",
                    "this refresh token was used before, so every token of this sign-in is \
                     revoked now; sign in again",
                ));
            }
            Refresh::Invalid => return Err(invalid()),
        };
        if request.client_id.as_deref() != Some(refreshed.client_id.as_str()) {
            return Err(OAuthError::new(
                "invalid_grant",
                "the refresh token was given to another client",
            ));
        }
        let grant = self
            .give_tokens(
                &mut tenant,
                refreshed.member_id,
                &refreshed.client_id,
                refreshed.family_id,
                &refreshed.audiences,
                &refreshed.scopes,
                refreshed.signed_in_at,
                refreshed.family_expires_at,
            )
            .await?;
        tenant.commit().await.map_err(internal)?;
        if refreshed.client_id != CLI_CLIENT_ID {
            self.db()
                .oauth_client_used(&refreshed.client_id)
                .await
                .map_err(internal)?;
        }
        Ok(grant)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn give_tokens(
        &self,
        tenant: &mut gremlet_db::Tenant,
        member_id: Uuid,
        client_id: &str,
        family_id: Uuid,
        audiences: &[String],
        scopes: &[String],
        signed_in_at: OffsetDateTime,
        family_expires_at: OffsetDateTime,
    ) -> Result<TokenGrant, OAuthError> {
        let org_id = OrganizationId::from_uuid(tenant.org_id());
        let organization = tenant
            .organization()
            .await
            .map_err(internal)?
            .ok_or_else(|| internal("a token's organization is gone"))?;
        let access = credentials::new_bound_token(credentials::ACCESS_TOKEN_PREFIX, org_id);
        let refresh = credentials::new_bound_token(credentials::REFRESH_TOKEN_PREFIX, org_id);
        let now = OffsetDateTime::now_utc();
        let access_expires_at = (now + ACCESS_LIFETIME).min(family_expires_at);
        tenant
            .create_oauth_token(&NewOAuthToken {
                id: Uuid::now_v7(),
                member_id,
                client_id,
                family_id,
                access_hash: &access.hash,
                refresh_hash: &refresh.hash,
                audiences,
                scopes,
                signed_in_at,
                access_expires_at,
                refresh_expires_at: (now + REFRESH_LIFETIME).min(family_expires_at),
                family_expires_at,
            })
            .await
            .map_err(internal)?;
        Ok(TokenGrant {
            access_token: access.token,
            token_type: "Bearer",
            expires_in: (access_expires_at - now).whole_seconds().unsigned_abs(),
            refresh_token: refresh.token,
            scope: scopes.join(" "),
            organization: TokenOrganization {
                id: org_id,
                slug: organization.slug,
                name: organization.name,
            },
            member_id: MemberId::from_uuid(member_id),
            authorization_id: OAuthAuthorizationId::from_uuid(family_id),
        })
    }

    /// Deletes the personal access tokens and OAuth tokens of an organization that expired or
    /// were revoked more than seven days ago; until then the lists show them.
    pub async fn sweep_credentials(&self, org: OrganizationId) -> gremlet_core::Result<u64> {
        let mut tenant = self.tenant(org.uuid()).await?;
        let deleted = tenant.sweep_credentials().await.map_err(internal)?;
        tenant.commit().await.map_err(internal)?;
        Ok(deleted)
    }

    /// Revokes the sign-in an access or refresh token belongs to (RFC 7009). Says nothing about
    /// whether the token was known.
    pub async fn revoke_oauth_token(&self, token: &str) -> Result<(), OAuthError> {
        if !token.starts_with(credentials::ACCESS_TOKEN_PREFIX)
            && !token.starts_with(credentials::REFRESH_TOKEN_PREFIX)
        {
            return Ok(());
        }
        let Some(org) = credentials::token_organization(token) else {
            return Ok(());
        };
        let mut tenant = self.tenant(org.uuid()).await?;
        if let Some(family) = tenant
            .oauth_family_by_hash(&token_hash(token))
            .await
            .map_err(internal)?
        {
            tenant
                .revoke_oauth_family(family, None)
                .await
                .map_err(internal)?;
        }
        tenant.commit().await.map_err(internal)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_user_code_reads_back_whatever_its_case_and_separators() {
        let code = new_user_code();
        assert_eq!(code.len(), 9);
        let hash = user_code_hash(&code).unwrap();
        assert_eq!(
            user_code_hash(&code.to_lowercase().replace('-', " ")),
            Some(hash)
        );
        assert_eq!(user_code_hash("ABCD-EFG"), None);
        assert_eq!(user_code_hash("ABCD-EFG0"), None);
    }

    #[test]
    fn a_cli_that_names_no_scope_asks_for_every_scope() {
        assert_eq!(requested_scopes(None).unwrap().len(), SCOPES.len());
        assert_eq!(
            requested_scopes(Some("issues read issues")).unwrap(),
            vec!["issues".to_owned(), "read".to_owned()]
        );
        assert_eq!(
            requested_scopes(Some("read secrets.manage"))
                .unwrap_err()
                .error,
            "invalid_scope"
        );
    }
}
