//! A project's intake and routing rules as settings, sending an issue back to intake, and the
//! record of how an issue was assigned (D68, architecture section 5.2).

use std::collections::BTreeMap;

use gremlet_core::id::{CommentId, IssueId, MemberId, ProjectId, TeamId};
use gremlet_core::model::StatusType;
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::{AssignmentRow, IssueChanges, IssueRow, NewAssignment, NewComment, Tenant};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::issue::{
    COMMENT_MAX_CHARS, Comment, Issue, assignable_team, changed, find_row, labels, report,
    under_pause_of_another_team,
};
use super::project::load_project;
use super::structure::{managers_only, required};
use crate::intake::{self, Actor, Routing};
use crate::operation::{
    Capability, Change, ChangeKind, Cx, Decision, Effect, Exposure, HttpBinding, Operation,
    OperationDef,
};
use crate::orchestration::{self, Routed};
use crate::platform::internal;

const MAX_RULES: usize = 50;
const MAX_RULE_LABELS: usize = 20;

/// How an assignment was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AssignedHow {
    /// A person assigned or unassigned it.
    Person,
    /// A team assigned or unassigned it through its toolset.
    Team,
    /// A routing rule of the project matched one of its labels.
    Rule,
    /// No rule matched, so it went to the project's intake team.
    Intake,
    /// The team it was with sent it back to intake, with a comment saying why.
    SendBack,
}

/// One change of an issue's assignee, and how it was made.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Assignment {
    /// The team the issue went to. Null, with a null member, when it was unassigned.
    pub team_id: Option<TeamId>,
    /// The member the issue went to.
    pub member_id: Option<MemberId>,
    /// How the assignment was made.
    pub how: AssignedHow,
    /// For `rule`: the rule's position when it matched, from 1.
    pub rule_position: Option<i32>,
    /// For `rule`: the rule's labels when it matched.
    pub rule_labels: Option<Vec<String>>,
    /// The member who made it: for `person`, and a send-back by a person.
    pub by_member_id: Option<MemberId>,
    /// The team that made it: for `team`, and a send-back by a team.
    pub by_team_id: Option<TeamId>,
    /// For `send_back`: the comment saying why.
    pub comment_id: Option<CommentId>,
    /// When it was made.
    pub created_at: Timestamp,
}

impl Assignment {
    pub(super) fn from_row(row: AssignmentRow) -> Result<Self> {
        let how = match row.how.as_str() {
            "person" => AssignedHow::Person,
            "team" => AssignedHow::Team,
            "rule" => AssignedHow::Rule,
            "intake" => AssignedHow::Intake,
            "send_back" => AssignedHow::SendBack,
            other => return Err(internal(format!("an assignment made by {other}"))),
        };
        Ok(Self {
            team_id: row.team_id.map(TeamId::from_uuid),
            member_id: row.member_id.map(MemberId::from_uuid),
            how,
            rule_position: row.rule_position,
            rule_labels: row.rule_labels,
            by_member_id: row.actor_member_id.map(MemberId::from_uuid),
            by_team_id: row.actor_team_id.map(TeamId::from_uuid),
            comment_id: row.comment_id.map(CommentId::from_uuid),
            created_at: row.created_at.into(),
        })
    }
}

