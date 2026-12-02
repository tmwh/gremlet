//! Personal access tokens (architecture section 10.1, ADR-0041): a member's own tokens for the
//! CLI, scripts, and MCP clients without OAuth, each bound to the member, limited to its audiences
//! and scopes, and shown once.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use gremlet_core::id::{ApiTokenId, MemberId};
use gremlet_core::model::Role;
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::{ApiTokenRow, NewApiToken};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use super::worker::{MEMBERS_ONLY, limit};
use crate::credentials::{self, Audience, SCOPES};
use crate::operation::{
    Capability, Change, ChangeKind, Cx, Decision, Effect, HttpBinding, Operation, OperationDef,
};
use crate::platform::internal;

const DEFAULT_LIFETIME_DAYS: u32 = 30;
const MAX_LIFETIME_DAYS: u32 = 365;

/// A member's personal access token, without the token itself.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ApiToken {
    /// The token's identifier. Not the token.
    pub id: ApiTokenId,
    /// The member the token acts as.
    pub member_id: MemberId,
    /// What the token is for.
    pub name: String,
    /// The token's last four characters, to tell tokens apart.
    pub last4: String,
    /// Where the token may be used: `api` for the CLI, the REST API, and the change stream;
    /// `mcp` for MCP clients.
    pub audiences: Vec<Audience>,
    /// What the token may call, within what the member's role allows: `read`, and capability
    /// groups such as `issues` or `teams.manage`.
    pub scopes: Vec<String>,
    /// When it was created.
    pub created_at: Timestamp,
    /// When it stops being accepted.
    pub expires_at: Timestamp,
    /// When it was last used, to the minute.
    pub last_used_at: Option<Timestamp>,
    /// When it was revoked.
    pub revoked_at: Option<Timestamp>,
    /// Who revoked it: the member, or an owner or admin.
    pub revoked_by_member_id: Option<MemberId>,
}

impl ApiToken {
    fn from_row(row: ApiTokenRow) -> Result<Self> {
        Ok(Self {
            id: ApiTokenId::from_uuid(row.id),
            member_id: MemberId::from_uuid(row.member_id),
            name: row.name,
            last4: row.last4,
            audiences: credentials::audiences(&row.audiences)?,
            scopes: row.scopes,
            created_at: row.created_at.into(),
            expires_at: row.expires_at.into(),
            last_used_at: row.last_used_at.map(Into::into),
            revoked_at: row.revoked_at.map(Into::into),
            revoked_by_member_id: row.revoked_by_member_id.map(MemberId::from_uuid),
        })
    }

    fn changed(&self, cx: &mut Cx, kind: ChangeKind) -> Result<()> {
        cx.changed(
            Change::new(
                "api_token",
                self.id.uuid(),
                kind,
                format!("{} {}", self.id, self.name),
                self,
            )?
            .for_member(self.member_id),
        );
        Ok(())
    }
}

/// A new personal access token.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApiTokenCreateInput {
    /// What the token is for, 1 to 100 characters.
    pub name: String,
    /// Where it may be used, at least one: `api` (the CLI, the REST API, the change stream) and
    /// `mcp` (MCP clients).
    pub audiences: Vec<Audience>,
    /// What it may call, at least one: `read` for every read, and capability groups such as
    /// `issues` or `teams.manage` for their reads and writes; api_token.scopes lists them
    /// all. Each must be one your role holds, and your role at the time of each call still
    /// bounds it.
    pub scopes: Vec<String>,
    /// How long it is accepted, in days, 1 to 365. Defaults to 30.
    #[schemars(range(min = 1, max = 365))]
    pub expires_in_days: Option<u32>,
}

/// A created personal access token, with the token itself.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ApiTokenCreated {
    /// The token, shown only now. Send it as `Authorization: Bearer <token>`.
    pub token: String,
    /// The token as it is listed from now on.
    pub api_token: ApiToken,
}

pub struct ApiTokenCreate;

impl Operation for ApiTokenCreate {
    type Input = ApiTokenCreateInput;
    type Output = ApiTokenCreated;

