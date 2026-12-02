//! Device sign-in, consent, and connected apps (architecture sections 9.4 and 10.1, ADR-0041):
//! the device page a person approves the CLI from, the consent page a person approves an MCP
//! client from, and the list of the member's CLI sign-ins and connected apps, each of which they
//! can revoke.

use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use gremlet_core::id::{AuthorizationRequestId, OAuthAuthorizationId, OrganizationId};
use gremlet_core::model::Role;
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::{AuthorizationRequestRow, DeviceRequestRow, OAuthAuthorizationRow};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::worker::{MEMBERS_ONLY, limit};
use crate::auth::token_hash;
use crate::authorization::{CODE_LIFETIME, back_to_client, host_of, issuer_of};
use crate::credentials::{self, AUTHORIZATION_CODE_PREFIX, Audience, SCOPES, Throttle};
use crate::oauth::{CLI_CLIENT_ID, CLI_CLIENT_NAME, user_code_hash};
use crate::operation::{
    Capability, Change, ChangeKind, Cx, Decision, Effect, HttpBinding, Operation, OperationDef,
};
use crate::platform::internal;

/// Wrong user codes a member may type in ten minutes before the device page refuses more.
const DEVICE_LOOKUP_FAILURES: usize = 5;

/// The count of wrong user codes per member.
pub(crate) fn device_lookups() -> Throttle {
    Throttle::new(
        DEVICE_LOOKUP_FAILURES,
        Duration::from_secs(600),
        "too many codes that match no sign-in; try again later",
    )
}

/// How a client is known to the platform.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OAuthClientKind {
    /// Built into the platform, such as the CLI.
    Builtin,
    /// Known from a metadata document at the address its identifier names.
    MetadataDocument,
    /// Registered by the client itself; nothing checked who made it.
    Registered,
}

/// The client a sign-in is for.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct OAuthClient {
    /// The client's identifier, such as gremlet-cli.
    pub id: String,
    /// What to call it.
    pub name: String,
    /// How the platform knows it.
    pub kind: OAuthClientKind,
    /// The host of its identifier or of its return address, in full. Null for a built-in
    /// client.
    pub host: Option<String>,
}

impl OAuthClient {
    /// A client as the instance keeps it: named by its metadata document, whose address's host
    /// it shows, or registered, whose return address's host it shows. A client the instance
    /// no longer keeps is shown as registered under its id.
    fn known(
        client_id: &str,
        kind: Option<&str>,
        name: Option<String>,
        redirect_uri: Option<&str>,
    ) -> Self {
        if client_id == CLI_CLIENT_ID {
            return Self::of(client_id);
        }
        let (kind, host) = match kind {
            Some("metadata_document") => (OAuthClientKind::MetadataDocument, host_of(client_id)),
            _ => (
                OAuthClientKind::Registered,
                redirect_uri.map_or_else(|| host_of(client_id), host_of),
            ),
        };
        Self {
            id: client_id.to_owned(),
            name: name.unwrap_or_else(|| client_id.to_owned()),
            kind,
            host: Some(host),
        }
    }

    fn of(client_id: &str) -> Self {
        Self {
            id: client_id.to_owned(),
            name: if client_id == CLI_CLIENT_ID {
                CLI_CLIENT_NAME.to_owned()
            } else {
                client_id.to_owned()
            },
            kind: OAuthClientKind::Builtin,
            host: None,
        }
    }
}

/// The organization a sign-in would act in, and your role there.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SignInOrganization {
    /// The organization the call is made in.
    pub id: OrganizationId,
    /// Its display name.
    pub name: String,
    /// Your role in it, which bounds the scopes you may grant.
    pub role: Role,
}

/// A scope a sign-in asks for or may get.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SignInScope {
    /// The scope, such as read or teams.manage.
    pub name: &'static str,
    /// One line on what it lets the client call.
    pub description: &'static str,
    /// Whether the client asked for it.
    pub requested: bool,
    /// Whether your role in this organization holds it, so you may grant it.
    pub allowed_by_role: bool,
    /// Whether it changes what teams may do or where they run, so granting it deserves a
    /// second look.
    pub elevated: bool,
}

