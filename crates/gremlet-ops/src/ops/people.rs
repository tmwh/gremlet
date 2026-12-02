//! People: deactivating and reactivating a member, what a member is responsible for,
//! and the password reset link an owner or admin creates and sends by hand.

use gremlet_core::id::{ApprovalId, HiringPolicyId, IssueId, MemberId, TeamId, WorkerId};
use gremlet_core::model::Role;
use gremlet_core::principal::Principal;
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::{MemberRow, NewPasswordReset};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use super::api_token::revoke_member_credentials;
use super::organization::{Member, manager};
use super::worker::MEMBERS_ONLY;
use crate::credentials::{self, PASSWORD_RESET_PREFIX};
use crate::operation::{
    Audience, Capability, Change, ChangeKind, Cx, Decision, Effect, HttpBinding, Operation,
    OperationDef,
};
use crate::platform::internal;

/// How long a password reset link works.
const PASSWORD_RESET_LIFETIME: Duration = Duration::HOUR;

/// The web page a reset link opens; the token follows the "#", so it never reaches a server log.
const PASSWORD_RESET_PATH: &str = "/password-reset";

/// The most reset links made for one person in an hour.
const RESETS_PER_PERSON: i64 = 5;

/// The most reset links one member makes in an hour.
const RESETS_PER_CREATOR: i64 = 20;

/// The member to act on.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemberInput {
    /// The member.
    pub member_id: MemberId,
}

/// Whether the caller may change another member's access: an owner, or an admin for a member
/// who is not an owner, acting as a person. `what` completes "only owners and admins ...".
async fn may_manage(cx: &mut Cx, member_id: MemberId, what: &str) -> Result<Decision> {
    let caller = cx.principal().role();
    if cx.principal().team().is_some() || !matches!(caller, Role::Owner | Role::Admin) {
        return Ok(Decision::Deny(format!("only owners and admins {what}")));
    }
    let Some(member) = cx
        .tenant()
        .member_by_id(member_id.uuid())
        .await
        .map_err(internal)?
    else {
        return Ok(Decision::Allow);
    };
    if member.role.parse::<Role>().map_err(internal)? == Role::Owner && caller != Role::Owner {
        return Ok(Decision::Deny(format!(
            "only an owner may {what} for an owner"
        )));
    }
    Ok(Decision::Allow)
}

async fn load(cx: &mut Cx, member_id: MemberId) -> Result<MemberRow> {
    cx.tenant()
        .member_by_id(member_id.uuid())
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::not_found("there is no member with this id"))
}

pub(super) async fn view(cx: &mut Cx, member_id: MemberId, email: bool) -> Result<Member> {
    let row = cx
        .tenant()
        .colleague(member_id.uuid())
        .await
        .map_err(internal)?
        .ok_or_else(|| internal("a member read back as missing"))?;
    Member::from_row(row, email)
}

/// The member as the change feed shows them to every colleague: without the email.
async fn changed(cx: &mut Cx, member_id: MemberId, label: String) -> Result<Member> {
    let public = view(cx, member_id, false).await?;
    cx.changed(Change::new(
        "member",
        member_id.uuid(),
        ChangeKind::Updated,
        label,
        &public,
        Audience::organization(),
    )?);
    let email = manager(cx) && cx.session();
    view(cx, member_id, email).await
}

/// A team, by id and name.
#[derive(Debug, Serialize, JsonSchema)]
pub struct TeamRef {
    /// The team.
    pub id: TeamId,
    /// The team's name.
    pub name: String,
}

/// An open issue, by id, number, and title.
#[derive(Debug, Serialize, JsonSchema)]
pub struct IssueRef {
    /// The issue.
    pub id: IssueId,
    /// The issue's number in the organization.
    pub number: i64,
    /// The issue's title.
    pub title: String,
    /// Whether the member is responsible for it.
    pub responsible: bool,
    /// Whether it is assigned to the member.
    pub assigned: bool,
}

/// A worker, by id and name.
#[derive(Debug, Serialize, JsonSchema)]
pub struct WorkerRef {
    /// The worker.
    pub id: WorkerId,
    /// The worker's name.
    pub name: String,
}

/// A hiring policy, by id and the scope it is set on.
#[derive(Debug, Serialize, JsonSchema)]
pub struct HiringPolicyRef {
    /// The hiring policy.
    pub id: HiringPolicyId,
    /// organization, project, or team.
    pub scope_type: String,
    /// The organization, project, or team.
    pub scope_id: Uuid,
}

