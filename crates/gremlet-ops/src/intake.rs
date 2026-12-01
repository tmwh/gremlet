//! Project intake and routing rules (D68, architecture section 5.2). An issue that becomes ready
//! for work without an assignee is assigned by the first routing rule of its project that matches
//! one of its labels, or else to the project's intake team, as an ordinary assignment. A project
//! with neither routes nothing, as before.

use gremlet_core::Result;
use gremlet_core::model::{IssueStatus, StatusType};
use gremlet_db::{IntakeRow, IssueChanges, NewAssignment, RoutingRuleRow, Tenant};
use uuid::Uuid;

use crate::operation::{Change, Cx};
use crate::orchestration::{Routed, assigned};
use crate::platform::internal;
use gremlet_db::Sight;

/// The statement an unassigned issue carries when routing can start nothing: the project has
/// routing rules, none matches, and it has no intake team (D68, point 8).
pub(crate) const UNROUTED: &str = "No routing rule matches this issue and the project has no \
    intake team, so nothing will start. Assign it, or set the project's intake (owners and admins).";

/// Whether an issue in this status is ready for work: open and out of the backlog.
pub(crate) fn ready(status: &str) -> bool {
    status.parse::<IssueStatus>().is_ok_and(|status| {
        status != IssueStatus::Backlog && status.status_type() == StatusType::Open
    })
}

/// Who changed an assignment: a team through its toolset, else a person.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Actor {
    pub how: &'static str,
    pub member: Option<Uuid>,
    pub team: Option<Uuid>,
}

impl Actor {
    pub(crate) fn of(cx: &Cx) -> Self {
        match cx.principal().team() {
            Some(caller) => Self {
                how: "team",
                member: None,
                team: Some(caller.team_id.uuid()),
            },
            None => Self {
                how: "person",
                member: Some(cx.principal().member_id().uuid()),
                team: None,
            },
        }
    }
}

/// Records that a person or a team set an issue's assignee (D68, point 7).
pub(crate) async fn record(
    tenant: &mut Tenant,
    issue_id: Uuid,
    team: Option<Uuid>,
    member: Option<Uuid>,
    actor: Actor,
) -> Result<()> {
    tenant
        .record_assignment(&NewAssignment {
            issue_id,
            team_id: team,
            member_id: member,
            how: actor.how,
            rule: None,
            actor_member_id: actor.member,
            actor_team_id: actor.team,
            comment_id: None,
        })
        .await
        .map_err(internal)
}

/// Routes the issue if it is ready and has no assignee: the moment it is created so, leaves the
/// backlog or a closed status, or moves into another project (D68, point 3).
pub(crate) async fn route_if_ready(
    tenant: &mut Tenant,
    changes: &mut Vec<Change>,
    issue_id: Uuid,
) -> Result<()> {
    let Some(row) = tenant
        .get_issue(issue_id, Uuid::nil(), &Sight::all())
        .await
        .map_err(internal)?
    else {
        return Ok(());
    };
    if row.assignee_team_id.is_some() || row.assignee_member_id.is_some() || !ready(&row.status) {
        return Ok(());
    }
    route(tenant, changes, issue_id, row.project_id).await
}

/// The paragraph that opens the input of an intake team's lead for an issue that came through
/// intake or was sent back to it: the standing instruction of D68, point 5.
pub(crate) const INTAKE_NOTE: &str = "This issue came to your team through the project's intake. \
    Route it first: reassign it to the team of the project whose work it is, or split it into \
    sub-issues for several teams, or do it yourself if it is your team's kind of work.";

/// Whether an assignment trigger came through intake: routed to the intake team, or sent back.
pub(crate) fn through_intake(payload: &serde_json::Value) -> bool {
    matches!(
        payload.get("routing").and_then(serde_json::Value::as_str),
        Some("intake" | "send_back")
    )
}

/// The input section of an assignment that came through intake: the routing instruction, the
/// issue, and the reason it was sent back, if it was.
pub(crate) fn lead_input(issue: &str, sent_back: Option<&str>) -> String {
    let mut text = format!("{INTAKE_NOTE}\n\n{}", issue.trim_end());
    if let Some(reason) = sent_back {
        text.push_str("\n\nSent back to intake: ");
        text.push_str(reason);
    }
    text
}

/// Where routing sends an issue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Routing {
    /// The project has neither routing rules nor an intake team: nothing is routed, as before.
    Off,
    /// The project has rules, none matches, and it has no intake team.
    Unrouted,
    /// The first matching rule's team, with the rule's position and labels.
    Rule {
        team_id: Uuid,
        position: i32,
        labels: Vec<String>,
    },
    /// The intake team.
    Intake(Uuid),
}

/// Decides where an issue with these labels goes, from its project's intake and rules in order.
/// A rule or an intake team whose team is archived is passed over.
pub(crate) fn decide(
    intake: Option<&IntakeRow>,
    rules: &[RoutingRuleRow],
    labels: &[String],
) -> Routing {
    let matched = rules
        .iter()
        .filter(|rule| !rule.team_archived)
        .find(|rule| {
            rule.labels.iter().any(|wanted| {
                labels
                    .iter()
                    .any(|label| label.eq_ignore_ascii_case(wanted))
            })
        });
    if let Some(rule) = matched {
        return Routing::Rule {
            team_id: rule.team_id,
            position: rule.position,
            labels: rule.labels.clone(),
        };
    }
    match intake
        .filter(|intake| !intake.intake_team_archived)
        .and_then(|intake| intake.intake_team_id)
    {
        Some(team) => Routing::Intake(team),
        None if rules.is_empty() => Routing::Off,
        None => Routing::Unrouted,
    }
}