    const DEF: OperationDef = OperationDef {
        name: "api_token.create",
        summary: "Create a personal access token",
        description: "Creates a token that acts as you in the current organization, for the CLI, \
            scripts, and MCP clients that do not sign in with OAuth. It is accepted only where its \
            audiences say and only for what its scopes name, and never for more than your role \
            allows at the time of each call. It expires after expires_in_days and can be revoked \
            at any time. The token is returned only once and stored only as a hash. Only a \
            signed-in session can create one: a token that calls it is refused with \
            session_required. A scope your role does not hold is refused; api_token.scopes \
            lists the scopes and which of them your role holds.",
        http: HttpBinding::post("/v1/api-tokens").created(),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"name": "laptop CLI", "audiences": ["api"], "scopes": ["read", "issues"], "expires_in_days": 30}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let name = input.name.trim();
        if !(1..=100).contains(&name.chars().count()) {
            return Err(Error::invalid_input("name must be 1 to 100 characters"));
        }
        let mut audiences = input.audiences;
        audiences.sort();
        audiences.dedup();
        if audiences.is_empty() {
            return Err(Error::invalid_input(
                "audiences must name at least one of api and mcp",
            ));
        }
        let mut scopes = input.scopes;
        scopes.sort();
        scopes.dedup();
        if scopes.is_empty() {
            return Err(Error::invalid_input("scopes must name at least one scope"));
        }
        let role = cx.principal().role();
        for name in &scopes {
            let Some(scope) = credentials::scope(name) else {
                return Err(Error::invalid_input(format!(
                    "there is no scope {name:?}; api_token.scopes lists them"
                )));
            };
            if !scope.allowed_by_role(role) {
                return Err(Error::forbidden(format!(
                    "your role does not hold the scope {name}, so a token of yours cannot have it"
                )));
            }
        }
        let days = input.expires_in_days.unwrap_or(DEFAULT_LIFETIME_DAYS);
        if !(1..=MAX_LIFETIME_DAYS).contains(&days) {
            return Err(Error::invalid_input(format!(
                "expires_in_days must be 1 to {MAX_LIFETIME_DAYS}"
            )));
        }
        let member_id = cx.principal().member_id();
        let new = credentials::new_personal_token(cx.principal().org_id());
        let audience_names: Vec<String> = audiences
            .iter()
            .map(|audience| audience.as_str().to_owned())
            .collect();
        let row = cx
            .tenant()
            .create_api_token(&NewApiToken {
                id: ApiTokenId::new().uuid(),
                member_id: member_id.uuid(),
                token_hash: &new.hash,
                name,
                last4: &new.last4,
                audiences: &audience_names,
                scopes: &scopes,
                expires_at: OffsetDateTime::now_utc() + time::Duration::days(i64::from(days)),
            })
            .await
            .map_err(internal)?;
        let api_token = ApiToken::from_row(row)?;
        api_token.changed(cx, ChangeKind::Created)?;
        Ok(ApiTokenCreated {
            token: new.token,
            api_token,
        })
    }
}

/// Which of your personal access tokens to list.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApiTokenListInput {
    /// How many tokens to return, 1 to 200. Defaults to 50.
    #[schemars(range(min = 1, max = 200))]
    pub limit: Option<u32>,
    /// The `next_cursor` of the previous page.
    pub cursor: Option<String>,
}

/// One page of personal access tokens, newest first.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ApiTokenPage {
    /// The tokens on this page.
    pub items: Vec<ApiToken>,
    /// Pass as `cursor` to get the next page. Null on the last page.
    pub next_cursor: Option<String>,
}

pub struct ApiTokenList;

impl Operation for ApiTokenList {
    type Input = ApiTokenListInput;
    type Output = ApiTokenPage;

    const DEF: OperationDef = OperationDef {
        name: "api_token.list",
        summary: "List your personal access tokens",
        description: "Lists your personal access tokens in the current organization, newest \
            first, including expired and revoked ones, without the tokens themselves. Pages with \
            next_cursor.",
        http: HttpBinding::get("/v1/api-tokens"),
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
                    .and_then(|text| text.parse::<ApiTokenId>().ok())
                    .ok_or_else(|| Error::invalid_input("cursor is not one this API returned"))
            })
            .transpose()?;
        let member_id = cx.principal().member_id();
        let mut rows = cx
            .tenant()
            .list_api_tokens(
                member_id.uuid(),
                before.map(ApiTokenId::uuid),
                i64::from(limit) + 1,
            )
            .await
            .map_err(internal)?;
        let more = rows.len() > limit as usize;
        rows.truncate(limit as usize);
        let next_cursor = rows
            .last()
            .filter(|_| more)
            .map(|row| URL_SAFE_NO_PAD.encode(ApiTokenId::from_uuid(row.id).to_string()));
        Ok(ApiTokenPage {
            items: rows
                .into_iter()
                .map(ApiToken::from_row)
                .collect::<Result<_>>()?,
            next_cursor,
        })
    }
}

/// No input.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApiTokenScopesInput {}

/// A scope a personal access token may hold.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ApiTokenScope {
    /// The scope as `api_token.create` takes it, such as `read` or `teams.manage`.
    pub name: &'static str,
    /// One line on what it lets a token call.
    pub description: &'static str,
    /// Whether your role holds it now, so a token of yours may have it.
    pub allowed_by_role: bool,
    /// Whether it changes what teams may do or where they run, so ticking it deserves a
    /// second look.
    pub elevated: bool,
}

/// Every scope a personal access token may hold.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ApiTokenScopes {
    /// The scopes, `read` first and then the capability groups.
    pub items: Vec<ApiTokenScope>,
}

pub struct ApiTokenScopesList;

impl Operation for ApiTokenScopesList {
    type Input = ApiTokenScopesInput;
    type Output = ApiTokenScopes;

