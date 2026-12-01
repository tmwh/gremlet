use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use gremlet_core::id::{EnrollmentTokenId, MemberId};
use gremlet_core::model::Role;
use gremlet_core::timestamp::Timestamp;
use gremlet_core::worker::enrollment_token;
use gremlet_core::{Error, Result};
use gremlet_db::{EnrollmentTokenRow, NewEnrollmentToken};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use time::OffsetDateTime;

use super::worker::{MEMBERS_ONLY, labels, limit, pool};
use crate::operation::{
    Capability, Change, ChangeKind, Cx, Decision, Effect, HttpBinding, Operation, OperationDef,
};
use crate::platform::internal;

const MAX_USES: u32 = 10_000;
const MAX_LIFETIME_MINUTES: u32 = 30 * 24 * 60;

/// A token that registers machines as workers of the organization without a person, for servers
/// and autoscaled workers. The token itself is shown once, when it is created.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct EnrollmentToken {
    /// The token's identifier. Not the token.
    pub id: EnrollmentTokenId,
    /// What the token is for.
    pub description: String,
    /// The pool every worker enrolled with it joins, if any.
    pub pool: Option<String>,
    /// The labels every worker enrolled with it gets.
    pub labels: BTreeMap<String, String>,
    /// How many machines may enroll with it.
    pub max_uses: u32,
    /// How many machines have enrolled with it.
    pub uses: u32,
    /// When it stops being accepted.
    pub expires_at: Timestamp,
    /// The member who created it.
    pub created_by_member_id: Option<MemberId>,
    /// When it was created.
    pub created_at: Timestamp,
    /// When it was revoked.
    pub revoked_at: Option<Timestamp>,
}

impl EnrollmentToken {
    fn from_row(row: EnrollmentTokenRow) -> Result<Self> {
        Ok(Self {
            id: EnrollmentTokenId::from_uuid(row.id),
            description: row.description,
            pool: row.pool,
            labels: serde_json::from_value(row.labels).map_err(internal)?,
            max_uses: u32::try_from(row.max_uses).map_err(internal)?,
            uses: u32::try_from(row.uses).map_err(internal)?,
            expires_at: row.expires_at.into(),
            created_by_member_id: row.created_by_member_id.map(MemberId::from_uuid),
            created_at: row.created_at.into(),
            revoked_at: row.revoked_at.map(Into::into),
        })
    }

    fn changed(&self, cx: &mut Cx, kind: ChangeKind) -> Result<()> {
        cx.changed(
            Change::new(
                "enrollment_token",
                self.id.uuid(),
                kind,
                format!("{} {}", self.id, self.description),
                self,
            )?
            .for_managers(),
        );
        Ok(())
    }
}

fn admins_only(cx: &Cx) -> Decision {
    let role = cx.principal().role();
    if matches!(role, Role::Owner | Role::Admin) {
        Decision::Allow
    } else {
        Decision::Deny("only owners and admins manage enrollment tokens".to_owned())
    }
}

/// A new enrollment token.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EnrollmentTokenCreateInput {
    /// What the token is for, up to 200 characters.
    pub description: Option<String>,
    /// The pool every worker enrolled with it joins.
    pub pool: Option<String>,
    /// The labels every worker enrolled with it gets, at most 20.
    pub labels: Option<BTreeMap<String, String>>,
    /// How many machines may enroll with it, 1 to 10000. Defaults to 1.
    #[schemars(range(min = 1, max = 10000))]
    pub max_uses: Option<u32>,
    /// How long it is accepted, in minutes, up to 30 days. Defaults to 60.
    #[schemars(range(min = 1, max = 43200))]
    pub expires_in_minutes: Option<u32>,
}

/// A created enrollment token, with the token itself.
#[derive(Debug, Serialize, JsonSchema)]
pub struct EnrollmentTokenCreated {
    /// The token, shown only now. Pass it to `gremlet worker enroll` on each machine.
    pub token: String,
    /// The token as it is listed from now on.
    pub enrollment_token: EnrollmentToken,
}

pub struct EnrollmentTokenCreate;

impl Operation for EnrollmentTokenCreate {
    type Input = EnrollmentTokenCreateInput;
    type Output = EnrollmentTokenCreated;

