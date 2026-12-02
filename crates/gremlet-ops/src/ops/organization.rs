use gremlet_core::id::{MemberId, OrganizationId};
use gremlet_core::model::{Role, UnofficialClientLogins};
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::worker::MEMBERS_ONLY;
use crate::accounts;
use crate::guards::{GuardSettings, GuardSettingsInput, merge_guards};
use crate::operation::{
    Capability, Change, ChangeKind, Cx, Decision, Effect, Exposure, HttpBinding, Operation,
    OperationDef,
};
use crate::platform::internal;

/// An organization: the tenant that owns teams, projects, issues, and workers.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Organization {
    /// The organization's identifier.
    pub id: OrganizationId,
    /// A URL-safe name, unique on the instance.
    pub slug: String,
    /// The display name.
    pub name: String,
    /// The prefix of the organization's issue keys, as in `GRM-12`.
    pub issue_prefix: String,
    /// When the organization was created.
    pub created_at: Timestamp,
    /// Whether subscription logins through a client that is not the provider's official
    /// one, such as oh-my-pi, may be used: allowed (the default) or forbidden (GOV-11).
    pub unofficial_client_logins: UnofficialClientLogins,
    /// The run guards that hold for every team, defaults included (RUN-16). A team may narrow
    /// them in its settings.
    pub guards: GuardSettings,
}

async fn current(cx: &mut Cx) -> Result<Organization> {
    let row = cx
        .tenant()
        .organization()
        .await
        .map_err(internal)?
        .ok_or_else(|| internal("the tenant's organization row is not visible"))?;
    Ok(Organization {
        id: OrganizationId::from_uuid(row.id),
        slug: row.slug,
        name: row.name,
        issue_prefix: row.issue_prefix,
        created_at: row.created_at.into(),
        unofficial_client_logins: accounts::unofficial_client_logins(cx.tenant()).await?,
        guards: GuardSettings::effective(
            &cx.tenant()
                .organization_guard_settings()
                .await
                .map_err(internal)?,
            &Value::Null,
        ),
    })
}

/// No input: the organization is the one the call is made in.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OrganizationGetInput {}

pub struct OrganizationGet;

impl Operation for OrganizationGet {
    type Input = OrganizationGetInput;
    type Output = Organization;

    const DEF: OperationDef = OperationDef {
        name: "organization.get",
        summary: "Get the current organization",
        description: "Returns the organization this call is made in: its name, its slug, and the prefix of its issue keys.",
        http: HttpBinding::get("/v1/organization"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: "{}",
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, _: Self::Input) -> Result<Self::Output> {
        current(cx).await
    }
}

/// A member of the organization as every colleague may see them.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Member {
    /// The member's identifier, as comments, runs, and accounts name them.
    pub id: MemberId,
    /// The name they go by.
    pub name: String,
    /// owner, admin, or member.
    pub role: Role,
    /// How many of their personal access tokens still work: what member.revoke_credentials
    /// would end. Shown to owners and admins only; null for everyone else.
    pub live_tokens: Option<i64>,
    /// How many of their connected apps and CLI sign-ins still work. Shown to owners and
    /// admins only; null for everyone else.
    pub connected_apps: Option<i64>,
}

/// No input: every member of the organization the call is made in.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemberListInput {}

/// The organization's members, by name.
#[derive(Debug, Serialize, JsonSchema)]
pub struct MemberPage {
    /// Every member.
    pub items: Vec<Member>,
}

pub struct MemberList;

impl Operation for MemberList {
    type Input = MemberListInput;
    type Output = MemberPage;

    const DEF: OperationDef = OperationDef {
        name: "member.list",
        summary: "List the organization's members",
        description: "Lists every member of the current organization by name: the identifier \
            that comments, runs, and accounts name them by, their display name, and their role. \
            Owners and admins also see how many personal access tokens and connected apps of \
            each still work. Nothing else about a member, such as an email address, is shown.",
        http: HttpBinding::get("/v1/members"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: "{}",
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, _: Self::Input) -> Result<Self::Output> {
        let manager = cx.principal().team().is_none()
            && matches!(cx.principal().role(), Role::Owner | Role::Admin);
        let counts = if manager {
            cx.tenant().credential_counts().await.map_err(internal)?
        } else {
            Vec::new()
        };
        Ok(MemberPage {
            items: cx
                .tenant()
                .list_members()
                .await
                .map_err(internal)?
                .into_iter()
                .map(|row| {
                    let count = counts.iter().find(|count| count.member_id == row.id);
                    Ok(Member {
                        id: MemberId::from_uuid(row.id),
                        name: row.name,
                        role: row.role.parse().map_err(internal)?,
                        live_tokens: count.map(|count| count.tokens),
                        connected_apps: count.map(|count| count.authorizations),
                    })
                })
                .collect::<Result<_>>()?,
        })
    }
}

/// The settings to change.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OrganizationSettingsUpdateInput {
    /// allowed or forbidden: whether members may add, sign in, and use subscription
    /// accounts through a client that is not the provider's official one, such as oh-my-pi.
    /// Unchanged when omitted.
    pub unofficial_client_logins: Option<UnofficialClientLogins>,
    /// The run guards to change (RUN-16): each value given replaces the organization's, and
    /// null returns it to the default. Unchanged when omitted.
    pub guards: Option<GuardSettingsInput>,
}

pub struct OrganizationSettingsUpdate;

impl Operation for OrganizationSettingsUpdate {
    type Input = OrganizationSettingsUpdateInput;
    type Output = Organization;

    const DEF: OperationDef = OperationDef {
        name: "organization_settings.update",
        summary: "Change the organization's settings",
        description: "Changes the organization's settings. unofficial_client_logins forbidden \
            stops members adding or signing in subscription accounts through a client that is \
            not the provider's official one (every oh-my-pi subscription), and stops existing \
            ones being used for new runs; a run already under way finishes. Logins already on \
            workers are left untouched. API-key accounts are unaffected. guards sets the run \
            guards every team keeps to: the runs an issue and a team may start in an hour, the \
            runs without progress before an issue is held, and the backoff and attempt limit of a \
            failed start; a team may narrow them. Owners and admins only; the change is in the \
            audit log.",
        http: HttpBinding::post("/v1/organization/settings"),
        capability: Capability::Accounts,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"unofficial_client_logins": "allowed", "guards": {"issue_runs_per_hour": 20, "attempt_limit": 3}}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        let role = cx.principal().role();
        Ok(if matches!(role, Role::Owner | Role::Admin) {
            Decision::Allow
        } else {
            Decision::Deny("only owners and admins change the organization's settings".to_owned())
        })
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        if input.unofficial_client_logins.is_none() && input.guards.is_none() {
            return Err(Error::invalid_input(
                "name unofficial_client_logins, guards, or both",
            ));
        }
        if let Some(logins) = input.unofficial_client_logins {
            cx.tenant()
                .set_unofficial_client_logins(logins.as_str())
                .await
                .map_err(internal)?;
        }
        if let Some(guards) = &input.guards {
            let stored = cx
                .tenant()
                .organization_guard_settings()
                .await
                .map_err(internal)?;
            let merged = merge_guards(&stored, guards)?;
            cx.tenant()
                .set_organization_guard_settings(&merged)
                .await
                .map_err(internal)?;
        }
        let organization = current(cx).await?;
        cx.changed(Change::new(
            "organization",
            organization.id.uuid(),
            ChangeKind::Updated,
            format!(
                "unofficial_client_logins {}",
                organization.unofficial_client_logins
            ),
            &organization,
        )?);
        Ok(organization)
    }
}
