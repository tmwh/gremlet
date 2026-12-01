//! A project's intake and routing rules, and the record of how each issue was assigned (D68).

use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Error, Tenant};

/// A routing rule, with whether its team is archived.
#[derive(Debug, Clone, PartialEq)]
pub struct RoutingRuleRow {
    pub project_id: Uuid,
    pub position: i32,
    pub labels: Vec<String>,
    pub team_id: Uuid,
    pub team_archived: bool,
}

/// A project's intake team, with whether it is archived.
#[derive(Debug, Clone, PartialEq)]
pub struct IntakeRow {
    pub project_id: Uuid,
    pub intake_team_id: Option<Uuid>,
    pub intake_team_archived: bool,
}

/// A change of an issue's assignee.
#[derive(Debug, Clone)]
pub struct NewAssignment<'a> {
    pub issue_id: Uuid,
    pub team_id: Option<Uuid>,
    pub member_id: Option<Uuid>,
    /// `person`, `team`, `rule`, `intake`, or `send_back`.
    pub how: &'a str,
    /// The rule's position and labels, for `rule`.
    pub rule: Option<(i32, &'a [String])>,
    pub actor_member_id: Option<Uuid>,
    pub actor_team_id: Option<Uuid>,
    pub comment_id: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AssignmentRow {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub team_id: Option<Uuid>,
    pub member_id: Option<Uuid>,
    pub how: String,
    pub rule_position: Option<i32>,
    pub rule_labels: Option<Vec<String>>,
    pub actor_member_id: Option<Uuid>,
    pub actor_team_id: Option<Uuid>,
    pub comment_id: Option<Uuid>,
    pub created_at: OffsetDateTime,
}

impl Tenant {
    /// The intake teams of these projects. A project the organization does not have is left out.
    pub async fn project_intakes(&mut self, project_ids: &[Uuid]) -> Result<Vec<IntakeRow>, Error> {
        sqlx::query_as!(
            IntakeRow,
            r#"
            SELECT p.id AS "project_id!", p.intake_team_id,
                coalesce(t.archived_at IS NOT NULL, false) AS "intake_team_archived!"
            FROM project p
            LEFT JOIN team t ON t.id = p.intake_team_id
            WHERE p.id = ANY($1)
            "#,
            project_ids,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The routing rules of these projects, each project's in order.
    pub async fn routing_rules(
        &mut self,
        project_ids: &[Uuid],
    ) -> Result<Vec<RoutingRuleRow>, Error> {
        sqlx::query_as!(
            RoutingRuleRow,
            r#"
            SELECT r.project_id, r.position, r.labels, r.team_id,
                t.archived_at IS NOT NULL AS "team_archived!"
            FROM routing_rule r
            JOIN team t ON t.id = r.team_id
            WHERE r.project_id = ANY($1)
            ORDER BY r.project_id, r.position
            "#,
            project_ids,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Replaces a project's intake team and routing rules. Each rule is its labels and its team,
    /// in order.
    pub async fn set_project_intake(
        &mut self,
        project_id: Uuid,
        intake_team_id: Option<Uuid>,
        rules: &[(Vec<String>, Uuid)],
    ) -> Result<(), Error> {
        sqlx::query!(
            "UPDATE project SET intake_team_id = $2, updated_at = now() WHERE id = $1",
            project_id,
            intake_team_id,
        )
        .execute(self.conn())
        .await?;
        sqlx::query!("DELETE FROM routing_rule WHERE project_id = $1", project_id)
            .execute(self.conn())
            .await?;
        let org_id = self.org_id;
        for ((labels, team_id), position) in rules.iter().zip(1..) {
            sqlx::query!(
                r#"
                INSERT INTO routing_rule (id, org_id, project_id, position, labels, team_id)
                VALUES ($1, $2, $3, $4, $5, $6)
                "#,
                Uuid::now_v7(),
                org_id,
                project_id,
                position,
                labels,
                team_id,
            )
            .execute(self.conn())
            .await?;
        }
        Ok(())
    }

    /// The labels of an issue, by name.
    pub async fn issue_label_names(&mut self, issue_id: Uuid) -> Result<Vec<String>, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT l.name FROM issue_label il JOIN label l ON l.id = il.label_id
            WHERE il.issue_id = $1 ORDER BY lower(l.name)
            "#,
            issue_id,
        )
        .fetch_all(self.conn())
        .await
    }

    pub async fn record_assignment(&mut self, new: &NewAssignment<'_>) -> Result<(), Error> {
        let org_id = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO issue_assignment (
                id, org_id, issue_id, team_id, member_id, how, rule_position, rule_labels,
                actor_member_id, actor_team_id, comment_id
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
            "#,
            Uuid::now_v7(),
            org_id,
            new.issue_id,
            new.team_id,
            new.member_id,
            new.how,
            new.rule.map(|(position, _)| position),
            new.rule.map(|(_, labels)| labels),
            new.actor_member_id,
            new.actor_team_id,
            new.comment_id,
        )
        .execute(self.conn())
        .await
        .map(drop)
    }

    /// An issue's assignments, newest first.
    pub async fn issue_assignments(&mut self, issue_id: Uuid) -> Result<Vec<AssignmentRow>, Error> {
        sqlx::query_as!(
            AssignmentRow,
            r#"
            SELECT id, issue_id, team_id, member_id, how, rule_position, rule_labels,
                actor_member_id, actor_team_id, comment_id, created_at
            FROM issue_assignment WHERE issue_id = $1
            ORDER BY created_at DESC, id DESC
            "#,
            issue_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The newest assignment of each of these issues that has one.
    pub async fn latest_assignments(
        &mut self,
        issue_ids: &[Uuid],
    ) -> Result<Vec<AssignmentRow>, Error> {
        sqlx::query_as!(
            AssignmentRow,
            r#"
            SELECT DISTINCT ON (issue_id)
                id, issue_id, team_id, member_id, how, rule_position, rule_labels,
                actor_member_id, actor_team_id, comment_id, created_at
            FROM issue_assignment WHERE issue_id = ANY($1)
            ORDER BY issue_id, created_at DESC, id DESC
            "#,
            issue_ids,
        )
        .fetch_all(self.conn())
        .await
    }
}