/// A CLI sign-in that waits for a person.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct DeviceRequest {
    /// The client that asks.
    pub client: OAuthClient,
    /// When it asked.
    pub requested_at: Timestamp,
    /// The address it asked from, to compare with the machine in front of you.
    pub requested_from: String,
    /// When the code stops working.
    pub expires_at: Timestamp,
    /// The organization approving it would act in: the one the call is made in. To approve in
    /// another, call again with that organization; GET /v1/session lists yours.
    pub organization: SignInOrganization,
    /// Every scope, each marked whether the client asked for it and whether your role here
    /// holds it.
    pub scopes: Vec<SignInScope>,
}

/// The code the CLI shows.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeviceRequestLookupInput {
    /// The code, such as ABCD-EFGH. Case and separators do not matter.
    pub user_code: String,
}

/// The pending sign-in with this user code, or a refusal that counts against the member.
async fn pending(cx: &mut Cx, user_code: &str) -> Result<DeviceRequestRow> {
    let lookups = cx.device_lookups();
    let member = cx.principal().member_id().to_string();
    lookups.check(&member)?;
    let found = match user_code_hash(user_code) {
        Some(hash) => cx
            .tenant()
            .pending_device_request(&hash)
            .await
            .map_err(internal)?,
        None => None,
    };
    found.ok_or_else(|| {
        lookups.failed(&member);
        Error::not_found(
            "no sign-in waits with this code: check it against the terminal; a code works for \
             ten minutes and once",
        )
    })
}

pub struct DeviceRequestLookup;

impl Operation for DeviceRequestLookup {
    type Input = DeviceRequestLookupInput;
    type Output = DeviceRequest;

    const DEF: OperationDef = OperationDef {
        name: "device_request.lookup",
        summary: "Look up a CLI sign-in by its code",
        description: "Shows the CLI sign-in waiting with the code the CLI printed: the client, \
            when and from which address it asked, the organization approving it would act in, \
            and each scope with whether it was asked for and whether your role holds it. Five \
            codes that match nothing in ten minutes stop further lookups for a while. Only a \
            signed-in session can call it.",
        http: HttpBinding::post("/v1/device-requests/lookup"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: MEMBERS_ONLY,
        example: r#"{"user_code": "ABCD-EFGH"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let row = pending(cx, &input.user_code).await?;
        let organization = signing_in_to(cx).await?;
        Ok(DeviceRequest {
            client: OAuthClient::of(&row.client_id),
            requested_at: row.created_at.into(),
            requested_from: row.requested_from,
            expires_at: row.expires_at.into(),
            scopes: sign_in_scopes(&row.scopes, organization.role),
            organization,
        })
    }
}

/// The organization the call is made in, which a sign-in approved by it acts in.
async fn signing_in_to(cx: &mut Cx) -> Result<SignInOrganization> {
    let organization = cx
        .tenant()
        .organization()
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::internal("the organization is gone"))?;
    Ok(SignInOrganization {
        id: cx.principal().org_id(),
        name: organization.name,
        role: cx.principal().role(),
    })
}

/// Every scope, each marked whether the client asked for it and whether the role holds it.
fn sign_in_scopes(requested: &[String], role: Role) -> Vec<SignInScope> {
    SCOPES
        .iter()
        .map(|scope| SignInScope {
            name: scope.name,
            description: scope.description,
            requested: requested.iter().any(|name| name == scope.name),
            allowed_by_role: scope.allowed_by_role(role),
            elevated: scope.elevated,
        })
        .collect()
}

/// The sign-in to approve and what it may do.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeviceRequestApproveInput {
    /// The code the CLI printed.
    pub user_code: String,
    /// The organization device_request.lookup showed. It must be the one the call is made in,
    /// so a sign-in is never approved into an organization the page did not show.
    pub organization_id: OrganizationId,
    /// The scopes to grant, at least one, each one the client asked for and your role in this
    /// organization holds. Only the scopes listed are granted, so an elevated scope is granted
    /// only when it is listed here.
    pub scopes: Vec<String>,
}

