//! Who sees a private project or team (IAM-4, architecture section 10.2). Owners and admins
//! see every one by role; another member sees a private one when they hold a grant on it,
//! and a team only when they also see its project. Owners and admins give and take grants.

use gremlet_core::id::{MemberId, ProjectId, TeamId};
use gremlet_core::model::Role;
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::{GrantSubject, GrantTarget};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::structure::{managers_only, sight};
use super::worker::MEMBERS_ONLY;
use crate::operation::{
    Audience, Capability, Change, ChangeKind, Cx, Decision, Effect, HttpBinding, Operation,
    OperationDef,
};
use crate::platform::internal;

/// A project or a team: exactly one of the two.
#[derive(Debug, Clone, Copy, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AccessTarget {
    /// The project's identifier.
    pub project_id: Option<ProjectId>,
    /// The team's identifier.
    pub team_id: Option<TeamId>,
}

/// The target as the database names it, once the caller is shown to see it. A project or
/// team the caller cannot see answers exactly as a missing one does.
async fn visible_target(cx: &mut Cx, target: AccessTarget) -> Result<GrantTarget> {
    let sight = sight(cx);
    let tenant = cx.tenant();
    match (target.project_id, target.team_id) {
        (Some(project), None) => tenant
            .get_project(project.uuid(), &sight)
            .await
            .map_err(internal)?
            .map(|_| GrantTarget::Project(project.uuid()))
            .ok_or_else(|| Error::not_found("no project has this id")),
        (None, Some(team)) => tenant
            .get_team(team.uuid(), &sight)
            .await
            .map_err(internal)?
            .map(|_| GrantTarget::Team(team.uuid()))
            .ok_or_else(|| Error::not_found("no team has this id")),
        _ => Err(Error::invalid_input(
            "name exactly one of project_id and team_id",
        )),
    }
}

/// A member who holds a grant.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct AccessGrant {
    /// The member's identifier.
    pub member_id: MemberId,
    /// Their name.
    pub name: String,
    /// Their role. Owners and admins see private projects and teams without a grant.
    pub role: Role,
    /// Who gave the grant, when a member did.
    pub granted_by_member_id: Option<MemberId>,
    /// When it was given.
    pub created_at: Timestamp,
}

/// A member a screen should offer ticked when it asks who keeps seeing a private project or
/// team, and why.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SuggestedGrant {
    /// The member's identifier.
    pub member_id: MemberId,
    /// Their name.
    pub name: String,
    /// Why they are named: one who answers for a team in the project, or for the managing team
    /// a private team is placed under.
    pub reason: String,
}

/// A team a grant names, whose runs read through it.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct AccessTeamGrant {
    /// The team's identifier.
    pub team_id: TeamId,
    /// Its name.
    pub name: String,
    /// Who gave the grant, when a member did.
    pub granted_by_member_id: Option<MemberId>,
    /// When it was given.
    pub created_at: Timestamp,
}

/// The members and teams granted a project or a team, and the members a screen offers ticked.
#[derive(Debug, Serialize, JsonSchema)]
pub struct AccessGrantPage {
    /// Every grant on a member, by member name.
    pub items: Vec<AccessGrant>,
    /// Every grant on a team, by team name: it opens what it names to that team's runs and to
    /// the runs of the teams above it, never to a member on their own.
    pub teams: Vec<AccessTeamGrant>,
    /// The members a screen should start ticked, because losing access would take from them a
    /// team they answer for. Nothing is granted until someone adds it: the entry point to
    /// access is always a person's explicit act, never a placement.
    pub suggested: Vec<SuggestedGrant>,
}