/// A pending approval, by id, issue, and summary.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ApprovalRef {
    /// The approval.
    pub id: ApprovalId,
    /// The issue it waits on.
    pub issue_id: IssueId,
    /// What the approval asks for.
    pub summary: String,
}

/// Everything that names a member and needs another member once they leave.
#[derive(Debug, Serialize, JsonSchema)]
pub struct MemberResponsibilities {
    /// The member.
    pub member_id: MemberId,
    /// Teams the member is responsible for: change them with team.update.
    pub teams: Vec<TeamRef>,
    /// Teams that report to the member: change them with team.update.
    pub reporting_teams: Vec<TeamRef>,
    /// Open issues the member is responsible for or assigned to: change them with
    /// issue.update and issue.assign. No new run starts on an issue whose responsible member
    /// is deactivated.
    pub issues: Vec<IssueRef>,
    /// Runs that have not ended with the member responsible. Each finishes the attempt it is in.
    pub live_runs: i64,
    /// The member's personal workers.
    pub personal_workers: Vec<WorkerRef>,
    /// Hiring policies that name the member as their approver: change them with
    /// hiring_policy.set. A deactivated approver is not copied into new approvals.
    pub hiring_policies: Vec<HiringPolicyRef>,
    /// Pending approvals the member decides. Any owner or admin decides those of a deactivated
    /// member.
    pub approvals: Vec<ApprovalRef>,
}

async fn responsibilities(cx: &mut Cx, member_id: MemberId) -> Result<MemberResponsibilities> {
    let id = member_id.uuid();
    let tenant = cx.tenant();
    let team = |row: gremlet_db::NamedRow| TeamRef {
        id: TeamId::from_uuid(row.id),
        name: row.name,
    };
    Ok(MemberResponsibilities {
        member_id,
        teams: tenant
            .teams_responsible_to(id)
            .await
            .map_err(internal)?
            .into_iter()
            .map(team)
            .collect(),
        reporting_teams: tenant
            .teams_reporting_to(id)
            .await
            .map_err(internal)?
            .into_iter()
            .map(team)
            .collect(),
        issues: tenant
            .issues_of_member(id)
            .await
            .map_err(internal)?
            .into_iter()
            .map(|row| IssueRef {
                id: IssueId::from_uuid(row.id),
                number: row.number,
                title: row.title,
                responsible: row.responsible,
                assigned: row.assigned,
            })
            .collect(),
        live_runs: tenant.live_runs_of_member(id).await.map_err(internal)?,
        personal_workers: tenant
            .personal_workers_of(id)
            .await
            .map_err(internal)?
            .into_iter()
            .map(|row| WorkerRef {
                id: WorkerId::from_uuid(row.id),
                name: row.name,
            })
            .collect(),
        hiring_policies: tenant
            .policies_approved_by(id)
            .await
            .map_err(internal)?
            .into_iter()
            .map(|row| HiringPolicyRef {
                id: HiringPolicyId::from_uuid(row.id),
                scope_type: row.scope_type,
                scope_id: row.scope_id,
            })
            .collect(),
        approvals: tenant
            .approvals_waiting_on(id)
            .await
            .map_err(internal)?
            .into_iter()
            .map(|row| ApprovalRef {
                id: ApprovalId::from_uuid(row.id),
                issue_id: IssueId::from_uuid(row.issue_id),
                summary: row.summary,
            })
            .collect(),
    })
}

/// A deactivated member, what the deactivation ended, and what they were responsible for.
#[derive(Debug, Serialize, JsonSchema)]
pub struct MemberDeactivated {
    /// The member, now deactivated.
    pub member: Member,
    /// How many of their personal access tokens it revoked.
    pub api_tokens_revoked: usize,
    /// How many of their connected apps and CLI sign-ins it ended.
    pub oauth_authorizations_revoked: i64,
    /// Whether it ended the person's signed-in sessions: only when this was the last
    /// organization where they are an active member. Otherwise their sessions keep working
    /// in their other organizations and this one refuses them.
    pub sessions_ended: bool,
    /// What the member was responsible for, to give to someone else.
    pub responsibilities: MemberResponsibilities,
}

pub struct MemberDeactivate;

impl Operation for MemberDeactivate {
    type Input = MemberInput;
    type Output = MemberDeactivated;