/// A decided CLI sign-in.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct DeviceRequestDecided {
    /// The client.
    pub client: OAuthClient,
    /// approved or denied.
    pub decision: DeviceDecision,
    /// The scopes granted; empty when denied.
    pub scopes: Vec<String>,
}

/// How a person decided a sign-in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeviceDecision {
    Approved,
    Denied,
}

/// The scopes a person grants a client: each one the client asked for and the person's role
/// holds, exactly as listed, so nothing is granted by default.
pub(crate) fn granted(
    role: Role,
    requested: &[String],
    mut scopes: Vec<String>,
) -> Result<Vec<String>> {
    scopes.sort();
    scopes.dedup();
    if scopes.is_empty() {
        return Err(Error::invalid_input("scopes must name at least one scope"));
    }
    for name in &scopes {
        let Some(scope) = credentials::scope(name) else {
            return Err(Error::invalid_input(format!(
                "there is no scope {name:?}; the lookup lists them"
            )));
        };
        if !requested.contains(name) {
            return Err(Error::invalid_input(format!(
                "the client did not ask for the scope {name}, so it cannot be granted"
            )));
        }
        if !scope.allowed_by_role(role) {
            return Err(Error::forbidden(format!(
                "your role does not hold the scope {name}, so you cannot grant it"
            )));
        }
    }
    Ok(scopes)
}

fn gone() -> Error {
    Error::conflict("the sign-in was decided or expired in the meantime; start it again in the CLI")
}

pub struct DeviceRequestApprove;

impl Operation for DeviceRequestApprove {
    type Input = DeviceRequestApproveInput;
    type Output = DeviceRequestDecided;

    const DEF: OperationDef = OperationDef {
        name: "device_request.approve",
        summary: "Approve a CLI sign-in",
        description: "Approves the CLI sign-in waiting with this code: the CLI gets a token that \
            acts as you in the current organization, within the scopes you grant and never \
            beyond your role at the time of each call, until you revoke it with \
            oauth_authorization.revoke or ninety days pass. Approve only a code you started \
            yourself on a machine in front of you. Only a signed-in session can call it.",
        http: HttpBinding::post("/v1/device-requests/approve"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"user_code": "HJKM-NPQR", "organization_id": "org_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "scopes": ["read", "issues"]}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        if input.organization_id != cx.principal().org_id() {
            return Err(Error::conflict(
                "the sign-in was shown for another organization: look the code up again in the \
                 organization to approve it in",
            ));
        }
        let row = pending(cx, &input.user_code).await?;
        let scopes = granted(cx.principal().role(), &row.scopes, input.scopes)?;
        let principal = cx.principal().clone();
        let user_id = user_of(&principal)
            .ok_or_else(|| Error::forbidden("only a person approves a sign-in"))?;
        if !cx
            .tenant()
            .approve_device_request(
                row.id,
                user_id.uuid(),
                principal.member_id().uuid(),
                &scopes,
            )
            .await
            .map_err(internal)?
        {
            return Err(gone());
        }
        let decided = DeviceRequestDecided {
            client: OAuthClient::of(&row.client_id),
            decision: DeviceDecision::Approved,
            scopes,
        };
        cx.changed(
            Change::new(
                "device_request",
                row.id,
                ChangeKind::Updated,
                format!("{} sign-in approved", decided.client.name),
                &decided,
            )?
            .for_member(principal.member_id()),
        );
        Ok(decided)
    }
}

fn user_of(principal: &gremlet_core::principal::Principal) -> Option<gremlet_core::id::UserId> {
    match principal {
        gremlet_core::principal::Principal::Member { user_id, .. } => Some(*user_id),
        gremlet_core::principal::Principal::Team(_) => None,
    }
}

pub struct DeviceRequestDeny;

