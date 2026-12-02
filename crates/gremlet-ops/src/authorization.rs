//! The authorization server for MCP clients and the tools it opens (architecture section 9.4,
//! ADR-0041): OAuth 2.1's authorization code grant with PKCE, its metadata (RFC 8414, RFC 9728),
//! resource indicators (RFC 8707), issuer identification (RFC 9207), clients named by a Client
//! ID Metadata Document or registered dynamically (RFC 7591), and the remote MCP server's tool
//! list and calls.
//!
//! A client sends a person to /oauth/authorize. The platform checks the client and where it
//! sends the person back, stores the request, and shows the web app's consent page, where the
//! person approves it in one organization with the scopes they choose (`oauth_request.approve`,
//! session only). The client exchanges the one-minute code, with its PKCE verifier, for an
//! access token for /mcp and a refresh token, bound to that member and organization.

use std::sync::OnceLock;
use std::time::Duration as StdDuration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use gremlet_core::id::{AuthorizationRequestId, OAuthAuthorizationId};
use gremlet_core::model::Via;
use gremlet_core::{Error, Result};
use gremlet_db::{NewAuthorizationRequest, NewRegisteredClient, OAuthClientRow};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use time::{Duration, OffsetDateTime};
use url::Url;
use uuid::Uuid;

use crate::Platform;
use crate::auth::token_hash;
use crate::credentials::{self, AUTHORIZATION_CODE_PREFIX, Audience, Caller, SCOPES};
use crate::oauth::{CLI_CLIENT_ID, DEVICE_GRANT, FAMILY_LIFETIME, OAuthError, TokenGrant};
use crate::oauth::{TokenRequest, requested_scopes};
use crate::operation::Effect;
use crate::platform::internal;

/// Where the remote MCP server is served, under the instance's address.
pub const MCP_PATH: &str = "/mcp";

/// The web app's page where a person approves or denies an MCP client.
pub const CONSENT_PATH: &str = "/oauth/consent";

/// The protected resource metadata of /mcp (RFC 9728).
pub const PROTECTED_RESOURCE_PATH: &str = "/.well-known/oauth-protected-resource";

/// How long an authorization waits for the person.
const AUTHORIZATION_LIFETIME: Duration = Duration::minutes(10);
/// How long an approved authorization's code may be exchanged.
pub(crate) const CODE_LIFETIME: Duration = Duration::seconds(60);
/// How many authorizations one address may have waiting at once.
const PENDING_PER_ADDRESS: i64 = 20;
/// How many clients one address may register in an hour.
const REGISTRATIONS_PER_HOUR: i64 = 10;
/// How long a client's metadata document is kept before it is read again.
const METADATA_LIFETIME: Duration = Duration::days(1);
/// How long reading a client's metadata document may take.
pub(crate) const METADATA_TIMEOUT: StdDuration = StdDuration::from_secs(5);
/// How long an address whose document could not be used is not read again.
pub(crate) const FAILED_METADATA_LIFETIME: StdDuration = StdDuration::from_secs(60);
/// How many metadata documents one address may have the platform read in a minute.
pub(crate) const METADATA_FETCHES_PER_MINUTE: usize = 10;
/// What a person is shown whenever a client's metadata document could not be read or used,
/// whatever the reason, so the answer says nothing about what lies behind an address.
pub(crate) const UNREADABLE_DOCUMENT: &str =
    "the platform could not read a client metadata document it accepts at this client's address";
/// The longest name a client may give itself.
const MAX_CLIENT_NAME: usize = 100;

/// What /oauth/authorize is asked, as its query parameters (RFC 6749 section 4.1.1, RFC 7636,
/// RFC 8707).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct AuthorizeRequest {
    pub response_type: Option<String>,
    pub client_id: Option<String>,
    pub redirect_uri: Option<String>,
    pub code_challenge: Option<String>,
    pub code_challenge_method: Option<String>,
    pub scope: Option<String>,
    pub state: Option<String>,
    pub resource: Option<String>,
}