async fn grants(cx: &mut Cx, target: GrantTarget) -> Result<AccessGrantPage> {
    let items = cx
        .tenant()
        .list_access_grants(target)
        .await
        .map_err(internal)?
        .into_iter()
        .map(|row| {
            Ok(AccessGrant {
                member_id: MemberId::from_uuid(row.member_id),
                name: row.name,
                role: row.role.parse().map_err(internal)?,
                granted_by_member_id: row.granted_by_member_id.map(MemberId::from_uuid),
                created_at: row.created_at.into(),
            })
        })
        .collect::<Result<_>>()?;
    let teams = cx
        .tenant()
        .list_team_access_grants(target)
        .await
        .map_err(internal)?
        .into_iter()
        .map(|row| AccessTeamGrant {
            team_id: TeamId::from_uuid(row.team_id),
            name: row.name,
            granted_by_member_id: row.granted_by_member_id.map(MemberId::from_uuid),
            created_at: row.created_at.into(),
        })
        .collect();
    let suggested = cx
        .tenant()
        .suggested_access_grants(target)
        .await
        .map_err(internal)?
        .into_iter()
        .map(|row| SuggestedGrant {
            member_id: MemberId::from_uuid(row.member_id),
            name: row.name,
            reason: row.reason,
        })
        .collect();
    Ok(AccessGrantPage {
        items,
        teams,
        suggested,
    })
}

fn changed(cx: &mut Cx, target: AccessTarget, subject: &str, kind: ChangeKind) -> Result<()> {
    let label = match kind {
        ChangeKind::Deleted => format!("access of {subject} removed"),
        _ => format!("access given to {subject}"),
    };
    let (id, audience) = match (target.project_id, target.team_id) {
        (Some(project), _) => (project.uuid(), Audience::project(project)),
        (None, Some(team)) => (team.uuid(), Audience::team(team)),
        (None, None) => return Err(internal("a grant names a project or a team")),
    };
    cx.changed(Change::new(
        "access_grant",
        id,
        kind,
        label,
        &serde_json::json!({
            "project_id": target.project_id,
            "team_id": target.team_id,
            "subject": subject,
        }),
        audience,
    )?);
    Ok(())
}

pub struct AccessGrantList;

impl Operation for AccessGrantList {
    type Input = AccessTarget;
    type Output = AccessGrantPage;

    const DEF: OperationDef = OperationDef {
        name: "access_grant.list",
        summary: "List who has access to a project or team",
        description: "Lists the members and the teams granted a private project or team, by \
            name, and the members a screen should offer ticked: for a project, whoever answers \
            for a team in it, and for a team, whoever answers for the managing team above it, \
            each with the reason. A grant on a team opens what it names to that team's runs and \
            to the runs of the teams below it, and to no member on their own. Owners and admins \
            see every private project and team without a grant. A project or team the caller \
            cannot see is not found.",
        http: HttpBinding::get("/v1/access-grants"),
        capability: Capability::Projects,
        effect: Effect::Read,
        exposure: MEMBERS_ONLY,
        example: r#"{"project_id": "prj_019ad6a0c3e47b2a9f1d5e8c4b7a6d31"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let target = visible_target(cx, input).await?;
        grants(cx, target).await
    }
}

/// The project or team, and who the grant is for: a member, or a team whose runs it opens.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AccessGrantChangeInput {
    /// The project's identifier, or null with team_id.
    pub project_id: Option<ProjectId>,
    /// The team's identifier, or null with project_id.
    pub team_id: Option<TeamId>,
    /// The member's identifier, or null with subject_team_id.
    pub member_id: Option<MemberId>,
    /// The team whose runs read what the grant names, and the runs of the teams above it, or
    /// null with member_id.
    pub subject_team_id: Option<TeamId>,
}

impl AccessGrantChangeInput {
    fn target(&self) -> AccessTarget {
        AccessTarget {
            project_id: self.project_id,
            team_id: self.team_id,
        }
    }