/// What the issue view adds for routing: how each issue's current assignment was made, and the
/// statement an unassigned, ready issue carries when routing can start nothing.
pub(super) async fn routing_of(
    tenant: &mut Tenant,
    rows: &[IssueRow],
) -> Result<BTreeMap<Uuid, (Option<Assignment>, Option<String>)>> {
    let ids: Vec<_> = rows.iter().map(|row| row.id).collect();
    let mut latest: BTreeMap<Uuid, Assignment> = BTreeMap::new();
    for row in tenant.latest_assignments(&ids).await.map_err(internal)? {
        latest.insert(row.issue_id, Assignment::from_row(row)?);
    }
    let waiting = |row: &IssueRow| {
        row.assignee_team_id.is_none()
            && row.assignee_member_id.is_none()
            && intake::ready(&row.status)
    };
    let mut projects: Vec<_> = rows
        .iter()
        .filter(|row| waiting(row))
        .map(|row| row.project_id)
        .collect();
    projects.sort();
    projects.dedup();
    let (intakes, rules) = if projects.is_empty() {
        (Vec::new(), Vec::new())
    } else {
        (
            tenant.project_intakes(&projects).await.map_err(internal)?,
            tenant.routing_rules(&projects).await.map_err(internal)?,
        )
    };
    Ok(rows
        .iter()
        .map(|row| {
            let unrouted = waiting(row).then(|| {
                let own: Vec<_> = rules
                    .iter()
                    .filter(|rule| rule.project_id == row.project_id)
                    .cloned()
                    .collect();
                let project_intake = intakes
                    .iter()
                    .find(|intake| intake.project_id == row.project_id);
                intake::decide(project_intake, &own, &row.labels) == Routing::Unrouted
            });
            (
                row.id,
                (
                    latest.remove(&row.id),
                    unrouted
                        .unwrap_or(false)
                        .then(|| intake::UNROUTED.to_owned()),
                ),
            )
        })
        .collect())
}

/// A routing rule: an issue carrying any of its labels goes to its team.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoutingRule {
    /// The labels, 1 to 20. An issue carrying any of them matches, ignoring case.
    pub labels: Vec<String>,
    /// The team of the project that gets a matching issue.
    pub team_id: TeamId,
}

/// A project's intake: where a ready issue without an assignee goes.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ProjectIntake {
    /// The project.
    pub project_id: ProjectId,
    /// The team that gets an issue no rule matches. Its lead routes it on. Null: none.
    pub intake_team_id: Option<TeamId>,
    /// The routing rules in order: the first that matches assigns the issue.
    pub rules: Vec<RoutingRule>,
}

async fn load_intake(cx: &mut Cx, project_id: ProjectId) -> Result<ProjectIntake> {
    load_project(cx, project_id).await?;
    let ids = [project_id.uuid()];
    let intake_team_id = cx
        .tenant()
        .project_intakes(&ids)
        .await
        .map_err(internal)?
        .pop()
        .and_then(|row| row.intake_team_id)
        .map(TeamId::from_uuid);
    let rules = cx
        .tenant()
        .routing_rules(&ids)
        .await
        .map_err(internal)?
        .into_iter()
        .map(|rule| RoutingRule {
            labels: rule.labels,
            team_id: TeamId::from_uuid(rule.team_id),
        })
        .collect();
    Ok(ProjectIntake {
        project_id,
        intake_team_id,
        rules,
    })
}

/// The project whose intake to read.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectIntakeGetInput {
    /// The project's identifier.
    pub project_id: ProjectId,
}

pub struct ProjectIntakeGet;

impl Operation for ProjectIntakeGet {
    type Input = ProjectIntakeGetInput;
    type Output = ProjectIntake;

    const DEF: OperationDef = OperationDef {
        name: "project_intake.get",
        summary: "Get a project's intake and routing rules",
        description: "Returns a project's intake team and its routing rules in order. A ready \
            issue without an assignee goes to the team of the first rule that matches one of its \
            labels, else to the intake team. A project with neither routes nothing.",
        http: HttpBinding::get("/v1/projects/{project_id}/intake"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"project_id": "prj_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        load_intake(cx, input.project_id).await
    }
}

/// A project's intake team and routing rules, replacing the ones it has.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectIntakeSetInput {
    /// The project's identifier.
    pub project_id: ProjectId,
    /// The intake team: one of the project's teams, not archived. Null or left out: none.
    pub intake_team_id: Option<TeamId>,
    /// The routing rules in order, at most 50. Left out: none.
    #[serde(default)]
    pub rules: Vec<RoutingRule>,
}

pub struct ProjectIntakeSet;