/// A client's registration request (RFC 7591 section 2), as far as the platform reads it.
#[derive(Debug, Clone, Deserialize)]
pub struct ClientRegistration {
    #[serde(default)]
    pub redirect_uris: Vec<String>,
    pub client_name: Option<String>,
    pub token_endpoint_auth_method: Option<String>,
    pub grant_types: Option<Vec<String>>,
    pub response_types: Option<Vec<String>>,
}

/// A registered client (RFC 7591 section 3.2.1).
#[derive(Debug, Clone, Serialize)]
pub struct RegisteredClient {
    pub client_id: String,
    pub client_id_issued_at: i64,
    pub client_name: String,
    pub redirect_uris: Vec<String>,
    pub token_endpoint_auth_method: &'static str,
    pub grant_types: [&'static str; 2],
    pub response_types: [&'static str; 1],
}

/// The address the instance's tokens for /mcp are for: its address and /mcp.
pub fn mcp_resource(base: &str) -> String {
    format!("{}{MCP_PATH}", base.trim_end_matches('/'))
}

/// The issuer that gave a code for this resource: the instance's address.
pub(crate) fn issuer_of(resource: &str) -> &str {
    resource.strip_suffix(MCP_PATH).unwrap_or(resource)
}

/// The protected resource metadata of /mcp (RFC 9728 section 2).
pub fn protected_resource_metadata(base: &str) -> Value {
    let base = base.trim_end_matches('/');
    json!({
        "resource": mcp_resource(base),
        "authorization_servers": [base],
        "scopes_supported": SCOPES.iter().map(|scope| scope.name).collect::<Vec<_>>(),
        "bearer_methods_supported": ["header"],
        "resource_name": "Gremlet",
    })
}

/// The authorization server metadata of the instance (RFC 8414 section 2).
pub fn authorization_server_metadata(base: &str) -> Value {
    let base = base.trim_end_matches('/');
    json!({
        "issuer": base,
        "authorization_endpoint": format!("{base}/oauth/authorize"),
        "token_endpoint": format!("{base}/oauth/token"),
        "registration_endpoint": format!("{base}/oauth/register"),
        "revocation_endpoint": format!("{base}/oauth/revoke"),
        "device_authorization_endpoint": format!("{base}/oauth/device_authorization"),
        "response_types_supported": ["code"],
        "response_modes_supported": ["query"],
        "grant_types_supported": ["authorization_code", "refresh_token", DEVICE_GRANT],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"],
        "revocation_endpoint_auth_methods_supported": ["none"],
        "scopes_supported": SCOPES.iter().map(|scope| scope.name).collect::<Vec<_>>(),
        "client_id_metadata_document_supported": true,
        "authorization_response_iss_parameter_supported": true,
    })
}

/// Whether a client may be sent back to this address: https, or http on the machine itself
/// (RFC 8252 section 7.3), with no fragment.
fn valid_redirect_uri(uri: &str) -> bool {
    let Ok(url) = Url::parse(uri) else {
        return false;
    };
    if url.fragment().is_some() || url.host_str().is_none_or(str::is_empty) {
        return false;
    }
    match url.scheme() {
        "https" => true,
        "http" => matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")),
        _ => false,
    }
}

/// The host of an address, in full, or the text itself when it is not an address.
pub(crate) fn host_of(address: &str) -> String {
    Url::parse(address)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_else(|| address.to_owned())
}

/// `redirect_uri` with these query parameters added: where a person goes back to the client.
pub(crate) fn back_to_client(redirect_uri: &str, pairs: &[(&str, Option<&str>)]) -> String {
    let Ok(mut url) = Url::parse(redirect_uri) else {
        return redirect_uri.to_owned();
    };
    {
        let mut query = url.query_pairs_mut();
        for (name, value) in pairs {
            if let Some(value) = value {
                query.append_pair(name, value);
            }
        }
    }
    url.into()
}

/// The consent page showing an error instead of a client, which it never sends anyone to.
fn consent_error(base: &str, error: &str, description: &str, pairs: &[(&str, &str)]) -> String {
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    query.append_pair("error", error);
    query.append_pair("error_description", description);
    for (name, value) in pairs {
        query.append_pair(name, value);
    }
    format!("{base}{CONSENT_PATH}?{}", query.finish())
}

/// Whether a PKCE code challenge is the 43 characters of an S256 challenge (RFC 7636 section
/// 4.2).
fn valid_challenge(challenge: &str) -> bool {
    challenge.len() == 43
        && challenge
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Whether a PKCE code verifier has the length and characters RFC 7636 section 4.1 allows.
fn valid_verifier(verifier: &str) -> bool {
    (43..=128).contains(&verifier.len())
        && verifier
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~'))
}

impl Platform {
    /// The client with this id, read from its metadata document when the id is an address, or
    /// from its registration. A refusal is a sentence for the person. A document is read at
    /// most [METADATA_FETCHES_PER_MINUTE] times a minute for one requesting `address`, and one
    /// that could not be used is not read again for [FAILED_METADATA_LIFETIME].
    async fn known_client(
        &self,
        client_id: &str,
        address: &str,
    ) -> std::result::Result<OAuthClientRow, String> {
        if client_id == CLI_CLIENT_ID {
            return Err("the Gremlet CLI signs in with a device code, not here".to_owned());
        }
        let stored = self
            .db()
            .oauth_client(client_id)
            .await
            .map_err(|_| "the platform could not read its clients; try again".to_owned())?;
        let document_url = Url::parse(client_id)
            .ok()
            .filter(|url| matches!(url.scheme(), "https" | "http"));
        let Some(document_url) = document_url else {
            return stored
                .filter(|row| row.kind == "registered")
                .ok_or_else(|| "no client is registered with this id".to_owned());
        };
        let fresh = OffsetDateTime::now_utc() - METADATA_LIFETIME;
        if let Some(row) = stored.filter(|row| {
            row.kind == "metadata_document" && row.fetched_at.is_some_and(|at| at > fresh)
        }) {
            return Ok(row);
        }
        let fetcher = self
            .client_documents()
            .ok_or_else(|| "this server cannot read client metadata documents".to_owned())?;
        if self.failed_documents.check(client_id).is_err()
            || self.metadata_fetches.check(address).is_err()
        {
            return Err(UNREADABLE_DOCUMENT.to_owned());
        }
        self.metadata_fetches.failed(address);
        let document = match fetcher.fetch(&document_url).await {
            Ok(document) => document,
            Err(error) => {
                tracing::info!(client_id, %error, "a client metadata document could not be used");
                self.failed_documents.failed(client_id);
                return Err(UNREADABLE_DOCUMENT.to_owned());
            }
        };
        if let Some(uri) = document
            .redirect_uris
            .iter()
            .find(|uri| !valid_redirect_uri(uri))
        {
            self.failed_documents.failed(client_id);
            return Err(format!(
                "the client's metadata document lists {uri}, which is neither https nor http on \
                 the machine itself"
            ));
        }
        let name = document
            .client_name
            .map(|name| clean_name(&name))
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| host_of(client_id));
        self.db()
            .keep_metadata_client(client_id, &name, &document.redirect_uris)
            .await
            .map_err(|_| "the platform could not keep the client; try again".to_owned())?;
        Ok(OAuthClientRow {
            client_id: client_id.to_owned(),
            kind: "metadata_document".to_owned(),
            name,
            redirect_uris: document.redirect_uris,
            fetched_at: Some(OffsetDateTime::now_utc()),
        })
    }

    /// Answers /oauth/authorize with where to send the person: the consent page for a request
    /// it stored; the consent page's error for a client or return address it cannot trust,
    /// which it never sends anyone to; or back to the client with an error (RFC 6749 section
    /// 4.1.2.1) that names the issuer (RFC 9207).
    pub async fn authorize(&self, request: AuthorizeRequest, address: &str, base: &str) -> String {
        let base = base.trim_end_matches('/');
        let client_id = request.client_id.as_deref().unwrap_or_default();
        let client = match self.known_client(client_id, address).await {
            Ok(client) => client,
            Err(reason) => {
                return consent_error(base, "unknown_client", &reason, &[("client", client_id)]);
            }
        };
        let redirect_uri = match request.redirect_uri.as_deref() {
            Some(uri) if client.redirect_uris.iter().any(|known| known == uri) => uri.to_owned(),
            None if client.redirect_uris.len() == 1 => client.redirect_uris[0].clone(),
            given => {
                return consent_error(
                    base,
                    "redirect_mismatch",
                    "the client asked to send you back to an address it did not register",
                    &[
                        ("client", client_id),
                        ("redirect_host", &host_of(given.unwrap_or_default())),
                    ],
                );
            }
        };
        let state = request.state.as_deref();
        let back = |error: &str, description: &str| {
            back_to_client(
                &redirect_uri,
                &[
                    ("error", Some(error)),
                    ("error_description", Some(description)),
                    ("state", state),
                    ("iss", Some(base)),
                ],
            )
        };
        if request.response_type.as_deref() != Some("code") {
            return back(
                "unsupported_response_type",
                "this server answers response_type code only",
            );
        }
        if request.code_challenge_method.as_deref() != Some("S256") {
            return back(
                "invalid_request",
                "PKCE is required: send code_challenge with code_challenge_method S256",
            );
        }
        let Some(code_challenge) = request
            .code_challenge
            .as_deref()
            .filter(|challenge| valid_challenge(challenge))
        else {
            return back(
                "invalid_request",
                "code_challenge must be the 43 characters of an S256 challenge",
            );
        };
        let resource = mcp_resource(base);
        if request
            .resource
            .as_deref()
            .is_some_and(|asked| asked.trim_end_matches('/') != resource)
        {
            return back(
                "invalid_target",
                &format!("this server gives tokens for {resource} only"),
            );
        }
        let scopes = match requested_scopes(request.scope.as_deref()) {
            Ok(scopes) => scopes,
            Err(error) => return back(error.error, &error.description),
        };
        let id = AuthorizationRequestId::new();
        let created = self
            .db()
            .create_authorization_request(
                &NewAuthorizationRequest {
                    id: id.uuid(),
                    client_id,
                    redirect_uri: &redirect_uri,
                    code_challenge,
                    client_state: state,
                    resource: &resource,
                    scopes: &scopes,
                    requested_from: address,
                    expires_at: OffsetDateTime::now_utc() + AUTHORIZATION_LIFETIME,
                },
                PENDING_PER_ADDRESS,
            )
            .await;
        match created {
            Ok(true) => format!("{base}{CONSENT_PATH}?request={id}"),
            Ok(false) => back(
                "temporarily_unavailable",
                "this address has too many authorizations waiting; finish or let them expire",
            ),
            Err(_) => back("server_error", "the platform could not store the request"),
        }
    }

    /// Registers a public client (RFC 7591), kept for clients without a metadata document.
    /// Nothing checks who made it, so the consent page names it as unverified, with the host
    /// it sends people back to.
    pub async fn register_client(
        &self,
        body: &[u8],
        address: &str,
    ) -> std::result::Result<RegisteredClient, OAuthError> {
        let metadata =
            |description: String| OAuthError::new("invalid_client_metadata", description);
        let registration: ClientRegistration = serde_json::from_slice(body).map_err(|error| {
            metadata(format!(
                "the registration is not one this server reads: {error}"
            ))
        })?;
        if registration
            .token_endpoint_auth_method
            .as_deref()
            .is_some_and(|method| method != "none")
        {
            return Err(metadata(
                "this server registers public clients only: token_endpoint_auth_method none"
                    .to_owned(),
            ));
        }
        if let Some(grant) = registration
            .grant_types
            .iter()
            .flatten()
            .find(|grant| !matches!(grant.as_str(), "authorization_code" | "refresh_token"))
        {
            return Err(metadata(format!(
                "a registered client uses the authorization_code and refresh_token grants, not \
                 {grant}"
            )));
        }
        if let Some(kind) = registration
            .response_types
            .iter()
            .flatten()
            .find(|kind| kind.as_str() != "code")
        {
            return Err(metadata(format!(
                "a registered client uses response_type code, not {kind}"
            )));
        }
        let redirect = |description: String| OAuthError::new("invalid_redirect_uri", description);
        if registration.redirect_uris.is_empty() {
            return Err(redirect(
                "redirect_uris must list at least one address".to_owned(),
            ));
        }
        if let Some(uri) = registration
            .redirect_uris
            .iter()
            .find(|uri| !valid_redirect_uri(uri))
        {
            return Err(redirect(format!(
                "{uri} is neither https nor http on the machine itself"
            )));
        }
        let client_name = registration
            .client_name
            .map(|name| clean_name(&name))
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| host_of(&registration.redirect_uris[0]));
        let client_id = format!("mcp_{}", Uuid::now_v7().simple());
        let registered = self
            .db()
            .register_client(
                &NewRegisteredClient {
                    id: Uuid::now_v7(),
                    client_id: &client_id,
                    name: &client_name,
                    redirect_uris: &registration.redirect_uris,
                    registered_from: address,
                },
                REGISTRATIONS_PER_HOUR,
            )
            .await
            .map_err(internal)?;
        if !registered {
            return Err(OAuthError {
                status: 429,
                retry_after: Some(3600),
                ..OAuthError::new(
                    "temporarily_unavailable",
                    "this address registered too many clients in the past hour",
                )
            });
        }
        Ok(RegisteredClient {
            client_id,
            client_id_issued_at: OffsetDateTime::now_utc().unix_timestamp(),
            client_name,
            redirect_uris: registration.redirect_uris,
            token_endpoint_auth_method: "none",
            grant_types: ["authorization_code", "refresh_token"],
            response_types: ["code"],
        })
    }

    /// The authorization code grant (RFC 6749 section 4.1.3, RFC 7636 section 4.6): a code a
    /// person approved, exchanged once with its PKCE verifier for tokens for /mcp. A code
    /// presented again by its client, with its verifier, ends the sign-in it started; one
    /// presented by anyone else is only refused.
    pub(crate) async fn authorization_code_grant(
        &self,
        request: &TokenRequest,
    ) -> std::result::Result<TokenGrant, OAuthError> {
        let missing =
            |field: &str| OAuthError::new("invalid_request", format!("{field} is missing"));
        let client_id = request
            .client_id
            .as_deref()
            .ok_or_else(|| missing("client_id"))?;
        let code = request.code.as_deref().ok_or_else(|| missing("code"))?;
        let verifier = request
            .code_verifier
            .as_deref()
            .ok_or_else(|| missing("code_verifier"))?;
        let redirect_uri = request
            .redirect_uri
            .as_deref()
            .ok_or_else(|| missing("redirect_uri"))?;
        if !valid_verifier(verifier) {
            return Err(OAuthError::new(
                "invalid_request",
                "code_verifier must be 43 to 128 unreserved characters",
            ));
        }
        let invalid = |description: &str| OAuthError::new("invalid_grant", description);
        let unknown = || invalid("this code is not one this server gave");
        if !code.starts_with(AUTHORIZATION_CODE_PREFIX) {
            return Err(unknown());
        }
        let row = self
            .db()
            .authorization_code(&token_hash(code))
            .await
            .map_err(internal)?
            .ok_or_else(unknown)?;
        let org_id = row.org_id.ok_or_else(unknown)?;
        if row.client_id != client_id {
            return Err(invalid("this code was given to another client"));
        }
        if row.redirect_uri != redirect_uri {
            return Err(invalid(
                "redirect_uri is not the one the authorization sent the person back to",
            ));
        }
        if URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())) != row.code_challenge {
            return Err(invalid(
                "code_verifier does not match the code challenge the authorization started with",
            ));
        }
        let mut tenant = self.tenant(org_id).await?;
        if row.state == "consumed" {
            if let Some(family) = row.family_id {
                tenant
                    .revoke_oauth_family(family, None)
                    .await
                    .map_err(internal)?;
            }
            tenant.commit().await.map_err(internal)?;
            return Err(invalid(
                "this code was exchanged before, so the sign-in it started is revoked now; \
                 authorize again",
            ));
        }
        let expired = || invalid("this code expired; authorize again");
        if row.state != "approved" || row.expired {
            return Err(expired());
        }
        if request
            .resource
            .as_deref()
            .is_some_and(|resource| resource.trim_end_matches('/') != row.resource)
        {
            return Err(OAuthError::new(
                "invalid_target",
                format!("this code gives tokens for {} only", row.resource),
            ));
        }
        let family = OAuthAuthorizationId::new();
        let approved = tenant
            .consume_authorization_code(row.id, family.uuid())
            .await
            .map_err(internal)?
            .ok_or_else(expired)?;
        let now = OffsetDateTime::now_utc();
        let grant = self
            .give_tokens(
                &mut tenant,
                approved.member_id,
                client_id,
                family.uuid(),
                &[Audience::Mcp.as_str().to_owned()],
                &approved.scopes,
                now,
                now + FAMILY_LIFETIME,
            )
            .await?;
        tenant.commit().await.map_err(internal)?;
        self.db()
            .oauth_client_used(client_id)
            .await
            .map_err(internal)?;
        Ok(grant)
    }

    /// The tools of the remote MCP server this caller sees: the operations served on it that
    /// the credential may call and the member's role may use (section 9.4).
    pub fn remote_tools(&self, caller: &Caller) -> Vec<Value> {
        static TOOLS: OnceLock<Vec<Value>> = OnceLock::new();
        let tools = TOOLS.get_or_init(|| {
            match crate::schema::tools(self.registry())
                .get_mut("tools")
                .map(Value::take)
            {
                Some(Value::Array(tools)) => tools,
                _ => Vec::new(),
            }
        });
        let role = caller.principal.role();
        tools
            .iter()
            .filter(|tool| {
                let Some(def) = tool["_meta"]["gremlet/operation"]
                    .as_str()
                    .and_then(|name| self.registry().definition(name))
                else {
                    return false;
                };
                def.exposure.mcp_remote
                    && caller.grant.allows(&def).is_ok()
                    && (def.effect == Effect::Read
                        || credentials::scope(credentials::required_scope(&def))
                            .is_none_or(|scope| scope.allowed_by_role(role)))
            })
            .cloned()
            .collect()
    }

    /// Calls a tool of the remote MCP server as the caller.
    pub async fn call_remote_tool(
        &self,
        caller: &Caller,
        tool: &str,
        input: Value,
    ) -> Result<Value> {
        let def = self
            .registry()
            .definitions()
            .find(|def| def.exposure.mcp_remote && def.tool_name() == tool)
            .ok_or_else(|| Error::not_found(format!("there is no tool {tool}")))?;
        self.call_as(caller, Via::McpRemote, def.name, input).await
    }
}