impl Operation for DeviceRequestDeny {
    type Input = DeviceRequestLookupInput;
    type Output = DeviceRequestDecided;

    const DEF: OperationDef = OperationDef {
        name: "device_request.deny",
        summary: "Deny a CLI sign-in",
        description: "Denies the CLI sign-in waiting with this code: the CLI is told it was \
            denied and gets no token. Deny a code you did not start yourself. Only a signed-in \
            session can call it.",
        http: HttpBinding::post("/v1/device-requests/deny"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"user_code": "STUV-WXYZ"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let row = pending(cx, &input.user_code).await?;
        let principal = cx.principal().clone();
        if user_of(&principal).is_none() {
            return Err(Error::forbidden("only a person denies a sign-in"));
        }
        if !cx
            .tenant()
            .deny_device_request(row.id)
            .await
            .map_err(internal)?
        {
            return Err(gone());
        }
        let decided = DeviceRequestDecided {
            client: OAuthClient::of(&row.client_id),
            decision: DeviceDecision::Denied,
            scopes: Vec::new(),
        };
        cx.changed(
            Change::new(
                "device_request",
                row.id,
                ChangeKind::Updated,
                format!("{} sign-in denied", decided.client.name),
                &decided,
            )?
            .for_member(principal.member_id()),
        );
        Ok(decided)
    }
}

/// An MCP client's request for access that waits for your consent.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct OAuthRequest {
    /// The request's identifier, from the consent page's address.
    pub id: AuthorizationRequestId,
    /// The client that asks. A registered one was not checked by anyone: show its return
    /// address's host with it.
    pub client: OAuthClient,
    /// Where you are sent back once you decide, in full; the code goes to this address.
    pub redirect_uri: String,
    /// The server its tokens are for: this instance's MCP server.
    pub resource: String,
    /// When it asked.
    pub requested_at: Timestamp,
    /// The address it asked from.
    pub requested_from: String,
    /// When the request stops waiting.
    pub expires_at: Timestamp,
    /// The organization approving it would act in: the one the call is made in. To approve in
    /// another, call again with that organization; GET /v1/session lists yours.
    pub organization: SignInOrganization,
    /// Every scope, each marked whether the client asked for it and whether your role here
    /// holds it. Only a scope the client asked for can be granted.
    pub scopes: Vec<SignInScope>,
}

/// The request the consent page shows.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OAuthRequestGetInput {
    /// The request's identifier.
    pub id: AuthorizationRequestId,
}

/// The pending request with this id.
async fn pending_request(
    cx: &mut Cx,
    id: AuthorizationRequestId,
) -> Result<AuthorizationRequestRow> {
    cx.tenant()
        .pending_authorization_request(id.uuid())
        .await
        .map_err(internal)?
        .ok_or_else(|| {
            Error::not_found(
                "no authorization waits with this id: it was decided or it expired; start it \
                 again from the client",
            )
        })
}

/// The client of a request as the instance keeps it.
async fn requesting_client(cx: &mut Cx, row: &AuthorizationRequestRow) -> Result<OAuthClient> {
    let client = cx
        .tenant()
        .oauth_client(&row.client_id)
        .await
        .map_err(internal)?;
    Ok(OAuthClient::known(
        &row.client_id,
        client.as_ref().map(|client| client.kind.as_str()),
        client.as_ref().map(|client| client.name.clone()),
        Some(&row.redirect_uri),
    ))
}

pub struct OAuthRequestGet;

impl Operation for OAuthRequestGet {
    type Input = OAuthRequestGetInput;
    type Output = OAuthRequest;