    const DEF: OperationDef = OperationDef {
        name: "member.deactivate",
        summary: "Deactivate a member",
        description: "Deactivates a member of the current organization, keeping everything \
            that names them. From the next request on, every session, personal access token, \
            connected app, and CLI sign-in of theirs is refused here, and their open change \
            streams end at the next heartbeat. Their tokens are revoked; their signed-in sessions \
            end only when this was the last organization where they are active. A deactivated \
            member cannot be made responsible, assigned, mentioned, or named as an approver. No \
            new run starts on an issue they are responsible for until someone else is made \
            responsible; a run already in an attempt finishes it. Any owner or admin decides \
            the approvals waiting on them. Answers with what they were responsible for. Owners \
            and admins only; only an owner deactivates an owner, the last active owner cannot be \
            deactivated, and nobody deactivates themselves.",
        http: HttpBinding::post("/v1/members/deactivate"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"member_id": "mem_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        if input.member_id == cx.principal().member_id() && cx.principal().team().is_none() {
            return Ok(Decision::Deny(
                "nobody deactivates themselves; ask another owner or admin".to_owned(),
            ));
        }
        may_manage(cx, input.member_id, "deactivate members").await
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let member = load(cx, input.member_id).await?;
        if member.deactivated_at.is_some() {
            return Err(Error::conflict("the member is already deactivated"));
        }
        if member.role == Role::Owner.as_str()
            && cx.tenant().active_owner_count().await.map_err(internal)? <= 1
        {
            return Err(Error::conflict(
                "the last active owner cannot be deactivated; make another member an owner first",
            ));
        }
        let by = cx.principal().member_id().uuid();
        cx.tenant()
            .set_member_deactivated(member.id, Some(by))
            .await
            .map_err(internal)?;
        let revoked = revoke_member_credentials(cx, input.member_id).await?;
        let org = cx.principal().org_id().uuid();
        let elsewhere = cx
            .tenant()
            .person_memberships(member.user_id)
            .await
            .map_err(internal)?
            .into_iter()
            .any(|membership| membership.org_id != org && !membership.deactivated);
        if !elsewhere {
            cx.tenant()
                .revoke_person_sessions(member.user_id)
                .await
                .map_err(internal)?;
        }
        let responsibilities = responsibilities(cx, input.member_id).await?;
        let member = changed(
            cx,
            input.member_id,
            format!("{} deactivated", input.member_id),
        )
        .await?;
        Ok(MemberDeactivated {
            member,
            api_tokens_revoked: revoked.api_tokens.len(),
            oauth_authorizations_revoked: revoked.oauth_authorizations,
            sessions_ended: !elsewhere,
            responsibilities,
        })
    }
}

pub struct MemberReactivate;

impl Operation for MemberReactivate {
    type Input = MemberInput;
    type Output = Member;

    const DEF: OperationDef = OperationDef {
        name: "member.reactivate",
        summary: "Reactivate a member",
        description: "Reactivates a deactivated member of the current organization: their \
            sessions work here again. The tokens their deactivation revoked stay revoked, so they \
            make new ones. Owners and admins only; only an owner reactivates an owner.",
        http: HttpBinding::post("/v1/members/reactivate"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"member_id": "mem_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        may_manage(cx, input.member_id, "reactivate members").await
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let member = load(cx, input.member_id).await?;
        if member.deactivated_at.is_none() {
            return Err(Error::conflict("the member is not deactivated"));
        }
        cx.tenant()
            .set_member_deactivated(member.id, None)
            .await
            .map_err(internal)?;
        changed(
            cx,
            input.member_id,
            format!("{} reactivated", input.member_id),
        )
        .await
    }
}

pub struct MemberResponsibilitiesGet;

impl Operation for MemberResponsibilitiesGet {
    type Input = MemberInput;
    type Output = MemberResponsibilities;

    const DEF: OperationDef = OperationDef {
        name: "member.responsibilities",
        summary: "List what a member is responsible for",
        description: "Lists what names a member and needs another member when they leave: the \
            teams they are responsible for and that report to them, the open issues they are \
            responsible for or assigned to, their live runs, their personal workers, the hiring \
            policies that name them as approver, and the pending approvals they decide. Owners \
            and admins only.",
        http: HttpBinding::get("/v1/members/{member_id}/responsibilities"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: MEMBERS_ONLY,
        example: r#"{"member_id": "mem_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(if manager(cx) {
            Decision::Allow
        } else {
            Decision::Deny("only owners and admins list a member's responsibilities".to_owned())
        })
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        load(cx, input.member_id).await?;
        responsibilities(cx, input.member_id).await
    }
}