/// A client's name as the consent page may show it: no control characters, at most 100
/// characters, trimmed.
fn clean_name(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_control())
        .take(MAX_CLIENT_NAME)
        .collect::<String>()
        .trim()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_client_is_sent_back_only_over_https_or_to_its_own_machine() {
        assert!(valid_redirect_uri("https://client.example/callback"));
        assert!(valid_redirect_uri("http://127.0.0.1:33418/callback"));
        assert!(valid_redirect_uri("http://localhost:8080/cb"));
        assert!(!valid_redirect_uri("http://client.example/callback"));
        assert!(!valid_redirect_uri("https://client.example/cb#fragment"));
        assert!(!valid_redirect_uri("javascript:alert(1)"));
        assert!(!valid_redirect_uri("not an address"));
    }

    #[test]
    fn a_verifier_matches_the_challenge_rfc_7636_gives() {
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert!(valid_verifier(verifier));
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        assert_eq!(challenge, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        assert!(valid_challenge(&challenge));
        assert!(!valid_challenge("short"));
    }

    #[test]
    fn the_metadata_names_the_issuer_and_the_resource() {
        let resource = protected_resource_metadata("https://gremlet.example/");
        assert_eq!(resource["resource"], "https://gremlet.example/mcp");
        assert_eq!(
            resource["authorization_servers"][0],
            "https://gremlet.example"
        );
        let server = authorization_server_metadata("https://gremlet.example");
        assert_eq!(server["issuer"], "https://gremlet.example");
        assert_eq!(server["code_challenge_methods_supported"][0], "S256");
        assert_eq!(
            issuer_of("https://gremlet.example/mcp"),
            "https://gremlet.example"
        );
        assert_eq!(
            back_to_client(
                "https://client.example/cb?x=1",
                &[
                    ("code", Some("c d")),
                    ("state", None),
                    ("iss", Some("https://g"))
                ]
            ),
            "https://client.example/cb?x=1&code=c+d&iss=https%3A%2F%2Fg"
        );
    }
}
