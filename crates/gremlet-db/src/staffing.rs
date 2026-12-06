//! Staffing (architecture section 9.11): hiring policies, the tree the budgets are carved along,
//! hire requests, and what dismissal and revival read.

use serde_json::Value;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{BudgetRow, Error, Tenant};

#[derive(Clone, Debug, PartialEq)]
pub struct HiringPolicyRow {
    pub id: Uuid,
    pub scope_type: String,
    pub scope_id: Uuid,
    pub mode: Option<String>,
    pub accepts_hires: Option<bool>,
    pub max_on_demand_teams: Option<i32>,
    pub max_depth: Option<i32>,
    pub max_hires_per_period: Option<i32>,
    pub hires_period: Option<String>,
    pub max_budget_per_hire: Option<Value>,
    pub approver_member_id: Option<Uuid>,
    pub idle_dismiss_after_seconds: Option<i32>,
    pub updated_by_member_id: Option<Uuid>,
    pub updated_at: OffsetDateTime,
}

pub struct NewHiringPolicy<'a> {
    pub id: Uuid,
    pub scope_type: &'a str,
    pub scope_id: Uuid,
    pub mode: Option<&'a str>,
    pub accepts_hires: Option<bool>,
    pub max_on_demand_teams: Option<i32>,
    pub max_depth: Option<i32>,
    pub max_hires_per_period: Option<i32>,
    pub hires_period: Option<&'a str>,
    pub max_budget_per_hire: Option<&'a Value>,
    pub approver_member_id: Option<Uuid>,
    pub idle_dismiss_after_seconds: Option<i32>,
    pub updated_by_member_id: Option<Uuid>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HireRequestRow {
    pub id: Uuid,
    pub managing_team_id: Uuid,
    pub child_key: String,
    pub issue_id: Option<Uuid>,
    pub state: String,
    pub budgets: Value,
    pub dedupe_key: String,
    pub preview: Option<Value>,
    pub refusal: Option<Value>,
    pub approval_id: Option<Uuid>,
    pub ask_id: Option<Uuid>,
    pub created_team_id: Option<Uuid>,
    pub revived: bool,
    pub requested_by_member_id: Option<Uuid>,
    pub requested_by_agent: Option<String>,
    pub submitted_at: Option<OffsetDateTime>,
    pub decided_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

pub struct NewHireRequest<'a> {
    pub id: Uuid,
    pub managing_team_id: Uuid,
    pub child_key: &'a str,
    pub issue_id: Option<Uuid>,
    pub budgets: &'a Value,
    pub dedupe_key: &'a str,
    pub requested_by_member_id: Option<Uuid>,
    pub requested_by_agent: Option<&'a str>,
}

/// What a hire request's submit settles on it.
pub struct HireOutcome<'a> {
    pub state: &'a str,
    pub preview: Option<&'a Value>,
    pub refusal: Option<&'a Value>,
    pub approval_id: Option<Uuid>,
    pub ask_id: Option<Uuid>,
    pub created_team_id: Option<Uuid>,
    pub revived: bool,
}

/// One live child of a managing team's template entry, as the hire checks weigh it (ORG-9): its
/// open issues, its active runs, and how long its dispatch queue is.
#[derive(Clone, Debug, PartialEq)]
pub struct EntryChildRow {
    pub id: Uuid,
    pub name: String,
    pub origin: String,
    pub open_issues: i64,
    pub active_runs: i64,
    /// The entries the dispatcher would take from this team now (section 5.3): an unconsumed
    /// trigger, no hold on the issue or its budget, no live run, no relocation, and a responsible
    /// member who is still active. The same predicate as [`Tenant::team_queue`]
    /// (crate::orchestration).
    pub queued: i64,
}

/// A team that dismissal would touch: the team itself or one below it.
#[derive(Clone, Debug, PartialEq)]
pub struct SubtreeTeamRow {
    pub id: Uuid,
    pub name: String,
    pub origin: String,
    pub depth: i32,
    pub open_issues: i64,
    pub active_runs: i64,
}