impl Operation for ProjectIntakeSet {
    type Input = ProjectIntakeSetInput;
    type Output = ProjectIntake;

    const DEF: OperationDef = OperationDef {
        name: "project_intake.set",
        summary: "Set a project's intake and routing rules",
        description: "Replaces a project's intake team and its ordered routing rules and returns \
            them. Every team must be one of the project's and not archived; a rule lists 1 to 20 \
            labels and matches an issue carrying any of them. From then on, an issue of the \
            project that becomes ready without an assignee is assigned at once: to the team of the \
            first matching rule, else to the intake team, whose lead routes it on. Issues already \
            waiting are not routed by this call. Owners, admins, and teams granted projects.manage.",
        http: HttpBinding::post("/v1/projects/{project_id}/intake"),
        capability: Capability::Projects,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"project_id": "prj_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "intake_team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d31", "rules": [{"labels": ["frontend"], "team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d32"}]}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(managers_only(
            cx,
            Self::DEF.capability,
            "set a project's intake",
        ))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let project = load_project(cx, input.project_id).await?;
        if input.rules.len() > MAX_RULES {
            return Err(Error::invalid_input(format!("rules: at most {MAX_RULES}")));
        }
        let teams = input
            .intake_team_id
            .into_iter()
            .chain(input.rules.iter().map(|rule| rule.team_id));
        for team in teams.collect::<Vec<_>>() {
            if assignable_team(cx, team).await?.project_id != project.id.uuid() {
                return Err(Error::invalid_input(format!(
                    "the team {team} works in another project"
                )));
            }
        }
        let mut rules = Vec::with_capacity(input.rules.len());
        for rule in input.rules {
            let names = labels(rule.labels)?;
            if names.is_empty() || names.len() > MAX_RULE_LABELS {
                return Err(Error::invalid_input(format!(
                    "a rule lists 1 to {MAX_RULE_LABELS} labels"
                )));
            }
            rules.push((names, rule.team_id.uuid()));
        }
        cx.tenant()
            .set_project_intake(
                project.id.uuid(),
                input.intake_team_id.map(TeamId::uuid),
                &rules,
            )
            .await
            .map_err(internal)?;
        let intake = load_intake(cx, input.project_id).await?;
        cx.changed(
            Change::new(
                "project_intake",
                project.id.uuid(),
                ChangeKind::Updated,
                format!("intake of {}", project.key),
                &intake,
            )?
            .in_project(input.project_id),
        );
        Ok(intake)
    }
}

/// The issue to send back, and why.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IssueSendBackInput {
    /// The issue's identifier (iss_…) or a key it has had.
    pub issue: String,
    /// Why the issue is not this team's: posted on the issue and given to the intake lead.
    pub comment: String,
}

pub struct IssueSendBack;

impl Operation for IssueSendBack {
    type Input = IssueSendBackInput;
    type Output = Issue;