/// A password reset link, shown once.
#[derive(Debug, Serialize, JsonSchema)]
pub struct PasswordResetLink {
    /// The member it is for.
    pub member_id: MemberId,
    /// The link's path on this instance, with the token after "#": send the instance's address
    /// followed by this path to the person. It works once, until expires_at. Making a new link
    /// for the same person ends this one.
    pub path: String,
    /// When the link stops working.
    pub expires_at: Timestamp,
}

/// What the change feed and the audit log keep of a reset link: never the token.
#[derive(Debug, Serialize)]
struct PasswordResetMade {
    member_id: MemberId,
    expires_at: Timestamp,
}

pub struct MemberPasswordReset;

impl Operation for MemberPasswordReset {
    type Input = MemberInput;
    type Output = PasswordResetLink;

    const DEF: OperationDef = OperationDef {
        name: "member.password_reset",
        summary: "Make a password reset link for a member",
        description: "Makes a link that lets a member of the current organization choose a new \
            password, for the caller to send them by hand: the instance sends no mail. The link \
            is shown once, works once, and expires after an hour; using it ends every session \
            and token of the person, everywhere. A new link for the same person ends the earlier \
            one. A person's password is theirs on the whole instance, so in every organization \
            where the person is an active member the caller must be an owner, or an admin while \
            the person is not an owner there. Owners and admins only; only an owner makes one for \
            an owner; not for a deactivated member. At most 5 links per person and 20 per caller \
            in an hour.",
        http: HttpBinding::post("/v1/members/password-reset"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"member_id": "mem_019ad6a0c3e47b2a9f1d5e8c4b7a6d31"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        may_manage(cx, input.member_id, "make password reset links").await
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let member = load(cx, input.member_id).await?;
        if member.deactivated_at.is_some() {
            return Err(Error::invalid_input(
                "the member is deactivated; reactivate them first",
            ));
        }
        let Principal::Member { user_id, .. } = cx.principal().clone() else {
            return Err(internal("a team made a password reset link"));
        };
        let caller_roles: Vec<(Uuid, String)> = cx
            .tenant()
            .person_memberships(user_id.uuid())
            .await
            .map_err(internal)?
            .into_iter()
            .filter(|membership| !membership.deactivated)
            .map(|membership| (membership.org_id, membership.role))
            .collect();
        let outside = cx
            .tenant()
            .person_memberships(member.user_id)
            .await
            .map_err(internal)?
            .into_iter()
            .filter(|membership| !membership.deactivated)
            .any(|membership| {
                let caller = caller_roles
                    .iter()
                    .find(|(org, _)| *org == membership.org_id)
                    .map(|(_, role)| role.as_str());
                !matches!(
                    (caller, membership.role.as_str()),
                    (Some("owner"), _) | (Some("admin"), "admin" | "member")
                )
            });
        if outside {
            return Err(Error::forbidden(
                "the person's password also opens an organization where you could not make this \
                 link: there you are not an owner or admin, or they are an owner and you are not; \
                 someone who could in every organization they belong to can make it",
            ));
        }
        let by = cx.principal().member_id().uuid();
        let (person, creator) = cx
            .tenant()
            .recent_password_resets(member.user_id, by)
            .await
            .map_err(internal)?;
        if person >= RESETS_PER_PERSON {
            return Err(Error::rate_limited(
                "this person already has 5 reset links from the last hour; try again later",
                3600,
            ));
        }
        if creator >= RESETS_PER_CREATOR {
            return Err(Error::rate_limited(
                "you made 20 reset links in the last hour; try again later",
                3600,
            ));
        }
        let token = format!("{PASSWORD_RESET_PREFIX}{}", credentials::random_secret());
        let expires_at = OffsetDateTime::now_utc() + PASSWORD_RESET_LIFETIME;
        cx.tenant()
            .create_password_reset(&NewPasswordReset {
                id: Uuid::now_v7(),
                user_id: member.user_id,
                token_hash: &crate::auth::token_hash(&token),
                created_by_member_id: by,
                expires_at,
            })
            .await
            .map_err(internal)?;
        let made = PasswordResetMade {
            member_id: input.member_id,
            expires_at: expires_at.into(),
        };
        cx.changed(Change::new(
            "password_reset",
            member.id,
            ChangeKind::Created,
            format!("password reset link for {}", input.member_id),
            &made,
            Audience::managers(),
        )?);
        Ok(PasswordResetLink {
            member_id: input.member_id,
            path: format!("{PASSWORD_RESET_PATH}#{token}"),
            expires_at: made.expires_at,
        })
    }
}