/// A team hired on demand that has nothing to do, and since when.
#[derive(Debug, Clone)]
pub struct TeamSlotRow {
    pub key: String,
    pub max_total: i32,
    pub count: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct IdleTeamRow {
    pub id: Uuid,
    pub parent_team_id: Option<Uuid>,
    pub idle_since: OffsetDateTime,
}

impl Tenant {
    /// The hiring policies, or the one of a scope.
    pub async fn hiring_policies(
        &mut self,
        scope: Option<(&str, Uuid)>,
    ) -> Result<Vec<HiringPolicyRow>, Error> {
        let (scope_type, scope_id) = scope.unzip();
        sqlx::query_as!(
            HiringPolicyRow,
            r#"
            SELECT id, scope_type, scope_id, mode, accepts_hires, max_on_demand_teams, max_depth,
                max_hires_per_period, hires_period, max_budget_per_hire, approver_member_id,
                idle_dismiss_after_seconds, updated_by_member_id, updated_at
            FROM hiring_policy
            WHERE ($1::text IS NULL OR (scope_type = $1 AND scope_id = $2))
            ORDER BY CASE scope_type WHEN 'organization' THEN 0 WHEN 'project' THEN 1 ELSE 2 END,
                updated_at, id
            "#,
            scope_type,
            scope_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The policies a hire by this managing team into this project is checked against: the
    /// organization's, the project's, and those of the managing team and every team above it,
    /// the nearest team first.
    pub async fn hiring_policies_for(
        &mut self,
        managing_team_id: Uuid,
        project_id: Uuid,
    ) -> Result<Vec<HiringPolicyRow>, Error> {
        sqlx::query_as!(
            HiringPolicyRow,
            r#"
            SELECT p.id, p.scope_type, p.scope_id, p.mode, p.accepts_hires, p.max_on_demand_teams,
                p.max_depth, p.max_hires_per_period, p.hires_period, p.max_budget_per_hire,
                p.approver_member_id, p.idle_dismiss_after_seconds, p.updated_by_member_id,
                p.updated_at
            FROM hiring_policy p
            LEFT JOIN team_lineage($1) l ON p.scope_type = 'team' AND l.id = p.scope_id
            WHERE p.scope_type = 'organization'
               OR (p.scope_type = 'project' AND p.scope_id = $2)
               OR l.id IS NOT NULL
            ORDER BY CASE p.scope_type WHEN 'team' THEN 0 WHEN 'project' THEN 1 ELSE 2 END,
                l.depth
            "#,
            managing_team_id,
            project_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Sets the whole policy of a scope; a field left null is not set there.
    pub async fn set_hiring_policy(
        &mut self,
        new: &NewHiringPolicy<'_>,
    ) -> Result<HiringPolicyRow, Error> {
        let org = self.org_id;
        sqlx::query_as!(
            HiringPolicyRow,
            r#"
            INSERT INTO hiring_policy (id, org_id, scope_type, scope_id, mode, accepts_hires,
                max_on_demand_teams, max_depth, max_hires_per_period, hires_period,
                max_budget_per_hire, approver_member_id, idle_dismiss_after_seconds,
                updated_by_member_id)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)
            ON CONFLICT (org_id, scope_type, scope_id) DO UPDATE SET
                mode = EXCLUDED.mode, accepts_hires = EXCLUDED.accepts_hires,
                max_on_demand_teams = EXCLUDED.max_on_demand_teams,
                max_depth = EXCLUDED.max_depth,
                max_hires_per_period = EXCLUDED.max_hires_per_period,
                hires_period = EXCLUDED.hires_period,
                max_budget_per_hire = EXCLUDED.max_budget_per_hire,
                approver_member_id = EXCLUDED.approver_member_id,
                idle_dismiss_after_seconds = EXCLUDED.idle_dismiss_after_seconds,
                updated_by_member_id = EXCLUDED.updated_by_member_id, updated_at = now()
            RETURNING id, scope_type, scope_id, mode, accepts_hires, max_on_demand_teams,
                max_depth, max_hires_per_period, hires_period, max_budget_per_hire,
                approver_member_id, idle_dismiss_after_seconds, updated_by_member_id, updated_at
            "#,
            new.id,
            org,
            new.scope_type,
            new.scope_id,
            new.mode,
            new.accepts_hires,
            new.max_on_demand_teams,
            new.max_depth,
            new.max_hires_per_period,
            new.hires_period,
            new.max_budget_per_hire,
            new.approver_member_id,
            new.idle_dismiss_after_seconds,
            new.updated_by_member_id,
        )
        .fetch_one(self.conn())
        .await
    }

    /// A team and every team above it, with how far up each is: 0 for the team itself.
    pub async fn team_lineage_ids(&mut self, team_id: Uuid) -> Result<Vec<(Uuid, i32)>, Error> {
        let rows = sqlx::query!(
            r#"SELECT id AS "id!", depth AS "depth!" FROM team_lineage($1) ORDER BY depth"#,
            team_id,
        )
        .fetch_all(self.conn())
        .await?;
        Ok(rows.into_iter().map(|row| (row.id, row.depth)).collect())
    }

    /// Live teams hired on demand: in the organization, in a project, or below a team.
    pub async fn count_on_demand_teams(
        &mut self,
        scope_type: &str,
        scope_id: Uuid,
    ) -> Result<i64, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT count(*) AS "count!" FROM team t
            WHERE t.origin = 'on_demand' AND t.archived_at IS NULL
              AND CASE $1
                  WHEN 'organization' THEN true
                  WHEN 'project' THEN t.project_id = $2
                  WHEN 'team' THEN EXISTS (
                      SELECT 1 FROM team_lineage(t.id) l WHERE l.id = $2 AND l.depth > 0)
                  ELSE false
              END
            "#,
            scope_type,
            scope_id,
        )
        .fetch_one(self.conn())
        .await
    }

    /// Hires that created or revived a team since a time: in the organization, into a project,
    /// or by a team or any team below it.
    pub async fn count_hires_since(
        &mut self,
        scope_type: &str,
        scope_id: Uuid,
        since: OffsetDateTime,
    ) -> Result<i64, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT count(*) AS "count!" FROM hire_request h
            JOIN team t ON t.id = h.created_team_id
            WHERE h.state = 'ready' AND h.decided_at >= $3
              AND CASE $1
                  WHEN 'organization' THEN true
                  WHEN 'project' THEN t.project_id = $2
                  WHEN 'team' THEN EXISTS (
                      SELECT 1 FROM team_lineage(h.managing_team_id) l WHERE l.id = $2)
                  ELSE false
              END
            "#,
            scope_type,
            scope_id,
            since,
        )
        .fetch_one(self.conn())
        .await
    }