    const DEF: OperationDef = OperationDef {
        name: "enrollment_token.create",
        summary: "Create an enrollment token",
        description: "Creates a token that registers machines as workers of the current organization \
            without anyone confirming them, for servers and autoscaled workers: run \
            `gremlet worker enroll` with it on each machine. Every worker it enrolls belongs to the \
            organization and joins its pool with its labels. It is accepted until it expires, is \
            revoked, or has been used max_uses times. The token is returned only once and stored only \
            as a hash. Owners and admins only.",
        http: HttpBinding::post("/v1/enrollment-tokens").created(),
        capability: Capability::Workers,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"description": "build servers", "pool": "linux", "max_uses": 5, "expires_in_minutes": 1440}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(admins_only(cx))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let description = input.description.as_deref().unwrap_or_default().trim();
        if description.chars().count() > 200 {
            return Err(Error::invalid_input(
                "description must be at most 200 characters",
            ));
        }
        let pool = pool(input.pool.as_deref())?;
        let labels = labels(input.labels)?;
        let max_uses = input.max_uses.unwrap_or(1);
        if !(1..=MAX_USES).contains(&max_uses) {
            return Err(Error::invalid_input(format!(
                "max_uses must be 1 to {MAX_USES}"
            )));
        }
        let minutes = input.expires_in_minutes.unwrap_or(60);
        if !(1..=MAX_LIFETIME_MINUTES).contains(&minutes) {
            return Err(Error::invalid_input(format!(
                "expires_in_minutes must be 1 to {MAX_LIFETIME_MINUTES}"
            )));
        }
        let mut secret = [0u8; 32];
        getrandom::fill(&mut secret).map_err(internal)?;
        let (member_id, org_id) = (cx.principal().member_id(), cx.principal().org_id());
        let token = enrollment_token(org_id, &URL_SAFE_NO_PAD.encode(secret));
        let row = cx
            .tenant()
            .create_enrollment_token(&NewEnrollmentToken {
                id: EnrollmentTokenId::new().uuid(),
                token_hash: &Sha256::digest(token.as_bytes()),
                description,
                pool,
                labels: &labels,
                max_uses: i32::try_from(max_uses).map_err(internal)?,
                expires_at: OffsetDateTime::now_utc() + time::Duration::minutes(i64::from(minutes)),
                created_by_member_id: Some(member_id.uuid()),
            })
            .await
            .map_err(internal)?;
        let enrollment_token = EnrollmentToken::from_row(row)?;
        enrollment_token.changed(cx, ChangeKind::Created)?;
        Ok(EnrollmentTokenCreated {
            token,
            enrollment_token,
        })
    }
}

/// Which enrollment tokens to list.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EnrollmentTokenListInput {
    /// How many tokens to return, 1 to 200. Defaults to 50.
    #[schemars(range(min = 1, max = 200))]
    pub limit: Option<u32>,
    /// The `next_cursor` of the previous page.
    pub cursor: Option<String>,
}

/// One page of enrollment tokens, newest first.
#[derive(Debug, Serialize, JsonSchema)]
pub struct EnrollmentTokenPage {
    /// The tokens on this page.
    pub items: Vec<EnrollmentToken>,
    /// Pass as `cursor` to get the next page. Null on the last page.
    pub next_cursor: Option<String>,
}

pub struct EnrollmentTokenList;

impl Operation for EnrollmentTokenList {
    type Input = EnrollmentTokenListInput;
    type Output = EnrollmentTokenPage;

    const DEF: OperationDef = OperationDef {
        name: "enrollment_token.list",
        summary: "List enrollment tokens",
        description: "Lists the current organization's enrollment tokens, newest first, including \
            expired, used up, and revoked ones, without the tokens themselves. Pages with \
            next_cursor. Owners and admins only.",
        http: HttpBinding::get("/v1/enrollment-tokens"),
        capability: Capability::Workers,
        effect: Effect::Read,
        exposure: MEMBERS_ONLY,
        example: r#"{"limit": 20}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(admins_only(cx))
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
                    .and_then(|text| text.parse::<EnrollmentTokenId>().ok())
                    .ok_or_else(|| Error::invalid_input("cursor is not one this API returned"))
            })
            .transpose()?;
        let mut rows = cx
            .tenant()
            .list_enrollment_tokens(before.map(EnrollmentTokenId::uuid), i64::from(limit) + 1)
            .await
            .map_err(internal)?;
        let more = rows.len() > limit as usize;
        rows.truncate(limit as usize);
        let next_cursor = rows
            .last()
            .filter(|_| more)
            .map(|row| URL_SAFE_NO_PAD.encode(EnrollmentTokenId::from_uuid(row.id).to_string()));
        Ok(EnrollmentTokenPage {
            items: rows
                .into_iter()
                .map(EnrollmentToken::from_row)
                .collect::<Result<_>>()?,
            next_cursor,
        })
    }
}

/// The enrollment token to revoke.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EnrollmentTokenRevokeInput {
    /// The token's identifier.
    pub id: EnrollmentTokenId,
}

pub struct EnrollmentTokenRevoke;

impl Operation for EnrollmentTokenRevoke {
    type Input = EnrollmentTokenRevokeInput;
    type Output = EnrollmentToken;

    const DEF: OperationDef = OperationDef {
        name: "enrollment_token.revoke",
        summary: "Revoke an enrollment token",
        description: "Stops an enrollment token from registering more machines. Workers it already \
            enrolled keep running; revoke those separately. Revoking a revoked token changes \
            nothing. Owners and admins only.",
        http: HttpBinding::post("/v1/enrollment-tokens/revoke"),
        capability: Capability::Workers,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"id": "enr_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(admins_only(cx))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let row = cx
            .tenant()
            .revoke_enrollment_token(input.id.uuid())
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::not_found("no enrollment token has this id"))?;
        let token = EnrollmentToken::from_row(row)?;
        token.changed(cx, ChangeKind::Updated)?;
        Ok(token)
    }
}
