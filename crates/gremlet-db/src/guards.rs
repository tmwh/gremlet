//! The guards on wakes and retries (architecture section 5.9, RUN-16 and ISS-15): the settings
//! they read, the runs a cap counts, the progress a run made, the holds that stop an issue, and
//! ending a run without its worker (RUN-17).

use serde_json::Value;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Error, HoldRow, PlacementRunRow, RunRow, Tenant};

impl Tenant {
    /// The `guards` objects of the organization's settings and of the team's, each null when it
    /// sets none.
    pub async fn guard_settings(&mut self, team_id: Uuid) -> Result<(Value, Value), Error> {
        let row = sqlx::query!(
            r#"
            SELECT o.settings -> 'guards' AS "organization: Value", t.settings -> 'guards' AS "team: Value"
            FROM team t JOIN organization o ON o.id = t.org_id
            WHERE t.id = $1
            "#,
            team_id,
        )
        .fetch_optional(self.conn())
        .await?;
        Ok(row.map_or((Value::Null, Value::Null), |row| {
            (
                row.organization.unwrap_or(Value::Null),
                row.team.unwrap_or(Value::Null),
            )
        }))
    }

    /// The `guards` object of the organization's settings, null when it sets none.
    pub async fn organization_guard_settings(&mut self) -> Result<Value, Error> {
        let org_id = self.org_id;
        let value = sqlx::query_scalar!(
            r#"SELECT settings -> 'guards' AS "guards: Value" FROM organization WHERE id = $1"#,
            org_id,
        )
        .fetch_one(self.conn())
        .await?;
        Ok(value.unwrap_or(Value::Null))
    }

