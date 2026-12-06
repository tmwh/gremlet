//! Orchestration rows (architecture sections 5.1 to 5.4, 5.7, and 5.8): runs, triggers, waits,
//! holds, and when each organization next needs the orchestrator.

use serde_json::Value;
use sqlx::postgres::PgListener;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Db, Error, Sight, System, Tenant};

/// One run the platform marked as needing recovery, with the issue it holds and the sentence
/// the platform wrote about it.
#[derive(Debug)]
pub struct RecoveryRow {
    pub run_id: Uuid,
    pub issue_id: Uuid,
    pub state: String,
    pub key: String,
    pub title: String,
    pub said: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRow {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub team_id: Uuid,
    pub responsible_member_id: Uuid,
    pub state: String,
    pub blocked_reason: Option<String>,
    pub stop_reason: Option<String>,
    pub stopped_by_hold_id: Option<Uuid>,
    pub blocked_by_issue_id: Option<Uuid>,
    pub current_attempt: i32,
    pub outcome: Option<String>,
    pub outcome_detail: Option<String>,
    pub note: Option<String>,
    pub compactions: i32,
    pub not_before: Option<OffsetDateTime>,
    pub failed_attempts: i32,
    pub made_progress: Option<bool>,
    pub needs_recovery_since: Option<OffsetDateTime>,
    pub started_at: OffsetDateTime,
    pub ended_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriggerRow {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub kind: String,
    pub payload: Value,
    pub actor_member_id: Option<Uuid>,
    pub comment_id: Option<Uuid>,
    pub wait_id: Option<Uuid>,
    pub consumed_by_run_id: Option<Uuid>,
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone)]
pub struct NewTrigger<'a> {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub kind: &'a str,
    pub payload: Value,
    pub actor_member_id: Option<Uuid>,
    pub comment_id: Option<Uuid>,
    pub wait_id: Option<Uuid>,
    pub dedupe_key: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitRow {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub created_by_run_id: Option<Uuid>,
    pub kind: String,
    pub waited_issue_id: Option<Uuid>,
    pub reference: Option<String>,
    pub note: Option<String>,
    pub due_at: Option<OffsetDateTime>,
    pub expires_at: OffsetDateTime,
    pub resolved_at: Option<OffsetDateTime>,
    pub resolution: Option<String>,
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone)]
pub struct NewWait<'a> {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub created_by_run_id: Option<Uuid>,
    pub kind: &'a str,
    pub waited_issue_id: Option<Uuid>,
    pub reference: Option<&'a str>,
    pub note: Option<&'a str>,
    pub due_at: Option<OffsetDateTime>,
    pub expires_at: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoldRow {
    pub id: Uuid,
    pub scope_type: String,
    pub scope_id: Uuid,
    pub reason: String,
    pub note: Option<String>,
    pub set_by_member_id: Option<Uuid>,
    pub created_at: OffsetDateTime,
    pub released_by_member_id: Option<Uuid>,
    pub released_at: Option<OffsetDateTime>,
    pub set_by_team_id: Option<Uuid>,
    pub released_by_team_id: Option<Uuid>,
}

#[derive(Debug, Clone)]
pub struct NewHold<'a> {
    pub id: Uuid,
    pub scope_type: &'a str,
    pub scope_id: Uuid,
    pub reason: &'a str,
    pub note: Option<&'a str>,
    pub set_by_member_id: Option<Uuid>,
    pub set_by_team_id: Option<Uuid>,
}

/// One issue in a team's queue: assigned to the team, with pending triggers, not held, and not
/// locked by a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueEntryRow {
    pub issue_id: Uuid,
    pub responsible_member_id: Uuid,
    pub priority: String,
    pub oldest_trigger_at: OffsetDateTime,
    pub trigger_kinds: Vec<String>,
}

/// The holds that stop a team from starting anything: on the team, its project, or the
/// organization.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LockedTeam {
    pub id: Uuid,
    pub project_id: Uuid,
}