    const DEF: OperationDef = OperationDef {
        name: "issue.send_back",
        summary: "Send an issue back to its project's intake",
        description: "Sends an issue that is not the assigned team's work back to its project's \
            intake team, with a comment saying why, and returns it. The comment is posted on the \
            issue, the issue is assigned to the intake team, which stops the current team's run, \
            and the intake lead gets the comment and routes the issue again. A team sends back \
            only an issue assigned to it, and not one that another team paused unless it placed the \
            pause or manages the team that did. Refused when the project has no intake team, the issue \
            is already with it, or the issue is closed.",
        http: HttpBinding::post("/v1/issues/{issue}/send_back"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"issue": "iss_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "comment": "This is a billing question, not frontend work."}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        let Some(team) = cx.principal().team().map(|caller| caller.team_id.uuid()) else {
            return Ok(Decision::Allow);
        };
        let paused = under_pause_of_another_team(cx, &input.issue).await?;
        if matches!(paused, Decision::Deny(_)) {
            return Ok(paused);
        }
        let assigned = find_row(cx, &input.issue)
            .await
            .map(|row| row.assignee_team_id == Some(team))
            .unwrap_or(true);
        Ok(if assigned {
            Decision::Allow
        } else {
            Decision::Deny("a team sends back only an issue assigned to it".to_owned())
        })
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let body = required("comment", &input.comment, COMMENT_MAX_CHARS)?;
        let row = find_row(cx, &input.issue).await?;
        if row.closed_at.is_some()
            || row
                .status
                .parse::<gremlet_core::model::IssueStatus>()
                .is_ok_and(|status| status.status_type() == StatusType::Closed)
        {
            return Err(Error::conflict("a closed issue is not sent back"));
        }
        let intake_team = cx
            .tenant()
            .project_intakes(&[row.project_id])
            .await
            .map_err(internal)?
            .pop()
            .filter(|intake| !intake.intake_team_archived)
            .and_then(|intake| intake.intake_team_id)
            .ok_or_else(|| Error::conflict("the issue's project has no intake team"))?;
        if row.assignee_team_id == Some(intake_team) {
            return Err(Error::conflict("the issue is already with the intake team"));
        }
        let by = Actor::of(cx);
        let agent = cx.principal().team().map(|caller| caller.agent_id.uuid());
        let member = cx.principal().member_id().uuid();
        let inserted = cx
            .tenant()
            .insert_comment(&NewComment {
                id: CommentId::new().uuid(),
                issue_id: row.id,
                author_member_id: agent.is_none().then_some(member),
                author_agent_id: agent,
                body,
                delivery: "trigger",
                client_key: None,
                mentions: &[],
            })
            .await
            .map_err(internal)?;
        cx.tenant()
            .update_issue(
                row.id,
                &IssueChanges {
                    assignee: Some((Some(intake_team), None)),
                    ..IssueChanges::default()
                },
            )
            .await
            .map_err(internal)?;
        cx.tenant()
            .record_assignment(&NewAssignment {
                issue_id: row.id,
                team_id: Some(intake_team),
                member_id: None,
                how: "send_back",
                rule: None,
                actor_member_id: by.member,
                actor_team_id: by.team,
                comment_id: Some(inserted.id),
            })
            .await
            .map_err(internal)?;
        let mut changes = Vec::new();
        orchestration::assigned(
            cx.tenant(),
            &mut changes,
            row.id,
            row.assignee_team_id,
            Some(intake_team),
            agent.is_none().then_some(member),
            Some(Routed {
                how: "send_back",
                comment_id: Some(inserted.id),
            }),
        )
        .await?;
        report(cx, changes);
        Comment::from_row(inserted)?.changed(cx, ChangeKind::Created)?;
        changed(cx, IssueId::from_uuid(row.id), ChangeKind::Updated).await
    }
}

/// The issue whose assignments to list.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IssueAssignmentsInput {
    /// The issue's identifier (iss_…) or a key it has had.
    pub issue: String,
}

/// An issue's assignments, newest first.
#[derive(Debug, Serialize, JsonSchema)]
pub struct AssignmentList {
    /// Every change of the issue's assignee and how it was made, newest first.
    pub items: Vec<Assignment>,
}

pub struct IssueAssignments;

impl Operation for IssueAssignments {
    type Input = IssueAssignmentsInput;
    type Output = AssignmentList;

    const DEF: OperationDef = OperationDef {
        name: "issue.assignments",
        summary: "List how an issue was assigned",
        description: "Lists every change of an issue's assignee, newest first, with how it was \
            made: by a person, by a team, by a routing rule (its position and labels then), to \
            the project's intake team, or by a send-back to intake with its comment.",
        http: HttpBinding::get("/v1/issues/{issue}/assignments"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"issue": "iss_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let row = find_row(cx, &input.issue).await?;
        let items = cx
            .tenant()
            .issue_assignments(row.id)
            .await
            .map_err(internal)?
            .into_iter()
            .map(Assignment::from_row)
            .collect::<Result<_>>()?;
        Ok(AssignmentList { items })
    }
}