    const DEF: OperationDef = OperationDef {
        name: "oauth_request.get",
        summary: "Show an MCP client's request for access",
        description: "Shows the request an MCP client made for access to this instance's MCP \
            server, for the consent page: the client and how the platform knows it, where you \
            are sent back, when and from which address it asked, the organization approving it \
            would act in, and each scope with whether it was asked for and whether your role \
            holds it. Only a signed-in session can call it.",
        http: HttpBinding::get("/v1/oauth-requests/{id}"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: MEMBERS_ONLY,
        example: r#"{"id": "oar_019ad6a0c3e47b2a9f1d5e8c4b7a6d31"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let row = pending_request(cx, input.id).await?;
        let client = requesting_client(cx, &row).await?;
        let organization = signing_in_to(cx).await?;
        Ok(OAuthRequest {
            id: input.id,
            client,
            scopes: sign_in_scopes(&row.scopes, organization.role),
            organization,
            redirect_uri: row.redirect_uri,
            resource: row.resource,
            requested_at: row.created_at.into(),
            requested_from: row.requested_from,
            expires_at: row.expires_at.into(),
        })
    }
}

/// The request to approve and what its tokens may do.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OAuthRequestApproveInput {
    /// The request's identifier.
    pub id: AuthorizationRequestId,
    /// The organization oauth_request.get showed. It must be the one the call is made in, so
    /// access is never given in an organization the page did not show.
    pub organization_id: OrganizationId,
    /// The scopes to grant, at least one, each one the client asked for and your role in this
    /// organization holds. Only the scopes listed are granted, so an elevated scope is granted
    /// only when it is listed here.
    pub scopes: Vec<String>,
}

/// A decided request, and where to send the person.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct OAuthRequestDecided {
    /// The client.
    pub client: OAuthClient,
    /// approved or denied.
    pub decision: DeviceDecision,
    /// The scopes granted; empty when denied.
    pub scopes: Vec<String>,
    /// Where to send the person now: the client's return address with the one-minute code, or
    /// with access_denied. Follow it at once and keep it nowhere.
    pub redirect_to: String,
}

impl OAuthRequestDecided {
    /// What the change feed and the audit log record: everything but the return address,
    /// which holds the code.
    fn recorded(&self) -> serde_json::Value {
        serde_json::json!({
            "client": self.client,
            "decision": self.decision,
            "scopes": self.scopes,
        })
    }
}

pub struct OAuthRequestApprove;

impl Operation for OAuthRequestApprove {
    type Input = OAuthRequestApproveInput;
    type Output = OAuthRequestDecided;

    const DEF: OperationDef = OperationDef {
        name: "oauth_request.approve",
        summary: "Approve an MCP client's request for access",
        description: "Approves an MCP client's request: the client gets a one-minute code for a \
            token that acts as you in the current organization on this instance's MCP server, \
            within the scopes you grant and never beyond your role at the time of each call, \
            until you revoke it with oauth_authorization.revoke or ninety days pass. Send the \
            person to redirect_to at once. Only a signed-in session can call it.",
        http: HttpBinding::post("/v1/oauth-requests/approve"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"id": "oar_019ad6a0c3e47b2a9f1d5e8c4b7a6d32", "organization_id": "org_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "scopes": ["read"]}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        if input.organization_id != cx.principal().org_id() {
            return Err(Error::conflict(
                "the request was shown for another organization: show it again in the \
                 organization to approve it in",
            ));
        }
        let row = pending_request(cx, input.id).await?;
        let scopes = granted(cx.principal().role(), &row.scopes, input.scopes)?;
        let principal = cx.principal().clone();
        if user_of(&principal).is_none() {
            return Err(Error::forbidden("only a person approves access"));
        }
        let code = format!(
            "{AUTHORIZATION_CODE_PREFIX}{}",
            credentials::random_secret()
        );
        if !cx
            .tenant()
            .approve_authorization_request(
                row.id,
                principal.member_id().uuid(),
                &scopes,
                &token_hash(&code),
                time::OffsetDateTime::now_utc() + CODE_LIFETIME,
            )
            .await
            .map_err(internal)?
        {
            return Err(Error::conflict(
                "the request was decided or expired in the meantime; start it again from the \
                 client",
            ));
        }
        let client = requesting_client(cx, &row).await?;
        let decided = OAuthRequestDecided {
            redirect_to: back_to_client(
                &row.redirect_uri,
                &[
                    ("code", Some(&code)),
                    ("state", row.client_state.as_deref()),
                    ("iss", Some(issuer_of(&row.resource))),
                ],
            ),
            client,
            decision: DeviceDecision::Approved,
            scopes,
        };
        cx.changed(
            Change::new(
                "authorization_request",
                row.id,
                ChangeKind::Updated,
                format!("{} given access", decided.client.name),
                &decided.recorded(),
            )?
            .for_member(principal.member_id()),
        );
        Ok(decided)
    }
}