    const DEF: OperationDef = OperationDef {
        name: "api_token.scopes",
        summary: "List the scopes a personal access token may hold",
        description: "Lists every scope a personal access token may hold, each with what it \
            lets a token call, whether your role holds it, and whether it is elevated: one that \
            changes what teams may do or where they run. api_token.create refuses a scope \
            your role does not hold, and every call a token makes is still checked against your \
            role at that time.",
        http: HttpBinding::get("/v1/api-tokens/scopes"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: MEMBERS_ONLY,
        example: "{}",
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, _: Self::Input) -> Result<Self::Output> {
        let role = cx.principal().role();
        Ok(ApiTokenScopes {
            items: SCOPES
                .iter()
                .map(|scope| ApiTokenScope {
                    name: scope.name,
                    description: scope.description,
                    allowed_by_role: scope.allowed_by_role(role),
                    elevated: scope.elevated,
                })
                .collect(),
        })
    }
}

/// The personal access token to revoke.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApiTokenRevokeInput {
    /// The token's identifier.
    pub id: ApiTokenId,
}

pub struct ApiTokenRevoke;

impl Operation for ApiTokenRevoke {
    type Input = ApiTokenRevokeInput;
    type Output = ApiToken;

    const DEF: OperationDef = OperationDef {
        name: "api_token.revoke",
        summary: "Revoke a personal access token",
        description: "Revokes one of your personal access tokens: the next request with it is \
            refused. Revoking a revoked token changes nothing.",
        http: HttpBinding::post("/v1/api-tokens/revoke"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"id": "tok_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let member_id = cx.principal().member_id().uuid();
        let row = cx
            .tenant()
            .revoke_api_token(member_id, input.id.uuid(), member_id)
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::not_found("you have no personal access token with this id"))?;
        let token = ApiToken::from_row(row)?;
        token.changed(cx, ChangeKind::Updated)?;
        Ok(token)
    }
}

/// The member whose credentials to revoke.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemberRevokeCredentialsInput {
    /// The member.
    pub member_id: MemberId,
}

/// The credentials a revocation ended.
#[derive(Debug, Serialize, JsonSchema)]
pub struct MemberCredentialsRevoked {
    /// The member.
    pub member_id: MemberId,
    /// The personal access tokens it revoked, which were live until now.
    pub api_tokens: Vec<ApiToken>,
    /// How many connected apps and CLI sign-ins it ended, which worked until now.
    pub oauth_authorizations: i64,
}

pub struct MemberRevokeCredentials;

impl Operation for MemberRevokeCredentials {
    type Input = MemberRevokeCredentialsInput;
    type Output = MemberCredentialsRevoked;

    const DEF: OperationDef = OperationDef {
        name: "member.revoke_credentials",
        summary: "Revoke a member's tokens and sign-ins",
        description: "Revokes every personal access token, connected app, and CLI sign-in a \
            member holds in the current organization: the next request with any of their \
            tokens is refused. It does not end the \
            person's signed-in sessions, which belong to them in every organization, so it does \
            not end their access to the organization. Owners and admins only, and only an owner \
            revokes an owner's tokens, their own included. Only a signed-in session can call it.",
        http: HttpBinding::post("/v1/members/revoke-credentials"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"member_id": "mem_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        let caller = cx.principal().role();
        if !matches!(caller, Role::Owner | Role::Admin) {
            return Ok(Decision::Deny(
                "only owners and admins revoke another member's tokens".to_owned(),
            ));
        }
        let Some(member) = cx
            .tenant()
            .member_by_id(input.member_id.uuid())
            .await
            .map_err(internal)?
        else {
            return Ok(Decision::Allow);
        };
        if member.role.parse::<Role>().map_err(internal)? == Role::Owner && caller != Role::Owner {
            return Ok(Decision::Deny(
                "only an owner revokes an owner's tokens".to_owned(),
            ));
        }
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        if cx
            .tenant()
            .member_by_id(input.member_id.uuid())
            .await
            .map_err(internal)?
            .is_none()
        {
            return Err(Error::not_found("there is no member with this id"));
        }
        revoke_member_credentials(cx, input.member_id).await
    }
}

/// Revokes every personal access token and OAuth token of a member, as the caller.
pub(super) async fn revoke_member_credentials(
    cx: &mut Cx,
    member_id: MemberId,
) -> Result<MemberCredentialsRevoked> {
    let by = cx.principal().member_id().uuid();
    let rows = cx
        .tenant()
        .revoke_member_api_tokens(member_id.uuid(), by)
        .await
        .map_err(internal)?;
    let mut api_tokens = Vec::with_capacity(rows.len());
    for row in rows {
        let token = ApiToken::from_row(row)?;
        token.changed(cx, ChangeKind::Updated)?;
        api_tokens.push(token);
    }
    let oauth_authorizations = cx
        .tenant()
        .revoke_member_oauth_tokens(member_id.uuid(), by)
        .await
        .map_err(internal)?;
    let revoked = MemberCredentialsRevoked {
        member_id,
        api_tokens,
        oauth_authorizations,
    };
    cx.changed(
        Change::new(
            "member_credentials",
            member_id.uuid(),
            ChangeKind::Updated,
            format!(
                "{} {} tokens and {} sign-ins revoked",
                member_id,
                revoked.api_tokens.len(),
                revoked.oauth_authorizations
            ),
            &revoked,
        )?
        .for_member(member_id),
    );
    Ok(revoked)
}