    /// The grant's subject, with the name the change feed calls it by.
    async fn subject(&self, cx: &mut Cx) -> Result<(GrantSubject, String)> {
        let sight = sight(cx);
        let tenant = cx.tenant();
        match (self.member_id, self.subject_team_id) {
            (Some(member), None) => {
                tenant
                    .member_by_id(member.uuid())
                    .await
                    .map_err(internal)?
                    .ok_or_else(|| Error::not_found("no member has this identifier"))?;
                Ok((GrantSubject::Member(member.uuid()), member.to_string()))
            }
            (None, Some(team)) => {
                let row = tenant
                    .get_team(team.uuid(), &sight)
                    .await
                    .map_err(internal)?
                    .ok_or_else(|| Error::not_found("no team has this id"))?;
                Ok((GrantSubject::Team(team.uuid()), row.name))
            }
            _ => Err(Error::invalid_input(
                "name exactly one of member_id and subject_team_id",
            )),
        }
    }
}

pub struct AccessGrantAdd;

impl Operation for AccessGrantAdd {
    type Input = AccessGrantChangeInput;
    type Output = AccessGrantPage;

    const DEF: OperationDef = OperationDef {
        name: "access_grant.add",
        summary: "Give a member or a team access to a private project or team",
        description: "Lets a member see a private project or team, or lets a team's runs read \
            it. A grant on a team counts only while the member also sees its project. A grant \
            to a team opens what it names to that team's runs and to the runs of the teams \
            below it, and to no member on their own. Give exactly one of member_id and \
            subject_team_id. Giving a grant twice changes nothing. Owners and admins only. \
            Returns every grant on the project or team.",
        http: HttpBinding::post("/v1/access-grants"),
        capability: Capability::Projects,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"project_id": "prj_019ad6a0c3e47b2a9f1d5e8c4b7a6d31", "member_id": "mem_019ad6a0c3e47b2a9f1d5e8c4b7a6d32"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(
            cx,
            Capability::Projects,
            "give access to private projects and teams",
        ))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let target = visible_target(cx, input.target()).await?;
        let (subject, name) = input.subject(cx).await?;
        let granter = cx.principal().member_id();
        if cx
            .tenant()
            .add_access_grant(target, subject, Some(granter.uuid()))
            .await
            .map_err(internal)?
        {
            changed(cx, input.target(), &name, ChangeKind::Created)?;
        }
        grants(cx, target).await
    }
}

pub struct AccessGrantRemove;

impl Operation for AccessGrantRemove {
    type Input = AccessGrantChangeInput;
    type Output = AccessGrantPage;

    const DEF: OperationDef = OperationDef {
        name: "access_grant.remove",
        summary: "Take a member's or a team's access to a private project or team away",
        description: "Removes a member's or a team's grant on a private project or team; from \
            the next request the member no longer sees it unless they are an owner or an admin, \
            and the team's runs no longer read it. Give exactly one of member_id and \
            subject_team_id. Removing a grant that does not exist changes nothing. Owners and \
            admins only. Returns every grant left on the project or team.",
        http: HttpBinding::post("/v1/access-grants/remove"),
        capability: Capability::Projects,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"project_id": "prj_019ad6a0c3e47b2a9f1d5e8c4b7a6d31", "member_id": "mem_019ad6a0c3e47b2a9f1d5e8c4b7a6d32"}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(
            cx,
            Capability::Projects,
            "take access to private projects and teams away",
        ))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let target = visible_target(cx, input.target()).await?;
        let (subject, name) = input.subject(cx).await?;
        if cx
            .tenant()
            .remove_access_grant(target, subject)
            .await
            .map_err(internal)?
        {
            changed(cx, input.target(), &name, ChangeKind::Deleted)?;
            // Only a member loses sight of anything when a grant goes: a team's runs read
            // through its sight and receive no feed of their own.
            if let Some(member) = input.member_id {
                cx.changed(match (input.project_id, input.team_id) {
                    (Some(project), _) => Change::removed(
                        "project",
                        project.uuid(),
                        project,
                        Audience::lost_project(Some(member), project),
                    )?,
                    (None, Some(team)) => Change::removed(
                        "team",
                        team.uuid(),
                        team,
                        Audience::lost_team(Some(member), team),
                    )?,
                    (None, None) => return Err(internal("a grant names a project or a team")),
                });
            }
        }
        grants(cx, target).await
    }
}