pub struct OAuthRequestDeny;

impl Operation for OAuthRequestDeny {
    type Input = OAuthRequestGetInput;
    type Output = OAuthRequestDecided;

    const DEF: OperationDef = OperationDef {
        name: "oauth_request.deny",
        summary: "Deny an MCP client's request for access",
        description: "Denies an MCP client's request: the client gets no code, and redirect_to \
            sends the person back to it with access_denied. Only a signed-in session can call \
            it.",
        http: HttpBinding::post("/v1/oauth-requests/deny"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"id": "oar_019ad6a0c3e47b2a9f1d5e8c4b7a6d33"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let row = pending_request(cx, input.id).await?;
        let principal = cx.principal().clone();
        if user_of(&principal).is_none() {
            return Err(Error::forbidden("only a person denies access"));
        }
        if !cx
            .tenant()
            .deny_authorization_request(row.id)
            .await
            .map_err(internal)?
        {
            return Err(Error::conflict(
                "the request was decided or expired in the meantime; start it again from the \
                 client",
            ));
        }
        let client = requesting_client(cx, &row).await?;
        let decided = OAuthRequestDecided {
            redirect_to: back_to_client(
                &row.redirect_uri,
                &[
                    ("error", Some("access_denied")),
                    ("error_description", Some("the person denied access")),
                    ("state", row.client_state.as_deref()),
                    ("iss", Some(issuer_of(&row.resource))),
                ],
            ),
            client,
            decision: DeviceDecision::Denied,
            scopes: Vec::new(),
        };
        cx.changed(
            Change::new(
                "authorization_request",
                row.id,
                ChangeKind::Updated,
                format!("{} denied access", decided.client.name),
                &decided.recorded(),
            )?
            .for_member(principal.member_id()),
        );
        Ok(decided)
    }
}

/// A connected app or CLI sign-in of yours.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct OAuthAuthorization {
    /// The sign-in's identifier. Not a token.
    pub id: OAuthAuthorizationId,
    /// The client it was given to.
    pub client: OAuthClient,
    /// Where its tokens may be used.
    pub audiences: Vec<Audience>,
    /// What its tokens may call, within what your role allows.
    pub scopes: Vec<String>,
    /// When you approved it.
    pub signed_in_at: Timestamp,
    /// When its tokens were last used, to the minute.
    pub last_used_at: Option<Timestamp>,
    /// When it ends and the client signs in again, unless you revoke it first.
    pub expires_at: Timestamp,
}

impl OAuthAuthorization {
    fn from_row(row: OAuthAuthorizationRow) -> Result<Self> {
        Ok(Self {
            id: OAuthAuthorizationId::from_uuid(row.family_id),
            client: OAuthClient::known(
                &row.client_id,
                row.client_kind.as_deref(),
                row.client_name,
                row.client_redirect_uri.as_deref(),
            ),
            audiences: credentials::audiences(&row.audiences)?,
            scopes: row.scopes,
            signed_in_at: row.signed_in_at.into(),
            last_used_at: row.last_used_at.map(Into::into),
            expires_at: row.family_expires_at.into(),
        })
    }
}

/// Which of your sign-ins to list.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OAuthAuthorizationListInput {
    /// How many to return, 1 to 200. Defaults to 50.
    #[schemars(range(min = 1, max = 200))]
    pub limit: Option<u32>,
    /// The next_cursor of the previous page.
    pub cursor: Option<String>,
}