impl Tenant {
    /// Records a trigger. Returns false when its dedupe key was used before, which makes
    /// redelivery and retries harmless.
    pub async fn insert_trigger(&mut self, new: &NewTrigger<'_>) -> Result<bool, Error> {
        let org_id = self.org_id;
        let inserted = sqlx::query!(
            r#"
            INSERT INTO trigger (id, org_id, issue_id, kind, payload, actor_member_id, comment_id, wait_id, dedupe_key)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
            ON CONFLICT (org_id, dedupe_key) DO NOTHING
            "#,
            new.id,
            org_id,
            new.issue_id,
            new.kind,
            new.payload,
            new.actor_member_id,
            new.comment_id,
            new.wait_id,
            new.dedupe_key,
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        Ok(inserted > 0)
    }

    /// Removes a comment's trigger while no run has taken it.
    pub async fn delete_pending_comment_trigger(&mut self, comment_id: Uuid) -> Result<(), Error> {
        sqlx::query!(
            "DELETE FROM trigger WHERE comment_id = $1 AND consumed_by_run_id IS NULL",
            comment_id,
        )
        .execute(self.conn())
        .await
        .map(drop)
    }

    /// The triggers a run starts with, oldest first: the ones it consumed, and those of the runs
    /// of its team on the issue that ended without an attempt since the issue's last attempt,
    /// which no lead has seen.
    pub async fn assignment_triggers(
        &mut self,
        issue_id: Uuid,
        run_id: Uuid,
    ) -> Result<Vec<TriggerRow>, Error> {
        sqlx::query_as!(
            TriggerRow,
            r#"
            SELECT t.id, t.issue_id, t.kind, t.payload, t.actor_member_id, t.comment_id, t.wait_id,
                t.consumed_by_run_id, t.created_at
            FROM trigger t JOIN run r ON r.id = t.consumed_by_run_id
            WHERE t.issue_id = $1 AND (
                r.id = $2
                OR (
                    r.team_id = (SELECT team_id FROM run WHERE id = $2)
                    AND r.state = 'ended'
                    AND r.current_attempt = 0
                    AND r.started_at > COALESCE(
                        (SELECT max(p.started_at) FROM run p
                         WHERE p.issue_id = $1 AND p.id <> $2 AND p.current_attempt > 0),
                        '-infinity'
                    )
                )
            )
            ORDER BY t.created_at, t.id
            "#,
            issue_id,
            run_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The teams that have pending triggers on their issues and no active run.
    pub async fn teams_with_pending_work(&mut self) -> Result<Vec<Uuid>, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT DISTINCT i.assignee_team_id AS "team_id!"
            FROM trigger t JOIN issue i ON i.id = t.issue_id
            WHERE t.consumed_by_run_id IS NULL
              AND i.assignee_team_id IS NOT NULL
              AND NOT EXISTS (SELECT 1 FROM run r WHERE r.team_id = i.assignee_team_id AND r.state <> 'ended')
            "#
        )
        .fetch_all(self.conn())
        .await
    }

    /// Locks a team for dispatch, or returns None when it is archived or another dispatcher
    /// holds it (section 5.3, step 1).
    pub async fn lock_team_for_dispatch(
        &mut self,
        team_id: Uuid,
    ) -> Result<Option<LockedTeam>, Error> {
        sqlx::query_as!(
            LockedTeam,
            "SELECT id, project_id FROM team WHERE id = $1 AND archived_at IS NULL FOR UPDATE SKIP LOCKED",
            team_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// The active holds that stop a team: on the team, its project, or the organization, and
    /// those of an exhausted budget on any of them.
    pub async fn team_holds(
        &mut self,
        team_id: Uuid,
        project_id: Uuid,
    ) -> Result<Vec<HoldRow>, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            HoldRow,
            r#"
            SELECT id, scope_type, scope_id, reason, note, set_by_member_id, created_at,
                released_by_member_id, released_at, set_by_team_id, released_by_team_id
            FROM hold
            WHERE released_at IS NULL
              AND ((scope_type = 'team' AND scope_id = $1)
                OR (scope_type = 'project' AND scope_id = $2)
                OR (scope_type = 'organization' AND scope_id = $3)
                OR (scope_type = 'budget' AND EXISTS (
                    SELECT 1 FROM budget b
                    WHERE b.id = hold.scope_id
                      AND ((b.scope_type = 'team' AND b.scope_id = $1)
                        OR (b.scope_type = 'project' AND b.scope_id = $2)
                        OR (b.scope_type = 'subtree'
                            AND b.scope_id IN (SELECT l.id FROM team_lineage($1) l))
                        OR b.scope_type = 'organization'))))
            ORDER BY created_at, id
            "#,
            team_id,
            project_id,
            org_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// A team's queue in the order it will take the issues: priority, then the age of the
    /// oldest pending trigger (section 5.3). An issue a live move took waits for that move,
    /// whichever team has it now (section 6.6).
    pub async fn team_queue(
        &mut self,
        team_id: Uuid,
        limit: i64,
    ) -> Result<Vec<QueueEntryRow>, Error> {
        sqlx::query_as!(
            QueueEntryRow,
            r#"
            SELECT i.id AS issue_id, i.responsible_member_id, i.priority,
                p.oldest AS "oldest_trigger_at!", p.kinds AS "trigger_kinds!"
            FROM issue i
            JOIN LATERAL (
                SELECT min(t.created_at) AS oldest, array_agg(t.kind ORDER BY t.created_at, t.id) AS kinds
                FROM trigger t WHERE t.issue_id = i.id AND t.consumed_by_run_id IS NULL
            ) p ON p.oldest IS NOT NULL
            WHERE i.assignee_team_id = $1
              AND i.archived_at IS NULL
              AND NOT EXISTS (
                  SELECT 1 FROM hold h
                  WHERE h.released_at IS NULL AND h.scope_type = 'issue' AND h.scope_id = i.id
              )
              AND NOT EXISTS (
                  SELECT 1 FROM hold h JOIN budget b ON b.id = h.scope_id
                  WHERE h.released_at IS NULL AND h.scope_type = 'budget'
                    AND b.scope_type = 'issue' AND b.scope_id = i.id
              )
              AND NOT EXISTS (SELECT 1 FROM run r WHERE r.issue_id = i.id AND r.state <> 'ended')
              AND NOT EXISTS (SELECT 1 FROM relocation_issue ri WHERE ri.issue_id = i.id AND ri.live)
              AND NOT EXISTS (
                  SELECT 1 FROM member m
                  WHERE m.org_id = i.org_id AND m.id = i.responsible_member_id
                    AND m.deactivated_at IS NOT NULL
              )
            ORDER BY
                CASE i.priority WHEN 'urgent' THEN 0 WHEN 'high' THEN 1 WHEN 'medium' THEN 2 WHEN 'low' THEN 3 ELSE 4 END,
                p.oldest, i.id
            LIMIT $2
            "#,
            team_id,
            limit,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Inserts a queued run. The partial unique indexes refuse a second active run of the
    /// team or of the issue.
    pub async fn insert_run(
        &mut self,
        id: Uuid,
        issue_id: Uuid,
        team_id: Uuid,
        responsible_member_id: Uuid,
    ) -> Result<RunRow, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            RunRow,
            r#"
            INSERT INTO run (id, org_id, issue_id, team_id, responsible_member_id)
            VALUES ($1, $2, $3, $4, $5)
            RETURNING id, issue_id, team_id, responsible_member_id, state, blocked_reason, stop_reason,
                stopped_by_hold_id, blocked_by_issue_id, current_attempt, outcome, outcome_detail, note, compactions,
                not_before, failed_attempts, made_progress, needs_recovery_since, started_at, ended_at
            "#,
            id,
            org_id,
            issue_id,
            team_id,
            responsible_member_id,
        )
        .fetch_one(self.conn())
        .await
    }

    /// Marks an issue's pending triggers consumed by a run, and the comments among them taken.
    pub async fn consume_triggers(
        &mut self,
        issue_id: Uuid,
        run_id: Uuid,
    ) -> Result<Vec<TriggerRow>, Error> {
        let consumed = sqlx::query_as!(
            TriggerRow,
            r#"
            UPDATE trigger SET consumed_by_run_id = $2, consumed_at = clock_timestamp()
            WHERE issue_id = $1 AND consumed_by_run_id IS NULL
            RETURNING id, issue_id, kind, payload, actor_member_id, comment_id, wait_id, consumed_by_run_id, created_at
            "#,
            issue_id,
            run_id,
        )
        .fetch_all(self.conn())
        .await?;
        let comments: Vec<Uuid> = consumed.iter().filter_map(|t| t.comment_id).collect();
        sqlx::query!(
            "UPDATE comment SET delivery_state = 'delivered', run_id = $2 WHERE id = ANY($1) AND delivery_state = 'pending'",
            &comments,
            run_id,
        )
        .execute(self.conn())
        .await?;
        let mut consumed = consumed;
        consumed.sort_by_key(|t| (t.created_at, t.id));
        Ok(consumed)
    }

    pub async fn get_run(&mut self, id: Uuid) -> Result<Option<RunRow>, Error> {
        sqlx::query_as!(
            RunRow,
            r#"
            SELECT id, issue_id, team_id, responsible_member_id, state, blocked_reason, stop_reason,
                stopped_by_hold_id, blocked_by_issue_id, current_attempt, outcome, outcome_detail, note, compactions,
                not_before, failed_attempts, made_progress, needs_recovery_since, started_at, ended_at
            FROM run WHERE id = $1
            "#,
            id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Locks a run for a change of state.
    pub async fn lock_run(&mut self, id: Uuid) -> Result<Option<RunRow>, Error> {
        sqlx::query_as!(
            RunRow,
            r#"
            SELECT id, issue_id, team_id, responsible_member_id, state, blocked_reason, stop_reason,
                stopped_by_hold_id, blocked_by_issue_id, current_attempt, outcome, outcome_detail, note, compactions,
                not_before, failed_attempts, made_progress, needs_recovery_since, started_at, ended_at
            FROM run WHERE id = $1 FOR UPDATE
            "#,
            id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// The run of an issue that has not ended, if any.
    pub async fn active_run_of_issue(&mut self, issue_id: Uuid) -> Result<Option<RunRow>, Error> {
        sqlx::query_as!(
            RunRow,
            r#"
            SELECT id, issue_id, team_id, responsible_member_id, state, blocked_reason, stop_reason,
                stopped_by_hold_id, blocked_by_issue_id, current_attempt, outcome, outcome_detail, note, compactions,
                not_before, failed_attempts, made_progress, needs_recovery_since, started_at, ended_at
            FROM run WHERE issue_id = $1 AND state <> 'ended'
            "#,
            issue_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// The run of a team that has not ended, if any.
    pub async fn active_run_of_team(&mut self, team_id: Uuid) -> Result<Option<RunRow>, Error> {
        sqlx::query_as!(
            RunRow,
            r#"
            SELECT id, issue_id, team_id, responsible_member_id, state, blocked_reason, stop_reason,
                stopped_by_hold_id, blocked_by_issue_id, current_attempt, outcome, outcome_detail, note, compactions,
                not_before, failed_attempts, made_progress, needs_recovery_since, started_at, ended_at
            FROM run WHERE team_id = $1 AND state <> 'ended'
            "#,
            team_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Runs of an issue or a team, newest first.
    pub async fn list_runs(
        &mut self,
        issue_id: Option<Uuid>,
        team_id: Option<Uuid>,
        before: Option<Uuid>,
        limit: i64,
    ) -> Result<Vec<RunRow>, Error> {
        sqlx::query_as!(
            RunRow,
            r#"
            SELECT id, issue_id, team_id, responsible_member_id, state, blocked_reason, stop_reason,
                stopped_by_hold_id, blocked_by_issue_id, current_attempt, outcome, outcome_detail, note, compactions,
                not_before, failed_attempts, made_progress, needs_recovery_since, started_at, ended_at
            FROM run
            WHERE ($1::uuid IS NULL OR issue_id = $1) AND ($2::uuid IS NULL OR team_id = $2)
              AND ($3::uuid IS NULL OR id < $3)
            ORDER BY id DESC
            LIMIT $4
            "#,
            issue_id,
            team_id,
            before,
            limit,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The runs the platform has marked as needing recovery, oldest mark first, with the issue
    /// each holds and what the platform said about it: only those of the issues the reader sees.
    pub async fn runs_needing_recovery(
        &mut self,
        sight: &Sight,
    ) -> Result<Vec<RecoveryRow>, Error> {
        sqlx::query_as!(
            RecoveryRow,
            r#"
            SELECT r.id AS run_id, r.issue_id, r.state, p.key || '-' || i.number AS "key!",
                i.title,
                (SELECT e.payload ->> 'text' FROM transcript_event e
                 WHERE e.run_id = r.id AND e.kind = 'notice'
                   AND e.payload ->> 'code' = 'needs_recovery'
                 ORDER BY e.seq DESC LIMIT 1) AS "said?"
            FROM run r
            JOIN issue i ON i.id = r.issue_id
            JOIN project p ON p.id = i.project_id
            WHERE r.needs_recovery_since IS NOT NULL AND r.state <> 'ended'
              AND ($1 OR p.visibility = 'organization' OR p.id = ANY($2))
            ORDER BY r.needs_recovery_since, r.id
            "#,
            sight.all,
            &sight.projects,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Asks a run to stop. A queued run, which no worker has, ends at once as stopped; a
    /// starting or running one moves to ending and waits for the worker's end report after
    /// the cancel. The first reason given is kept.
    pub async fn stop_run(
        &mut self,
        id: Uuid,
        reason: &str,
        hold_id: Option<Uuid>,
    ) -> Result<Option<RunRow>, Error> {
        sqlx::query_as!(
            RunRow,
            r#"
            UPDATE run SET
                stop_reason = coalesce(stop_reason, $2),
                stopped_by_hold_id = coalesce(stopped_by_hold_id, $3),
                state = CASE state WHEN 'queued' THEN 'ended' WHEN 'ending' THEN 'ending' ELSE 'ending' END,
                outcome = CASE WHEN state = 'queued' THEN 'stopped' ELSE outcome END,
                outcome_detail = CASE WHEN state = 'queued' THEN coalesce(stop_reason, $2) ELSE outcome_detail END,
                ended_at = CASE WHEN state = 'queued' THEN clock_timestamp() ELSE ended_at END
            WHERE id = $1 AND state <> 'ended'
            RETURNING id, issue_id, team_id, responsible_member_id, state, blocked_reason, stop_reason,
                stopped_by_hold_id, blocked_by_issue_id, current_attempt, outcome, outcome_detail, note, compactions,
                not_before, failed_attempts, made_progress, needs_recovery_since, started_at, ended_at
            "#,
            id,
            reason,
            hold_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// The runs a hold on this scope covers that have not ended.
    pub async fn active_runs_in_scope(
        &mut self,
        scope_type: &str,
        scope_id: Uuid,
    ) -> Result<Vec<Uuid>, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT r.id FROM run r JOIN team t ON t.id = r.team_id
            WHERE r.state <> 'ended'
              AND CASE $1
                  WHEN 'organization' THEN r.org_id = $2
                  WHEN 'project' THEN t.project_id = $2
                  WHEN 'team' THEN r.team_id = $2
                  WHEN 'issue' THEN r.issue_id = $2
                  WHEN 'budget' THEN EXISTS (
                      SELECT 1 FROM budget b
                      WHERE b.id = $2
                        AND CASE b.scope_type
                            WHEN 'organization' THEN true
                            WHEN 'project' THEN t.project_id = b.scope_id
                            WHEN 'team' THEN r.team_id = b.scope_id
                            WHEN 'issue' THEN r.issue_id = b.scope_id
                            WHEN 'subtree' THEN EXISTS (
                                SELECT 1 FROM team_lineage(r.team_id) l WHERE l.id = b.scope_id)
                            ELSE false
                        END)
                  ELSE false
              END
            ORDER BY r.id
            "#,
            scope_type,
            scope_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Queued runs that may be placed on a worker: not stopping, not waiting out a backoff, not
    /// in `skip`, oldest first.
    pub async fn runs_to_place(&mut self, skip: &[Uuid], limit: i64) -> Result<Vec<RunRow>, Error> {
        sqlx::query_as!(
            RunRow,
            r#"
            SELECT id, issue_id, team_id, responsible_member_id, state, blocked_reason, stop_reason,
                stopped_by_hold_id, blocked_by_issue_id, current_attempt, outcome, outcome_detail, note, compactions,
                not_before, failed_attempts, made_progress, needs_recovery_since, started_at, ended_at
            FROM run WHERE state = 'queued' AND stop_reason IS NULL
              AND (not_before IS NULL OR not_before <= now()) AND id <> ALL($1)
            ORDER BY started_at, id
            LIMIT $2
            "#,
            skip,
            limit,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Gives a queued run its next attempt. Returns None when another orchestrator placed it
    /// first or it is stopping.
    pub async fn start_attempt(&mut self, id: Uuid) -> Result<Option<RunRow>, Error> {
        sqlx::query_as!(
            RunRow,
            r#"
            UPDATE run SET state = 'starting', current_attempt = current_attempt + 1, blocked_reason = NULL,
                blocked_by_issue_id = NULL, not_before = NULL
            WHERE id = $1 AND state = 'queued' AND stop_reason IS NULL
            RETURNING id, issue_id, team_id, responsible_member_id, state, blocked_reason, stop_reason,
                stopped_by_hold_id, blocked_by_issue_id, current_attempt, outcome, outcome_detail, note, compactions,
                not_before, failed_attempts, made_progress, needs_recovery_since, started_at, ended_at
            "#,
            id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Records why a queued run, or a starting attempt that was refused, cannot start, and with
    /// `checkout_busy` the issue that holds the checkout. A refused attempt returns the run to
    /// the queue.
    pub async fn block_run(
        &mut self,
        id: Uuid,
        attempt: Option<i32>,
        reason: &str,
        blocked_by_issue_id: Option<Uuid>,
    ) -> Result<bool, Error> {
        let updated = sqlx::query!(
            r#"
            UPDATE run SET state = 'queued', blocked_reason = $3, blocked_by_issue_id = $4
            WHERE id = $1
              AND (($2::integer IS NULL AND state = 'queued')
                OR (state = 'starting' AND current_attempt = $2))
            "#,
            id,
            attempt,
            reason,
            blocked_by_issue_id,
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        Ok(updated > 0)
    }

    /// Takes back an attempt the gateway never sent: the run returns to the queue with the
    /// attempt number it had, so no token is spent on a worker that was not connected.
    pub async fn return_attempt(
        &mut self,
        id: Uuid,
        attempt: i32,
        reason: &str,
    ) -> Result<bool, Error> {
        let updated = sqlx::query!(
            r#"
            UPDATE run SET state = 'queued', current_attempt = current_attempt - 1, blocked_reason = $3,
                blocked_by_issue_id = NULL
            WHERE id = $1 AND state = 'starting' AND current_attempt = $2
            "#,
            id,
            attempt,
            reason,
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        Ok(updated > 0)
    }

    /// Frees the checkout an issue holds on its worker, if it holds one.
    pub async fn release_checkout_lease(&mut self, issue_id: Uuid) -> Result<(), Error> {
        sqlx::query!("DELETE FROM checkout_lease WHERE issue_id = $1", issue_id)
            .execute(self.conn())
            .await?;
        Ok(())
    }

    /// Takes the checkout of a project on a worker for a run (section 7.7), in the transaction
    /// that starts its attempt. A lease the same issue already holds passes to the run. Returns
    /// the issue that holds it when that is another issue, and then nothing changes.
    pub async fn take_checkout_lease(
        &mut self,
        worker_id: Uuid,
        project_id: Uuid,
        issue_id: Uuid,
        run_id: Uuid,
    ) -> Result<Option<Uuid>, Error> {
        let org_id = self.org_id;
        loop {
            let taken = sqlx::query_scalar!(
                r#"
                INSERT INTO checkout_lease (org_id, worker_id, project_id, issue_id, run_id)
                VALUES ($1, $2, $3, $4, $5)
                ON CONFLICT (worker_id, project_id) DO UPDATE
                    SET run_id = excluded.run_id, acquired_at = clock_timestamp()
                    WHERE checkout_lease.issue_id = excluded.issue_id
                RETURNING issue_id
                "#,
                org_id,
                worker_id,
                project_id,
                issue_id,
                run_id,
            )
            .fetch_optional(self.conn())
            .await?;
            if taken.is_some() {
                return Ok(None);
            }
            let holder = sqlx::query_scalar!(
                "SELECT issue_id FROM checkout_lease WHERE worker_id = $1 AND project_id = $2",
                worker_id,
                project_id,
            )
            .fetch_optional(self.conn())
            .await?;
            if holder.is_some() {
                return Ok(holder);
            }
        }
    }

    /// The harness of the current attempt took the input.
    pub async fn mark_run_running(&mut self, id: Uuid, attempt: i32) -> Result<bool, Error> {
        let updated = sqlx::query!(
            "UPDATE run SET state = 'running' WHERE id = $1 AND state = 'starting' AND current_attempt = $2",
            id,
            attempt,
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        Ok(updated > 0)
    }

    /// The runs asked to stop that a worker may still be running and that no cancel was sent
    /// for yet, leaving out those in `skip`.
    pub async fn cancels_due(&mut self, skip: &[Uuid], limit: i64) -> Result<Vec<Uuid>, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT id FROM run
            WHERE stop_reason IS NOT NULL AND state IN ('starting', 'running', 'ending')
              AND cancel_sent_at IS NULL AND current_attempt > 0 AND id <> ALL($1)
            ORDER BY id LIMIT $2
            "#,
            skip,
            limit,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Claims the cancel to send for one run, if it is still due.
    pub async fn claim_cancel(&mut self, run_id: Uuid) -> Result<Option<RunRow>, Error> {
        sqlx::query_as!(
            RunRow,
            r#"
            UPDATE run SET cancel_sent_at = clock_timestamp()
            WHERE id = $1 AND stop_reason IS NOT NULL AND state IN ('starting', 'running', 'ending')
              AND cancel_sent_at IS NULL AND current_attempt > 0
            RETURNING id, issue_id, team_id, responsible_member_id, state, blocked_reason, stop_reason,
                stopped_by_hold_id, blocked_by_issue_id, current_attempt, outcome, outcome_detail, note, compactions,
                not_before, failed_attempts, made_progress, needs_recovery_since, started_at, ended_at
            "#,
            run_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Ends a run with its outcome.
    pub async fn end_run(
        &mut self,
        id: Uuid,
        outcome: &str,
        detail: Option<&str>,
        note: Option<&str>,
    ) -> Result<RunRow, Error> {
        sqlx::query_as!(
            RunRow,
            r#"
            UPDATE run SET state = 'ended', outcome = $2, outcome_detail = $3, note = coalesce($4, note),
                ended_at = clock_timestamp(), needs_recovery_since = NULL
            WHERE id = $1
            RETURNING id, issue_id, team_id, responsible_member_id, state, blocked_reason, stop_reason,
                stopped_by_hold_id, blocked_by_issue_id, current_attempt, outcome, outcome_detail, note, compactions,
                not_before, failed_attempts, made_progress, needs_recovery_since, started_at, ended_at
            "#,
            id,
            outcome,
            detail,
            note,
        )
        .fetch_one(self.conn())
        .await
    }

    /// Steering messages a run never acknowledged, now converted: each becomes a trigger, so
    /// nothing a person wrote is dropped (section 5.7).
    pub async fn convert_unacknowledged_comments(
        &mut self,
        issue_id: Uuid,
    ) -> Result<Vec<(Uuid, Option<Uuid>)>, Error> {
        let rows = sqlx::query!(
            r#"
            UPDATE comment SET delivery_state = 'converted'
            WHERE issue_id = $1 AND delivery IN ('steer', 'interrupt') AND delivery_state IN ('pending', 'delivered')
            RETURNING id, author_member_id
            "#,
            issue_id,
        )
        .fetch_all(self.conn())
        .await?;
        Ok(rows
            .into_iter()
            .map(|row| (row.id, row.author_member_id))
            .collect())
    }

    pub async fn insert_wait(&mut self, new: &NewWait<'_>) -> Result<WaitRow, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            WaitRow,
            r#"
            INSERT INTO wait (id, org_id, issue_id, created_by_run_id, kind, waited_issue_id, reference, note, due_at, expires_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
            RETURNING id, issue_id, created_by_run_id, kind, waited_issue_id, reference, note, due_at,
                expires_at, resolved_at, resolution, created_at
            "#,
            new.id,
            org_id,
            new.issue_id,
            new.created_by_run_id,
            new.kind,
            new.waited_issue_id,
            new.reference,
            new.note,
            new.due_at,
            new.expires_at,
        )
        .fetch_one(self.conn())
        .await
    }

    /// An issue's waits, open ones first, then newest first.
    pub async fn list_waits(
        &mut self,
        issue_id: Uuid,
        include_resolved: bool,
    ) -> Result<Vec<WaitRow>, Error> {
        sqlx::query_as!(
            WaitRow,
            r#"
            SELECT id, issue_id, created_by_run_id, kind, waited_issue_id, reference, note, due_at,
                expires_at, resolved_at, resolution, created_at
            FROM wait
            WHERE issue_id = $1 AND ($2 OR resolved_at IS NULL)
            ORDER BY resolved_at IS NOT NULL, created_at DESC, id DESC
            LIMIT 200
            "#,
            issue_id,
            include_resolved,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The waits of every issue assigned to a team, open ones first.
    pub async fn list_team_waits(
        &mut self,
        team_id: Uuid,
        include_resolved: bool,
    ) -> Result<Vec<WaitRow>, Error> {
        sqlx::query_as!(
            WaitRow,
            r#"
            SELECT w.id, w.issue_id, w.created_by_run_id, w.kind, w.waited_issue_id, w.reference,
                w.note, w.due_at, w.expires_at, w.resolved_at, w.resolution, w.created_at
            FROM wait w JOIN issue i ON i.id = w.issue_id
            WHERE i.assignee_team_id = $1 AND ($2 OR w.resolved_at IS NULL)
            ORDER BY w.resolved_at IS NOT NULL, w.created_at DESC, w.id DESC
            LIMIT 200
            "#,
            team_id,
            include_resolved,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Open waits that are due or past their maximum age, locked so that only one sweep
    /// resolves each (section 5.8), leaving out those in `skip`.
    pub async fn lock_due_waits(
        &mut self,
        skip: &[Uuid],
        limit: i64,
    ) -> Result<Vec<WaitRow>, Error> {
        sqlx::query_as!(
            WaitRow,
            r#"
            SELECT id, issue_id, created_by_run_id, kind, waited_issue_id, reference, note, due_at,
                expires_at, resolved_at, resolution, created_at
            FROM wait
            WHERE resolved_at IS NULL AND least(due_at, expires_at) <= now() AND id <> ALL($1)
            ORDER BY least(due_at, expires_at), id
            LIMIT $2
            FOR UPDATE SKIP LOCKED
            "#,
            skip,
            limit,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Open waits of a kind on a reference, or on another issue, locked for resolution.
    pub async fn lock_open_waits_on(
        &mut self,
        kind: &str,
        waited_issue_id: Option<Uuid>,
        reference: Option<&str>,
    ) -> Result<Vec<WaitRow>, Error> {
        sqlx::query_as!(
            WaitRow,
            r#"
            SELECT id, issue_id, created_by_run_id, kind, waited_issue_id, reference, note, due_at,
                expires_at, resolved_at, resolution, created_at
            FROM wait
            WHERE resolved_at IS NULL AND kind = $1
              AND waited_issue_id IS NOT DISTINCT FROM $2
              AND reference IS NOT DISTINCT FROM $3
            ORDER BY id
            FOR UPDATE
            "#,
            kind,
            waited_issue_id,
            reference,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Resolves an open wait. Returns false when it was resolved already.
    pub async fn resolve_wait(&mut self, id: Uuid, resolution: &str) -> Result<bool, Error> {
        let updated = sqlx::query!(
            "UPDATE wait SET resolved_at = clock_timestamp(), resolution = $2 WHERE id = $1 AND resolved_at IS NULL",
            id,
            resolution,
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        Ok(updated > 0)
    }

    /// Cancels an issue's open waits, when it closes.
    pub async fn cancel_open_waits(&mut self, issue_id: Uuid) -> Result<u64, Error> {
        sqlx::query!(
            "UPDATE wait SET resolved_at = clock_timestamp(), resolution = 'canceled' WHERE issue_id = $1 AND resolved_at IS NULL",
            issue_id,
        )
        .execute(self.conn())
        .await
        .map(|done| done.rows_affected())
    }

    /// The earliest moment an open wait comes due or expires.
    pub async fn next_wait_due(&mut self) -> Result<Option<OffsetDateTime>, Error> {
        sqlx::query_scalar!(
            "SELECT min(least(due_at, expires_at)) FROM wait WHERE resolved_at IS NULL"
        )
        .fetch_one(self.conn())
        .await
    }

    pub async fn insert_hold(&mut self, new: &NewHold<'_>) -> Result<HoldRow, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            HoldRow,
            r#"
            INSERT INTO hold (id, org_id, scope_type, scope_id, reason, note, set_by_member_id,
                set_by_team_id)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            RETURNING id, scope_type, scope_id, reason, note, set_by_member_id, created_at,
                released_by_member_id, released_at, set_by_team_id, released_by_team_id
            "#,
            new.id,
            org_id,
            new.scope_type,
            new.scope_id,
            new.reason,
            new.note,
            new.set_by_member_id,
            new.set_by_team_id,
        )
        .fetch_one(self.conn())
        .await
    }

    pub async fn get_hold(&mut self, id: Uuid) -> Result<Option<HoldRow>, Error> {
        sqlx::query_as!(
            HoldRow,
            r#"
            SELECT id, scope_type, scope_id, reason, note, set_by_member_id, created_at,
                released_by_member_id, released_at, set_by_team_id, released_by_team_id
            FROM hold WHERE id = $1
            "#,
            id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Releases a hold, by a member or, when member_id is None, by the platform. Returns None
    /// when it was released already.
    pub async fn release_hold(
        &mut self,
        id: Uuid,
        member_id: Option<Uuid>,
        team_id: Option<Uuid>,
    ) -> Result<Option<HoldRow>, Error> {
        sqlx::query_as!(
            HoldRow,
            r#"
            UPDATE hold SET released_at = clock_timestamp(), released_by_member_id = $2,
                released_by_team_id = $3
            WHERE id = $1 AND released_at IS NULL
            RETURNING id, scope_type, scope_id, reason, note, set_by_member_id, created_at,
                released_by_member_id, released_at, set_by_team_id, released_by_team_id
            "#,
            id,
            member_id,
            team_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Releases the pauses a team placed that it no longer has authority over: the issue or
    /// team paused is no longer below it, or the team was archived or dismissed (US-18.5).
    /// Neither a member nor a team is recorded as releasing them: the change that moved the work
    /// did.
    pub async fn release_outlived_team_holds(&mut self) -> Result<Vec<HoldRow>, Error> {
        sqlx::query_as!(
            HoldRow,
            r#"
            UPDATE hold h SET released_at = clock_timestamp()
            WHERE h.released_at IS NULL AND h.set_by_team_id IS NOT NULL
              AND (EXISTS (SELECT 1 FROM team t
                      WHERE t.id = h.set_by_team_id AND t.archived_at IS NOT NULL)
                  OR NOT coalesce(subtree_allows(h.set_by_team_id,
                      CASE h.scope_type
                          WHEN 'team' THEN h.scope_id
                          WHEN 'issue' THEN
                              (SELECT i.assignee_team_id FROM issue i WHERE i.id = h.scope_id)
                      END, 'run.resume'), false))
            RETURNING id, scope_type, scope_id, reason, note, set_by_member_id, created_at,
                released_by_member_id, released_at, set_by_team_id, released_by_team_id
            "#,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Holds, active ones first, optionally on one scope.
    pub async fn list_holds(
        &mut self,
        scope: Option<(&str, Uuid)>,
        include_released: bool,
        limit: i64,
    ) -> Result<Vec<HoldRow>, Error> {
        let (scope_type, scope_id) = scope.unzip();
        sqlx::query_as!(
            HoldRow,
            r#"
            SELECT id, scope_type, scope_id, reason, note, set_by_member_id, created_at,
                released_by_member_id, released_at, set_by_team_id, released_by_team_id
            FROM hold
            WHERE ($1::text IS NULL OR (scope_type = $1 AND scope_id = $2))
              AND ($3 OR released_at IS NULL)
            ORDER BY released_at IS NOT NULL, created_at DESC, id DESC
            LIMIT $4
            "#,
            scope_type,
            scope_id,
            include_released,
            limit,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The issues whose runs a hold stopped, which resume when it is released.
    pub async fn issues_stopped_by_hold(&mut self, hold_id: Uuid) -> Result<Vec<Uuid>, Error> {
        sqlx::query_scalar!(
            "SELECT DISTINCT issue_id FROM run WHERE stopped_by_hold_id = $1 ORDER BY issue_id",
            hold_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Whether the organization has queued runs no worker took yet that may be placed now.
    pub async fn has_unplaced_runs(&mut self) -> Result<bool, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT EXISTS (
                SELECT 1 FROM run WHERE state = 'queued' AND stop_reason IS NULL
                  AND (not_before IS NULL OR not_before <= now())
            ) AS "exists!"
            "#
        )
        .fetch_one(self.conn())
        .await
    }
    /// The team an issue is assigned to.
    pub async fn issue_team(&mut self, id: Uuid) -> Result<Option<Uuid>, Error> {
        sqlx::query_scalar!("SELECT assignee_team_id FROM issue WHERE id = $1", id)
            .fetch_optional(self.conn())
            .await
            .map(Option::flatten)
    }

    /// An issue's status, for the orchestrator.
    pub async fn issue_responsible(&mut self, id: Uuid) -> Result<Option<Uuid>, Error> {
        sqlx::query_scalar!("SELECT responsible_member_id FROM issue WHERE id = $1", id)
            .fetch_optional(self.conn())
            .await
    }

    pub async fn issue_status(&mut self, id: Uuid) -> Result<Option<String>, Error> {
        sqlx::query_scalar!("SELECT status FROM issue WHERE id = $1", id)
            .fetch_optional(self.conn())
            .await
    }

    /// An online worker that accepts runs and may take the team's work: the team's own worker
    /// when it is pinned to one, else one of its pool, else any. Also says whether the team is
    /// pinned to a worker.
    pub async fn placement_worker(&mut self, team_id: Uuid) -> Result<(Option<Uuid>, bool), Error> {
        let pinned = sqlx::query_scalar!(
            r#"SELECT target_worker_id IS NOT NULL AS "pinned!" FROM team WHERE id = $1"#,
            team_id,
        )
        .fetch_optional(self.conn())
        .await?
        .unwrap_or(false);
        let worker = sqlx::query_scalar!(
            r#"
            SELECT w.id FROM team t
            JOIN worker w ON (t.target_worker_id IS NULL OR w.id = t.target_worker_id)
                AND (t.target_pool IS NULL OR w.pool = t.target_pool)
            WHERE t.id = $1 AND w.status = 'online' AND w.availability = 'accepting'
            ORDER BY w.last_seen_at DESC NULLS LAST, w.id
            LIMIT 1
            "#,
            team_id,
        )
        .fetch_optional(self.conn())
        .await?;
        Ok((worker, pinned))
    }
}

/// Notifications that orchestration is due now, from any replica's transactions.
pub struct OrchestrationSignals {
    listener: PgListener,
}

impl OrchestrationSignals {
    /// Waits for the next notification. After a lost connection the listener reconnects and
    /// returns at once, since a notification may have been missed.
    pub async fn next(&mut self) -> Result<(), Error> {
        self.listener.try_recv().await.map(drop)
    }
}

impl Db {
    pub async fn orchestration_signals(&self) -> Result<OrchestrationSignals, Error> {
        let mut listener = PgListener::connect_with(&self.pool).await?;
        listener.listen("gremlet_orchestration").await?;
        Ok(OrchestrationSignals { listener })
    }
}

impl System<'_> {
    /// Claims the organizations whose orchestration is due, by pushing each one's due time to
    /// the end of a lease. A crash while working on one leaves it due again when the lease
    /// ends; a change in the meantime makes it due at once. Returns each organization with the
    /// lease time, which [`System::finish_orchestration`] expects.
    pub async fn claim_due_organizations(
        &self,
        lease: time::Duration,
        limit: i64,
    ) -> Result<Vec<(Uuid, OffsetDateTime)>, Error> {
        let lease_seconds = lease.as_seconds_f64();
        let rows = sqlx::query!(
            r#"
            UPDATE orchestration_due SET due_at = now() + make_interval(secs => $1)
            WHERE org_id IN (
                SELECT org_id FROM orchestration_due WHERE due_at <= now()
                ORDER BY due_at LIMIT $2
                FOR UPDATE SKIP LOCKED
            )
            RETURNING org_id, due_at
            "#,
            lease_seconds,
            limit,
        )
        .fetch_all(self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|row| (row.org_id, row.due_at))
            .collect())
    }

    /// Sets when an organization is next due, unless something made it due again while it was
    /// claimed.
    pub async fn finish_orchestration(
        &self,
        org_id: Uuid,
        lease_until: OffsetDateTime,
        next_due: OffsetDateTime,
    ) -> Result<(), Error> {
        sqlx::query!(
            "UPDATE orchestration_due SET due_at = $3 WHERE org_id = $1 AND due_at = $2",
            org_id,
            lease_until,
            next_due,
        )
        .execute(self.pool)
        .await
        .map(drop)
    }
}