    /// Replaces the `guards` object of the organization's settings.
    pub async fn set_organization_guard_settings(&mut self, guards: &Value) -> Result<(), Error> {
        let org_id = self.org_id;
        sqlx::query!(
            "UPDATE organization SET settings = jsonb_set(settings, '{guards}', $2) WHERE id = $1",
            org_id,
            guards,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// When each run of the issue started since `since`, oldest first.
    pub async fn issue_run_starts(
        &mut self,
        issue_id: Uuid,
        since: OffsetDateTime,
    ) -> Result<Vec<OffsetDateTime>, Error> {
        sqlx::query_scalar!(
            "SELECT started_at FROM run WHERE issue_id = $1 AND started_at > $2 ORDER BY started_at",
            issue_id,
            since,
        )
        .fetch_all(self.conn())
        .await
    }

    /// When each run of the team started since `since`, oldest first.
    pub async fn team_run_starts(
        &mut self,
        team_id: Uuid,
        since: OffsetDateTime,
    ) -> Result<Vec<OffsetDateTime>, Error> {
        sqlx::query_scalar!(
            "SELECT started_at FROM run WHERE team_id = $1 AND started_at > $2 ORDER BY started_at",
            team_id,
            since,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Whether a member's action is among the issue's pending triggers: a cap never holds it.
    pub async fn has_member_trigger(&mut self, issue_id: Uuid) -> Result<bool, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT EXISTS (
                SELECT 1 FROM trigger
                WHERE issue_id = $1 AND consumed_by_run_id IS NULL AND actor_member_id IS NOT NULL
            ) AS "exists!"
            "#,
            issue_id,
        )
        .fetch_one(self.conn())
        .await
    }

    /// Returns a run whose attempt failed to the queue until `not_before`, counting the failure.
    /// The attempt number stays, so whatever the failed attempt still sends is fenced.
    pub async fn requeue_after_failure(
        &mut self,
        id: Uuid,
        attempt: i32,
        not_before: OffsetDateTime,
    ) -> Result<bool, Error> {
        let updated = sqlx::query!(
            r#"
            UPDATE run SET state = 'queued', blocked_reason = 'backoff', blocked_by_issue_id = NULL,
                not_before = $3, failed_attempts = failed_attempts + 1
            WHERE id = $1 AND current_attempt = $2 AND state IN ('starting', 'running', 'ending')
              AND stop_reason IS NULL
            "#,
            id,
            attempt,
            not_before,
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        Ok(updated > 0)
    }

    /// The earliest time a queued run waits for before it may be placed, if one waits.
    pub async fn next_not_before(&mut self) -> Result<Option<OffsetDateTime>, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT min(not_before) FROM run
            WHERE state = 'queued' AND stop_reason IS NULL AND not_before > now()
            "#
        )
        .fetch_one(self.conn())
        .await
    }

    /// Whether the run changed anything (section 5.9): through the toolset it wrote one of
    /// `operations`, or it submitted a deliverable, created an ask or an approval, or
    /// it stored a workspace checkpoint whose tree differs from the one before its own.
    pub async fn run_made_progress(
        &mut self,
        run_id: Uuid,
        operations: &[String],
    ) -> Result<bool, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT EXISTS (SELECT 1 FROM tool_write WHERE run_id = $1 AND operation = ANY($2))
                OR EXISTS (SELECT 1 FROM deliverable WHERE run_id = $1)
                OR EXISTS (SELECT 1 FROM ask WHERE run_id = $1)
                OR EXISTS (SELECT 1 FROM approval WHERE run_id = $1)
                OR EXISTS (
                    SELECT 1 FROM workspace_checkpoint c
                    WHERE c.run_id = $1 AND c.kind IN ('auto', 'run_end')
                      AND c.tree_id IS DISTINCT FROM (
                          SELECT p.tree_id FROM workspace_checkpoint p
                          WHERE p.workspace_id = c.workspace_id AND p.seq < c.seq
                            AND p.run_id IS DISTINCT FROM $1
                          ORDER BY p.seq DESC LIMIT 1))
                AS "progress!"
            "#,
            run_id,
            operations,
        )
        .fetch_one(self.conn())
        .await
    }

    /// Records whether an ended run made progress.
    pub async fn set_made_progress(&mut self, run_id: Uuid, progress: bool) -> Result<(), Error> {
        sqlx::query!(
            "UPDATE run SET made_progress = $2 WHERE id = $1 AND state = 'ended'",
            run_id,
            progress,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Whether the newest ended runs of the issue made progress, newest first, at most `limit`:
    /// only the runs that ended since its last no-progress hold was released, and not the runs a
    /// person stopped. A run a member woke (a comment, an answer, an assignment) counts as
    /// progress, because the guard is for a team that wakes itself. With them, the count a
    /// person gave when releasing that hold, if any.
    pub async fn progress_since_release(
        &mut self,
        issue_id: Uuid,
        limit: i64,
    ) -> Result<(Vec<bool>, Option<i32>), Error> {
        let release = sqlx::query!(
            r#"
            SELECT released_at AS "released_at!", no_progress_runs FROM hold
            WHERE scope_type = 'issue' AND scope_id = $1 AND reason = 'no_progress'
              AND released_at IS NOT NULL
            ORDER BY released_at DESC LIMIT 1
            "#,
            issue_id,
        )
        .fetch_optional(self.conn())
        .await?;
        let since = release.as_ref().map(|release| release.released_at);
        let runs = sqlx::query_scalar!(
            r#"
            SELECT coalesce(made_progress, true) OR EXISTS (
                    SELECT 1 FROM trigger t
                    WHERE t.consumed_by_run_id = run.id AND t.actor_member_id IS NOT NULL
                ) AS "progress!"
            FROM run
            WHERE issue_id = $1 AND state = 'ended' AND outcome <> 'stopped'
              AND ($2::timestamptz IS NULL OR ended_at > $2)
            ORDER BY ended_at DESC, id DESC
            LIMIT $3
            "#,
            issue_id,
            since,
            limit,
        )
        .fetch_all(self.conn())
        .await?;
        Ok((runs, release.and_then(|release| release.no_progress_runs)))
    }

    /// Sets the count of runs without progress the issue may make once this no-progress hold is
    /// released.
    pub async fn set_hold_no_progress_runs(
        &mut self,
        hold_id: Uuid,
        runs: i32,
    ) -> Result<(), Error> {
        sqlx::query!(
            "UPDATE hold SET no_progress_runs = $2 WHERE id = $1 AND reason = 'no_progress'",
            hold_id,
            runs,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// The active holds on one issue: its own, those of an exhausted budget on it, and the
    /// moving hold of a live move that took it, whichever team has it now.
    pub async fn issue_holds(&mut self, issue_id: Uuid) -> Result<Vec<HoldRow>, Error> {
        sqlx::query_as!(
            HoldRow,
            r#"
            SELECT id, scope_type, scope_id, reason, note, set_by_member_id, created_at,
                released_by_member_id, released_at, set_by_team_id, released_by_team_id
            FROM hold
            WHERE released_at IS NULL
              AND ((scope_type = 'issue' AND scope_id = $1)
                OR (scope_type = 'budget' AND EXISTS (
                    SELECT 1 FROM budget b
                    WHERE b.id = hold.scope_id AND b.scope_type = 'issue' AND b.scope_id = $1))
                OR id IN (
                    SELECT r.hold_id FROM relocation_issue ri
                    JOIN relocation r ON r.id = ri.relocation_id
                    WHERE ri.issue_id = $1 AND ri.live AND r.hold_id IS NOT NULL))
            ORDER BY created_at, id
            "#,
            issue_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// What the scheduler would read for a run of the issue by the team, before the run exists:
    /// the issue's responsible member, and now as the time it was queued.
    pub async fn placement_candidate(
        &mut self,
        issue_id: Uuid,
        team_id: Uuid,
    ) -> Result<Option<PlacementRunRow>, Error> {
        sqlx::query_as!(
            PlacementRunRow,
            r#"
            SELECT gen_random_uuid() AS "id!", i.id AS issue_id, t.id AS team_id, t.project_id,
                i.responsible_member_id, t.harness, t.harness_version_pin,
                CASE WHEN i.target_worker_id IS NOT NULL OR i.target_pool IS NOT NULL
                    THEN i.target_worker_id ELSE t.target_worker_id END AS target_worker_id,
                CASE WHEN i.target_worker_id IS NOT NULL OR i.target_pool IS NOT NULL
                    THEN i.target_pool ELSE t.target_pool END AS target_pool,
                p.default_pool, now() AS "queued_at!",
                (SELECT a.worker_id FROM run_attempt a JOIN run past ON past.id = a.run_id
                 WHERE past.issue_id = i.id AND a.phase <> 'rejected'
                   AND a.created_at > COALESCE(
                       (SELECT max(rel.cut_at) FROM relocation_issue ri
                        JOIN relocation rel ON rel.id = ri.relocation_id
                        WHERE ri.issue_id = i.id AND ri.state = 'moved'),
                       '-infinity')
                 ORDER BY a.created_at DESC LIMIT 1) AS last_worker_id
            FROM issue i
            JOIN team t ON t.id = $2
            JOIN project p ON p.id = t.project_id
            WHERE i.id = $1
            "#,
            issue_id,
            team_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Ends the run's current attempt as lost and moves the run to a new attempt number that no
    /// placement holds, so whatever the old attempt still sends is fenced (section 5.6). Returns
    /// the attempt that was lost, or None when the run has ended.
    pub async fn force_attempt_lost(&mut self, run_id: Uuid) -> Result<Option<i32>, Error> {
        let lost = sqlx::query_scalar!(
            r#"
            UPDATE run SET current_attempt = current_attempt + 1
            WHERE id = $1 AND state <> 'ended'
            RETURNING current_attempt - 1 AS "attempt!"
            "#,
            run_id,
        )
        .fetch_optional(self.conn())
        .await?;
        if let Some(attempt) = lost {
            sqlx::query!(
                r#"
                UPDATE run_attempt SET phase = 'lost', end_reason = 'forced', ended_at = now()
                WHERE run_id = $1 AND attempt = $2
                  AND phase NOT IN ('ended', 'rejected', 'fenced', 'lost')
                "#,
                run_id,
                attempt,
            )
            .execute(self.conn())
            .await?;
        }
        Ok(lost)
    }

    /// Sets the detail of an ended run's outcome.
    pub async fn set_outcome_detail(&mut self, run_id: Uuid, detail: &str) -> Result<(), Error> {
        sqlx::query!(
            "UPDATE run SET outcome_detail = $2 WHERE id = $1 AND state = 'ended'",
            run_id,
            detail,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Clears the recovery mark of the runs that moved on from a state that should be brief, and
    /// locks the runs to mark (section 5.9): starting or ending longer than `brief`, or running
    /// while the worker's link has been offline past its pool's grace period.
    pub async fn lock_runs_needing_recovery(
        &mut self,
        brief: time::Duration,
    ) -> Result<Vec<Uuid>, Error> {
        let seconds = brief.as_seconds_f64();
        sqlx::query!(
            r#"
            UPDATE run SET needs_recovery_since = NULL
            WHERE needs_recovery_since IS NOT NULL
              AND NOT (
                  (state IN ('starting', 'ending')
                    AND state_changed_at <= now() - make_interval(secs => $1))
                  OR (state = 'running' AND EXISTS (
                      SELECT 1 FROM run_attempt a
                      JOIN worker w ON w.id = a.worker_id
                      LEFT JOIN worker_pool p ON p.org_id = w.org_id AND p.name = w.pool
                      WHERE a.run_id = run.id AND a.attempt = run.current_attempt
                        AND a.worker_link = 'offline'
                        AND a.worker_offline_since
                            <= now() - make_interval(secs => coalesce(p.grace_seconds, 600)))))
            "#,
            seconds,
        )
        .execute(self.conn())
        .await?;
        sqlx::query_scalar!(
            r#"
            SELECT id FROM run
            WHERE needs_recovery_since IS NULL
              AND ((state IN ('starting', 'ending')
                    AND state_changed_at <= now() - make_interval(secs => $1))
                OR (state = 'running' AND EXISTS (
                    SELECT 1 FROM run_attempt a
                    JOIN worker w ON w.id = a.worker_id
                    LEFT JOIN worker_pool p ON p.org_id = w.org_id AND p.name = w.pool
                    WHERE a.run_id = run.id AND a.attempt = run.current_attempt
                      AND a.worker_link = 'offline'
                      AND a.worker_offline_since
                          <= now() - make_interval(secs => coalesce(p.grace_seconds, 600)))))
            ORDER BY id
            FOR UPDATE SKIP LOCKED
            "#,
            seconds,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Marks one run locked by [`Self::lock_runs_needing_recovery`] as needing recovery and
    /// returns it.
    pub async fn mark_needs_recovery(&mut self, run_id: Uuid) -> Result<Option<RunRow>, Error> {
        sqlx::query_as!(
            RunRow,
            r#"
            UPDATE run SET needs_recovery_since = now()
            WHERE id = $1 AND needs_recovery_since IS NULL
            RETURNING id, issue_id, team_id, responsible_member_id, state, blocked_reason, stop_reason,
                stopped_by_hold_id, blocked_by_issue_id, current_attempt, outcome, outcome_detail, note, compactions,
                not_before, failed_attempts, made_progress, needs_recovery_since, started_at, ended_at
            "#,
            run_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Which of `issue_ids` have a run that needs recovery.
    pub async fn issues_needing_recovery(
        &mut self,
        issue_ids: &[Uuid],
    ) -> Result<Vec<Uuid>, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT DISTINCT issue_id AS "issue_id!" FROM run
            WHERE issue_id = ANY($1) AND needs_recovery_since IS NOT NULL AND state <> 'ended'
            "#,
            issue_ids,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Whether the attempt was placed on `worker_id` and the platform has moved on without it:
    /// it is fenced or lost. Such a worker may still store what it held as a leftover checkpoint.
    pub async fn attempt_left_behind(
        &mut self,
        run_id: Uuid,
        attempt: i32,
        worker_id: Uuid,
    ) -> Result<bool, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT EXISTS (
                SELECT 1 FROM run_attempt
                WHERE run_id = $1 AND attempt = $2 AND worker_id = $3
                  AND phase IN ('fenced', 'lost')
            ) AS "exists!"
            "#,
            run_id,
            attempt,
            worker_id,
        )
        .fetch_one(self.conn())
        .await
    }

    /// The issues `issue_id` waits on through its open waits on other issues, oldest wait first.
    pub async fn waited_issues(&mut self, issue_id: Uuid) -> Result<Vec<Uuid>, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT waited_issue_id AS "waited_issue_id!" FROM wait
            WHERE issue_id = $1 AND kind = 'issue' AND resolved_at IS NULL
            ORDER BY created_at, id
            "#,
            issue_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The issues whose stuck cause the orchestrator keeps: those with an open wait on another
    /// issue, and those that still show a cause.
    pub async fn issues_to_unstick(&mut self) -> Result<Vec<Uuid>, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT issue_id AS "issue_id!" FROM wait
            WHERE kind = 'issue' AND resolved_at IS NULL
            UNION
            SELECT id FROM issue WHERE stuck_source_issue_id IS NOT NULL
            "#,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Stores why the issue cannot move and the issue the cause is on, or clears both. Returns
    /// the issue's responsible member when that changed anything.
    pub async fn set_stuck(
        &mut self,
        issue_id: Uuid,
        stuck: Option<(Uuid, &serde_json::Value)>,
    ) -> Result<Option<Uuid>, Error> {
        let (source, cause) =
            stuck.map_or((None, None), |(source, cause)| (Some(source), Some(cause)));
        sqlx::query_scalar!(
            r#"
            UPDATE issue SET stuck_source_issue_id = $2, stuck_cause = $3
            WHERE id = $1
              AND (stuck_source_issue_id IS DISTINCT FROM $2 OR stuck_cause IS DISTINCT FROM $3)
            RETURNING responsible_member_id
            "#,
            issue_id,
            source,
            cause,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Whether any issue shows this cause on this issue.
    pub async fn stuck_on(&mut self, source_issue_id: Uuid, cause: &str) -> Result<bool, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT EXISTS (
                SELECT 1 FROM issue
                WHERE stuck_source_issue_id = $1 AND stuck_cause->>'cause' = $2
            ) AS "exists!"
            "#,
            source_issue_id,
            cause,
        )
        .fetch_one(self.conn())
        .await
    }

    /// The stored stuck causes of `issue_ids`: each issue, the issue its cause is on, and the
    /// cause.
    pub async fn issues_stuck(
        &mut self,
        issue_ids: &[Uuid],
    ) -> Result<Vec<(Uuid, Uuid, serde_json::Value)>, Error> {
        let rows = sqlx::query!(
            r#"
            SELECT id, stuck_source_issue_id AS "source!", stuck_cause AS "cause!" FROM issue
            WHERE id = ANY($1) AND stuck_source_issue_id IS NOT NULL
            "#,
            issue_ids,
        )
        .fetch_all(self.conn())
        .await?;
        Ok(rows
            .into_iter()
            .map(|row| (row.id, row.source, row.cause))
            .collect())
    }

    /// The issues assigned to `team_id` that show a stuck cause, oldest first.
    pub async fn team_stuck_issues(&mut self, team_id: Uuid) -> Result<Vec<Uuid>, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT id FROM issue
            WHERE assignee_team_id = $1 AND stuck_source_issue_id IS NOT NULL
            ORDER BY created_at, id
            "#,
            team_id,
        )
        .fetch_all(self.conn())
        .await
    }
}
