use gremlet_core::id::{MemberId, OrganizationId};
use gremlet_core::model::{Role, UnofficialClientLogins};
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::invitation::may_give;
use super::worker::MEMBERS_ONLY;
use crate::accounts;
use crate::guards::{GuardSettings, GuardSettingsInput, merge_guards};
use crate::models::{ModelPolicy, ModelPolicyChanges, merge_policy, policy};
use crate::operation::{
    Audience, Capability, Change, ChangeKind, Cx, Decision, Effect, Exposure, HttpBinding,
    Operation, OperationDef,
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
    /// The models the organization allows and denies (AGT-6). A team may be set only to what
    /// this allows, and a model it denies stops a run instead of falling back to another.
    pub models: ModelPolicy,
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
        models: policy(&cx.tenant().model_policy().await.map_err(internal)?)?,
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
    /// Their email address. Shown to an owner or admin signing in, never to a token, whatever
    /// its rights; null for everyone else.
    pub email: Option<String>,
    /// owner, admin, or member.
    pub role: Role,
    /// When an owner or admin deactivated them; null for an active member. A deactivated
    /// member is listed only when include_deactivated asks for them.
    pub deactivated_at: Option<Timestamp>,
    /// How many of their personal access tokens still work: what member.revoke_credentials
    /// would end. Shown to owners and admins only; null for everyone else.
    pub live_tokens: Option<i64>,
    /// How many of their connected apps and CLI sign-ins still work. Shown to owners and
    /// admins only; null for everyone else.
    pub connected_apps: Option<i64>,
}

/// Which members to list.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemberListInput {
    /// Also list deactivated members. Owners and admins only; false when omitted.
    pub include_deactivated: Option<bool>,
}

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
        description: "Lists the active members of the current organization by name: the \
            identifier that comments, runs, and accounts name them by, their display name, and \
            their role. Owners and admins also see each member's email address and how many \
            personal access tokens and connected apps of each still work, and may list \
            deactivated members with include_deactivated. Nothing else about a member is shown.",
        http: HttpBinding::get("/v1/members"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: "{}",
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        Ok(if input.include_deactivated == Some(true) && !manager(cx) {
            Decision::Deny("only owners and admins list deactivated members".to_owned())
        } else {
            Decision::Allow
        })
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let manager = manager(cx);
        let email = manager && cx.session();
        let counts = if manager {
            cx.tenant().credential_counts().await.map_err(internal)?
        } else {
            Vec::new()
        };
        Ok(MemberPage {
            items: cx
                .tenant()
                .list_members(input.include_deactivated.unwrap_or(false))
                .await
                .map_err(internal)?
                .into_iter()
                .map(|row| {
                    let count = counts.iter().find(|count| count.member_id == row.id);
                    let mut member = Member::from_row(row, email)?;
                    member.live_tokens = count.map(|count| count.tokens);
                    member.connected_apps = count.map(|count| count.authorizations);
                    Ok(member)
                })
                .collect::<Result<_>>()?,
        })
    }
}

/// Whether the caller is an owner or admin acting as a person, not through a team.
pub(super) fn manager(cx: &Cx) -> bool {
    cx.principal().team().is_none() && matches!(cx.principal().role(), Role::Owner | Role::Admin)
}

impl Member {
    /// A member as the caller may see them: the email only when `email` says the caller sees
    /// their colleagues' addresses.
    pub(super) fn from_row(row: gremlet_db::ColleagueRow, email: bool) -> Result<Self> {
        Ok(Self {
            id: MemberId::from_uuid(row.id),
            name: row.name,
            email: email.then_some(row.email),
            role: row.role.parse().map_err(internal)?,
            deactivated_at: row.deactivated_at.map(Into::into),
            live_tokens: None,
            connected_apps: None,
        })
    }
}

/// The member and their new role.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemberUpdateInput {
    /// The member's identifier.
    pub member_id: MemberId,
    /// owner, admin, or member.
    pub role: Role,
}

pub struct MemberUpdate;

impl Operation for MemberUpdate {
    type Input = MemberUpdateInput;
    type Output = Member;

    const DEF: OperationDef = OperationDef {
        name: "member.update",
        summary: "Change a member's role",
        description: "Changes a member's role. Owners and admins change roles; only an owner \
            makes an owner or changes an owner's role, the last owner keeps the role, and \
            nobody changes their own. The change is in the audit log.",
        http: HttpBinding::post("/v1/members/{member_id}"),
        capability: Capability::Accounts,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"member_id": "mem_019ad6a0c3e47b2a9f1d5e8c4b7a6d32", "role": "admin"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        if input.member_id == cx.principal().member_id() {
            return Ok(Decision::Deny("nobody changes their own role".to_owned()));
        }
        Ok(may_give(cx, input.role))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let owners = cx.tenant().lock_owners().await.map_err(internal)?;
        let current = cx
            .tenant()
            .member_by_id(input.member_id.uuid())
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::not_found("no member has this identifier"))?;
        let was: Role = current.role.parse().map_err(internal)?;
        if was == Role::Owner && cx.principal().role() != Role::Owner {
            return Err(Error::forbidden("only owners change an owner's role"));
        }
        if was == Role::Owner && input.role != Role::Owner && owners <= 1 {
            return Err(Error::conflict(
                "the organization's last owner keeps the role; make another owner first",
            ));
        }
        cx.tenant()
            .set_member_role(input.member_id.uuid(), input.role.as_str())
            .await
            .map_err(internal)?;
        let member = super::people::view(cx, input.member_id, false).await?;
        cx.changed(Change::new(
            "member",
            member.id.uuid(),
            ChangeKind::Updated,
            format!("{} {was} to {}", member.name, member.role),
            &member,
            Audience::organization(),
        )?);
        let email = manager(cx) && cx.session();
        super::people::view(cx, input.member_id, email).await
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
    /// The models the organization allows and denies (AGT-6): each list given replaces the
    /// organization's, and null returns it to empty. Unchanged when omitted.
    pub models: Option<ModelPolicyChanges>,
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
        if input.unofficial_client_logins.is_none()
            && input.guards.is_none()
            && input.models.is_none()
        {
            return Err(Error::invalid_input(
                "name unofficial_client_logins, guards, models, or several",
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
        if let Some(changes) = &input.models {
            let stored = cx.tenant().model_policy().await.map_err(internal)?;
            let merged = merge_policy(&stored, changes)?;
            cx.tenant()
                .set_model_policy(&merged)
                .await
                .map_err(internal)?;
        }
        let organization = current(cx).await?;
        cx.changed(Change::new(
            "organization",
            organization.id.uuid(),
            ChangeKind::Updated,
            format!(
                "unofficial_client_logins {}, models allow {} deny {}",
                organization.unofficial_client_logins,
                organization.models.allow.join(", "),
                organization.models.deny.join(", "),
            ),
            &organization,
            Audience::organization(),
        )?);
        Ok(organization)
    }
}