/// One page of connected apps and CLI sign-ins, newest first.
#[derive(Debug, Serialize, JsonSchema)]
pub struct OAuthAuthorizationPage {
    /// The sign-ins on this page.
    pub items: Vec<OAuthAuthorization>,
    /// Pass as cursor to get the next page. Null on the last page.
    pub next_cursor: Option<String>,
}

pub struct OAuthAuthorizationList;

impl Operation for OAuthAuthorizationList {
    type Input = OAuthAuthorizationListInput;
    type Output = OAuthAuthorizationPage;

    const DEF: OperationDef = OperationDef {
        name: "oauth_authorization.list",
        summary: "List your connected apps and CLI sign-ins",
        description: "Lists the clients you signed in to in the current organization that can \
            still act as you, such as the CLI, newest first: the client and how the platform \
            knows it, the scopes you granted, when you signed in and when it was last used. \
            Revoked and ended ones are not listed. Pages with next_cursor.",
        http: HttpBinding::get("/v1/oauth-authorizations"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: MEMBERS_ONLY,
        example: r#"{"limit": 20}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let limit = limit(input.limit)?;
        let before = input
            .cursor
            .as_deref()
            .map(|cursor| {
                URL_SAFE_NO_PAD
                    .decode(cursor)
                    .ok()
                    .and_then(|bytes| String::from_utf8(bytes).ok())
                    .and_then(|text| text.parse::<OAuthAuthorizationId>().ok())
                    .ok_or_else(|| Error::invalid_input("cursor is not one this API returned"))
            })
            .transpose()?;
        let member_id = cx.principal().member_id();
        let mut rows = cx
            .tenant()
            .list_oauth_authorizations(
                member_id.uuid(),
                before.map(OAuthAuthorizationId::uuid),
                i64::from(limit) + 1,
            )
            .await
            .map_err(internal)?;
        let more = rows.len() > limit as usize;
        rows.truncate(limit as usize);
        let next_cursor = rows.last().filter(|_| more).map(|row| {
            URL_SAFE_NO_PAD.encode(OAuthAuthorizationId::from_uuid(row.family_id).to_string())
        });
        Ok(OAuthAuthorizationPage {
            items: rows
                .into_iter()
                .map(OAuthAuthorization::from_row)
                .collect::<Result<_>>()?,
            next_cursor,
        })
    }
}

/// The sign-in to revoke.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OAuthAuthorizationRevokeInput {
    /// The sign-in's identifier.
    pub id: OAuthAuthorizationId,
}

/// A revoked sign-in.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct OAuthAuthorizationRevoked {
    /// The sign-in.
    pub id: OAuthAuthorizationId,
    /// Whether this call ended it; false when it had ended before.
    pub revoked: bool,
}

pub struct OAuthAuthorizationRevoke;

impl Operation for OAuthAuthorizationRevoke {
    type Input = OAuthAuthorizationRevokeInput;
    type Output = OAuthAuthorizationRevoked;

    const DEF: OperationDef = OperationDef {
        name: "oauth_authorization.revoke",
        summary: "Revoke a connected app or CLI sign-in",
        description: "Ends one of your sign-ins: every access and refresh token of it is \
            refused from the next request, and the client must sign in again. Revoking one that \
            already ended changes nothing.",
        http: HttpBinding::post("/v1/oauth-authorizations/revoke"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"id": "oau_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let member_id = cx.principal().member_id();
        if !cx
            .tenant()
            .member_holds_oauth_family(member_id.uuid(), input.id.uuid())
            .await
            .map_err(internal)?
        {
            return Err(Error::not_found("you have no sign-in with this id"));
        }
        let revoked = cx
            .tenant()
            .revoke_oauth_family(input.id.uuid(), Some(member_id.uuid()))
            .await
            .map_err(internal)?;
        let output = OAuthAuthorizationRevoked {
            id: input.id,
            revoked,
        };
        cx.changed(
            Change::new(
                "oauth_authorization",
                input.id.uuid(),
                ChangeKind::Updated,
                format!("{} revoked", input.id),
                &output,
            )?
            .for_member(member_id),
        );
        Ok(output)
    }
}