/// Where routing sends an issue of this project with these labels.
pub(crate) async fn routing(
    tenant: &mut Tenant,
    project_id: Uuid,
    labels: &[String],
) -> Result<Routing> {
    let intake = tenant
        .project_intakes(&[project_id])
        .await
        .map_err(internal)?
        .pop();
    let rules = tenant
        .routing_rules(&[project_id])
        .await
        .map_err(internal)?;
    Ok(decide(intake.as_ref(), &rules, labels))
}

/// Routes a ready issue that has no assignee: assigns it to the team routing chooses, records how,
/// and gives that team the assignment trigger. Nothing happens when routing chooses no team.
pub(crate) async fn route(
    tenant: &mut Tenant,
    changes: &mut Vec<Change>,
    issue_id: Uuid,
    project_id: Uuid,
) -> Result<()> {
    let labels = tenant.issue_label_names(issue_id).await.map_err(internal)?;
    let (team, how, rule) = match routing(tenant, project_id, &labels).await? {
        Routing::Off | Routing::Unrouted => return Ok(()),
        Routing::Rule {
            team_id,
            position,
            labels,
        } => (team_id, "rule", Some((position, labels))),
        Routing::Intake(team) => (team, "intake", None),
    };
    tenant
        .update_issue(
            issue_id,
            &IssueChanges {
                assignee: Some((Some(team), None)),
                ..IssueChanges::default()
            },
        )
        .await
        .map_err(internal)?;
    tenant
        .record_assignment(&NewAssignment {
            issue_id,
            team_id: Some(team),
            member_id: None,
            how,
            rule: rule
                .as_ref()
                .map(|(position, labels)| (*position, labels.as_slice())),
            actor_member_id: None,
            actor_team_id: None,
            comment_id: None,
        })
        .await
        .map_err(internal)?;
    assigned(
        tenant,
        changes,
        issue_id,
        None,
        Some(team),
        None,
        Some(Routed {
            how,
            comment_id: None,
        }),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(position: i32, labels: &[&str], team: Uuid, archived: bool) -> RoutingRuleRow {
        RoutingRuleRow {
            project_id: Uuid::nil(),
            position,
            labels: labels.iter().map(|label| (*label).to_owned()).collect(),
            team_id: team,
            team_archived: archived,
        }
    }

    fn intake(team: Option<Uuid>, archived: bool) -> IntakeRow {
        IntakeRow {
            project_id: Uuid::nil(),
            intake_team_id: team,
            intake_team_archived: archived,
        }
    }

    #[test]
    fn the_first_matching_rule_wins_then_the_intake_team() {
        let (web, docs, front) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
        let rules = [
            rule(1, &["frontend"], web, false),
            rule(2, &["docs", "Frontend"], docs, false),
        ];
        let labels =
            |names: &[&str]| -> Vec<String> { names.iter().map(|n| (*n).to_owned()).collect() };
        assert!(matches!(
            decide(Some(&intake(Some(front), false)), &rules, &labels(&["FRONTEND", "docs"])),
            Routing::Rule { team_id, position: 1, .. } if team_id == web
        ));
        assert!(matches!(
            decide(None, &rules, &labels(&["docs"])),
            Routing::Rule { team_id, position: 2, .. } if team_id == docs
        ));
        assert_eq!(
            decide(Some(&intake(Some(front), false)), &rules, &labels(&["bug"])),
            Routing::Intake(front)
        );
        assert_eq!(decide(None, &rules, &labels(&["bug"])), Routing::Unrouted);
        assert_eq!(
            decide(Some(&intake(None, false)), &[], &labels(&["bug"])),
            Routing::Off
        );
    }

    #[test]
    fn the_intake_lead_is_told_to_route_first_and_why_an_issue_came_back() {
        let routed = serde_json::json!({ "team_id": "team_x", "routing": "intake" });
        assert!(through_intake(&routed));
        assert!(through_intake(
            &serde_json::json!({ "routing": "send_back" })
        ));
        assert!(!through_intake(&serde_json::json!({ "routing": "rule" })));
        assert!(!through_intake(&serde_json::json!({ "team_id": "team_x" })));
        let text = lead_input("Fix the invoice total\n\nIt is off by one.\n", None);
        assert!(text.starts_with(INTAKE_NOTE));
        assert!(text.ends_with("It is off by one."));
        let back = lead_input("Fix the invoice total", Some("This is billing work."));
        assert!(back.ends_with("Sent back to intake: This is billing work."));
    }

    #[test]
    fn an_archived_team_is_passed_over() {
        let (old, intake_team) = (Uuid::now_v7(), Uuid::now_v7());
        let rules = [rule(1, &["frontend"], old, true)];
        let labels = vec!["frontend".to_owned()];
        assert_eq!(
            decide(Some(&intake(Some(intake_team), false)), &rules, &labels),
            Routing::Intake(intake_team)
        );
        assert_eq!(
            decide(Some(&intake(Some(intake_team), true)), &rules, &labels),
            Routing::Unrouted
        );
    }
}