    /// The budget a hire for this managing team carves from, for one metric and period: the
    /// nearest subtree ceiling on the team or above it, else the project's budget. Locked, so
    /// two carves from one budget take turns.
    pub async fn lock_carve_source(
        &mut self,
        managing_team_id: Uuid,
        project_id: Uuid,
        metric: &str,
        period: &str,
    ) -> Result<Option<BudgetRow>, Error> {
        sqlx::query_as!(
            BudgetRow,
            r#"
            SELECT b.id, b.scope_type, b.scope_id, b.metric, b.period, b.limit_value,
                b.thresholds, b.set_by_member_id, b.created_at, b.updated_at, b.archived_at,
                b.carved_from_budget_id
            FROM budget b
            LEFT JOIN team_lineage($1) l ON b.scope_type = 'subtree' AND l.id = b.scope_id
            WHERE b.archived_at IS NULL AND b.metric = $3 AND b.period = $4
              AND (l.id IS NOT NULL OR (b.scope_type = 'project' AND b.scope_id = $2))
            ORDER BY l.depth NULLS LAST
            LIMIT 1
            FOR UPDATE OF b
            "#,
            managing_team_id,
            project_id,
            metric,
            period,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// The limits carved from a budget, summed, over the budgets in force, except one.
    pub async fn carved_from(
        &mut self,
        budget_id: Uuid,
        except: Option<Uuid>,
    ) -> Result<(i64, f64), Error> {
        let row = sqlx::query!(
            r#"
            SELECT count(*) AS "count!", coalesce(sum(limit_value), 0)::float8 AS "sum!"
            FROM budget
            WHERE carved_from_budget_id = $1 AND archived_at IS NULL
              AND ($2::uuid IS NULL OR id <> $2)
            "#,
            budget_id,
            except,
        )
        .fetch_one(self.conn())
        .await?;
        Ok((row.count, row.sum))
    }

    /// A team and every team below it that is not archived, the team first, with what each
    /// still has: open issues and runs that have not ended.
    pub async fn team_subtree(&mut self, team_id: Uuid) -> Result<Vec<SubtreeTeamRow>, Error> {
        sqlx::query_as!(
            SubtreeTeamRow,
            r#"
            WITH RECURSIVE down AS (
                SELECT t.id, 0 AS depth FROM team t WHERE t.id = $1
                UNION ALL
                SELECT t.id, down.depth + 1 FROM team t JOIN down ON t.parent_team_id = down.id
                WHERE t.archived_at IS NULL AND down.depth < 16
            )
            SELECT t.id, t.name, t.origin, down.depth AS "depth!",
                (SELECT count(*) FROM issue i
                 WHERE i.assignee_team_id = t.id AND i.closed_at IS NULL
                   AND i.archived_at IS NULL) AS "open_issues!",
                (SELECT count(*) FROM run r WHERE r.team_id = t.id AND r.state <> 'ended')
                    AS "active_runs!"
            FROM down JOIN team t ON t.id = down.id
            ORDER BY down.depth, t.created_at, t.id
            "#,
            team_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Dismisses teams: archived with their agents, and marked dismissed so a hire of the same
    /// entry can bring them back.
    pub async fn dismiss_teams(&mut self, team_ids: &[Uuid]) -> Result<(), Error> {
        sqlx::query!(
            r#"
            UPDATE team SET dismissed_at = now(), archived_at = coalesce(archived_at, now()),
                updated_at = now()
            WHERE id = ANY($1)
            "#,
            team_ids,
        )
        .execute(self.conn())
        .await?;
        sqlx::query!(
            "UPDATE agent SET archived_at = coalesce(archived_at, now()), updated_at = now() WHERE team_id = ANY($1)",
            team_ids,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Ends the carved budgets of teams, which returns them to what they were carved from.
    pub async fn return_carved_budgets(
        &mut self,
        team_ids: &[Uuid],
    ) -> Result<Vec<BudgetRow>, Error> {
        sqlx::query_as!(
            BudgetRow,
            r#"
            UPDATE budget SET archived_at = now(), updated_at = now()
            WHERE scope_type = 'team' AND scope_id = ANY($1)
              AND carved_from_budget_id IS NOT NULL AND archived_at IS NULL
            RETURNING id, scope_type, scope_id, metric, period, limit_value, thresholds,
                set_by_member_id, created_at, updated_at, archived_at, carved_from_budget_id
            "#,
            team_ids,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Brings a dismissed team back: not archived, not dismissed, with its agents.
    pub async fn revive_team(&mut self, team_id: Uuid) -> Result<(), Error> {
        sqlx::query!(
            r#"
            UPDATE team SET dismissed_at = NULL, archived_at = NULL, updated_at = now(),
                config_revision = config_revision + 1
            WHERE id = $1
            "#,
            team_id,
        )
        .execute(self.conn())
        .await?;
        sqlx::query!(
            "UPDATE agent SET archived_at = NULL, updated_at = now() WHERE team_id = $1",
            team_id,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Makes a team hired on demand a standing one.
    /// The child entry a team fills below its parent: its key, its maximum, and how many live
    /// teams of the entry the parent has. None for a team that fills no entry.
    pub async fn team_slot(&mut self, team_id: Uuid) -> Result<Option<TeamSlotRow>, Error> {
        sqlx::query_as!(
            TeamSlotRow,
            r#"
            SELECT tc.key, tc.max_total,
                (SELECT count(*) FROM team s
                 WHERE s.parent_team_id = t.parent_team_id
                   AND s.template_child_id = t.template_child_id
                   AND s.archived_at IS NULL) AS "count!"
            FROM team t JOIN team_template_child tc ON tc.id = t.template_child_id
            WHERE t.id = $1 AND t.parent_team_id IS NOT NULL
            "#,
            team_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    pub async fn keep_team(&mut self, team_id: Uuid) -> Result<bool, Error> {
        let updated = sqlx::query!(
            r#"
            UPDATE team SET origin = 'standing', updated_at = now()
            WHERE id = $1 AND origin = 'on_demand' AND archived_at IS NULL
            "#,
            team_id,
        )
        .execute(self.conn())
        .await?;
        Ok(updated.rows_affected() > 0)
    }

    /// The most recently dismissed team under this managing team that filled this child entry.
    pub async fn dismissed_team_for_entry(
        &mut self,
        managing_team_id: Uuid,
        template_child_id: Uuid,
    ) -> Result<Option<Uuid>, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT t.id FROM team t
            WHERE t.parent_team_id = $1 AND t.template_child_id = $2
              AND t.dismissed_at IS NOT NULL
            ORDER BY t.dismissed_at DESC, t.id
            LIMIT 1
            "#,
            managing_team_id,
            template_child_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// The live teams under this managing team that fill this child entry, with what each
    /// still has: open issues and runs that have not ended.
    pub async fn entry_children(
        &mut self,
        managing_team_id: Uuid,
        template_child_id: Uuid,
    ) -> Result<Vec<EntryChildRow>, Error> {
        sqlx::query_as!(
            EntryChildRow,
            r#"
            SELECT t.id, t.name, t.origin,
                (SELECT count(*) FROM issue i
                 WHERE i.assignee_team_id = t.id AND i.closed_at IS NULL
                   AND i.archived_at IS NULL) AS "open_issues!",
                (SELECT count(*) FROM run r WHERE r.team_id = t.id AND r.state <> 'ended')
                    AS "active_runs!",
                (SELECT count(*) FROM issue i
                 WHERE i.assignee_team_id = t.id
                   AND i.archived_at IS NULL
                   AND EXISTS (SELECT 1 FROM trigger t2
                               WHERE t2.issue_id = i.id AND t2.consumed_by_run_id IS NULL)
                   AND NOT EXISTS (
                       SELECT 1 FROM hold h
                       WHERE h.released_at IS NULL AND h.scope_type = 'issue' AND h.scope_id = i.id
                   )
                   AND NOT EXISTS (
                       SELECT 1 FROM hold h JOIN budget b ON b.id = h.scope_id
                       WHERE h.released_at IS NULL AND h.scope_type = 'budget'
                         AND b.scope_type = 'issue' AND b.scope_id = i.id
                   )
                   AND NOT EXISTS (
                       SELECT 1 FROM run r WHERE r.issue_id = i.id AND r.state <> 'ended'
                   )
                   AND NOT EXISTS (
                       SELECT 1 FROM relocation_issue ri WHERE ri.issue_id = i.id AND ri.live
                   )
                   AND NOT EXISTS (
                       SELECT 1 FROM member m
                       WHERE m.org_id = i.org_id AND m.id = i.responsible_member_id
                         AND m.deactivated_at IS NOT NULL
                   )) AS "queued!"
            FROM team t
            WHERE t.parent_team_id = $1 AND t.template_child_id = $2 AND t.archived_at IS NULL
            ORDER BY t.created_at, t.id
            "#,
            managing_team_id,
            template_child_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Moves a revived team to the template version its entry pins now.
    pub async fn set_team_template_version(
        &mut self,
        team_id: Uuid,
        template_version_id: Uuid,
    ) -> Result<(), Error> {
        sqlx::query!(
            "UPDATE team SET template_version_id = $2, updated_at = now() WHERE id = $1",
            team_id,
            template_version_id,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Teams hired on demand with no open issue and no run that has not ended, and since when
    /// they have had nothing: their last run's end, their last issue's close, or their hire.
    pub async fn idle_on_demand_teams(&mut self) -> Result<Vec<IdleTeamRow>, Error> {
        sqlx::query_as!(
            IdleTeamRow,
            r#"
            SELECT t.id, t.parent_team_id,
                greatest(t.updated_at,
                    (SELECT max(r.ended_at) FROM run r WHERE r.team_id = t.id),
                    (SELECT max(i.closed_at) FROM issue i WHERE i.assignee_team_id = t.id))
                    AS "idle_since!"
            FROM team t
            WHERE t.origin = 'on_demand' AND t.archived_at IS NULL
              AND NOT EXISTS (SELECT 1 FROM issue i WHERE i.assignee_team_id = t.id
                  AND i.closed_at IS NULL AND i.archived_at IS NULL)
              AND NOT EXISTS (SELECT 1 FROM run r WHERE r.team_id = t.id AND r.state <> 'ended')
              AND NOT EXISTS (SELECT 1 FROM team c WHERE c.parent_team_id = t.id
                  AND c.archived_at IS NULL)
            ORDER BY t.id
            "#,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Whether a managing team may take an action on a team below it (TEAM-19).
    pub async fn subtree_allows(
        &mut self,
        caller_team_id: Uuid,
        target_team_id: Uuid,
        action: &str,
    ) -> Result<bool, Error> {
        sqlx::query_scalar!(
            r#"SELECT subtree_allows($1, $2, $3) AS "allowed!""#,
            caller_team_id,
            target_team_id,
            action,
        )
        .fetch_one(self.conn())
        .await
    }

    /// Creates a draft, or returns the request a retry with the same key already made while
    /// that request is still open: a draft or waiting for a decision. A request that became
    /// ready, was denied, withdrawn, or failed gives its key up, so the next draft is new.
    pub async fn draft_hire(&mut self, new: &NewHireRequest<'_>) -> Result<HireRequestRow, Error> {
        let org = self.org_id;
        sqlx::query!(
            r#"
            UPDATE hire_request SET dedupe_key = dedupe_key || '|' || id::text
            WHERE dedupe_key = $1 AND state NOT IN ('draft', 'pending')
            "#,
            new.dedupe_key,
        )
        .execute(self.conn())
        .await?;
        sqlx::query!(
            r#"
            INSERT INTO hire_request (id, org_id, managing_team_id, child_key, issue_id,
                budgets, dedupe_key, requested_by_member_id, requested_by_agent)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
            ON CONFLICT (org_id, dedupe_key) DO NOTHING
            "#,
            new.id,
            org,
            new.managing_team_id,
            new.child_key,
            new.issue_id,
            new.budgets,
            new.dedupe_key,
            new.requested_by_member_id,
            new.requested_by_agent,
        )
        .execute(self.conn())
        .await?;
        let id = sqlx::query_scalar!(
            "SELECT id FROM hire_request WHERE dedupe_key = $1",
            new.dedupe_key,
        )
        .fetch_one(self.conn())
        .await?;
        self.hire_request(id).await?.ok_or(Error::RowNotFound)
    }

    pub async fn hire_request(&mut self, id: Uuid) -> Result<Option<HireRequestRow>, Error> {
        sqlx::query_as!(
            HireRequestRow,
            r#"
            SELECT id, managing_team_id, child_key, issue_id, state,
                budgets, dedupe_key, preview, refusal, approval_id, ask_id, created_team_id,
                revived, requested_by_member_id, requested_by_agent, submitted_at, decided_at,
                created_at, updated_at
            FROM hire_request WHERE id = $1
            "#,
            id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Locks a request for a change of state.
    pub async fn lock_hire_request(&mut self, id: Uuid) -> Result<Option<HireRequestRow>, Error> {
        sqlx::query_as!(
            HireRequestRow,
            r#"
            SELECT id, managing_team_id, child_key, issue_id, state,
                budgets, dedupe_key, preview, refusal, approval_id, ask_id, created_team_id,
                revived, requested_by_member_id, requested_by_agent, submitted_at, decided_at,
                created_at, updated_at
            FROM hire_request WHERE id = $1 FOR UPDATE
            "#,
            id,
        )
        .fetch_optional(self.conn())
        .await
    }

    pub async fn hire_requests(
        &mut self,
        managing_team_id: Option<Uuid>,
        state: Option<&str>,
        before: Option<Uuid>,
        limit: i64,
    ) -> Result<Vec<HireRequestRow>, Error> {
        sqlx::query_as!(
            HireRequestRow,
            r#"
            SELECT id, managing_team_id, child_key, issue_id, state,
                budgets, dedupe_key, preview, refusal, approval_id, ask_id, created_team_id,
                revived, requested_by_member_id, requested_by_agent, submitted_at, decided_at,
                created_at, updated_at
            FROM hire_request
            WHERE ($1::uuid IS NULL OR managing_team_id = $1)
              AND ($2::text IS NULL OR state = $2)
              AND ($3::uuid IS NULL OR id < $3)
            ORDER BY id DESC
            LIMIT $4
            "#,
            managing_team_id,
            state,
            before,
            limit,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Changes a draft's budgets and issue.
    pub async fn update_hire_draft(
        &mut self,
        id: Uuid,
        issue_id: Option<Uuid>,
        budgets: &Value,
    ) -> Result<(), Error> {
        sqlx::query!(
            r#"
            UPDATE hire_request SET issue_id = $2, budgets = $3, updated_at = now()
            WHERE id = $1 AND state = 'draft'
            "#,
            id,
            issue_id,
            budgets,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Moves a request to another state with what its submit or decision found.
    pub async fn settle_hire(&mut self, id: Uuid, outcome: &HireOutcome<'_>) -> Result<(), Error> {
        sqlx::query!(
            r#"
            UPDATE hire_request SET state = $2, preview = coalesce($3, preview),
                refusal = $4, approval_id = coalesce($5, approval_id),
                ask_id = coalesce($6, ask_id), created_team_id = coalesce($7, created_team_id),
                revived = revived OR $8,
                submitted_at = coalesce(submitted_at,
                    CASE WHEN $2 <> 'draft' AND $2 <> 'withdrawn' THEN now() END),
                decided_at = CASE WHEN $2 IN ('ready', 'denied', 'failed') THEN now()
                    ELSE decided_at END,
                updated_at = now()
            WHERE id = $1
            "#,
            id,
            outcome.state,
            outcome.preview,
            outcome.refusal,
            outcome.approval_id,
            outcome.ask_id,
            outcome.created_team_id,
            outcome.revived,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Links a team to the request that hired or revived it.
    pub async fn link_team_hire(
        &mut self,
        team_id: Uuid,
        hire_request_id: Uuid,
    ) -> Result<(), Error> {
        sqlx::query!(
            "UPDATE team SET hire_request_id = $2, updated_at = now() WHERE id = $1",
            team_id,
            hire_request_id,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }
}
