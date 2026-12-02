//! Moves of a team or an issue to another worker (architecture section 6.6, WRK-12, WP-14).

use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Error, Tenant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelocationRow {
    pub id: Uuid,
    pub team_id: Uuid,
    pub issue_id: Option<Uuid>,
    pub target_worker_id: Option<Uuid>,
    pub target_pool: Option<String>,
    pub requested_by_member_id: Uuid,
    pub state: String,
    pub detail: Option<String>,
    pub ask_id: Option<Uuid>,
    pub hold_id: Option<Uuid>,
    pub missing: Option<String>,
    pub created_at: OffsetDateTime,
    pub cut_at: Option<OffsetDateTime>,
    pub finished_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelocationIssueRow {
    pub relocation_id: Uuid,
    pub issue_id: Uuid,
    pub source_worker_id: Option<Uuid>,
    pub run_id: Option<Uuid>,
    pub command_id: Option<Uuid>,
    pub checkpoint_id: Option<Uuid>,
    pub state: String,
    pub detail: Option<String>,
    pub restored_at: Option<OffsetDateTime>,
    pub source_released_at: Option<OffsetDateTime>,
    pub source_newer: bool,
    /// A run of the issue went back to the source after the cut-over, so the copy there is no
    /// longer this move's: it is the issue's ordinary workspace on that worker.
    pub back_on_source: bool,
}

#[derive(Debug, Clone)]
pub struct NewRelocation<'a> {
    pub id: Uuid,
    pub team_id: Uuid,
    pub issue_id: Option<Uuid>,
    pub target_worker_id: Option<Uuid>,
    pub target_pool: Option<&'a str>,
    pub requested_by_member_id: Uuid,
    pub state: &'a str,
}

/// A source copy whose issue moved and whose time to be deleted has come: the worker that still
/// holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceCopyRow {
    pub relocation_id: Uuid,
    pub issue_id: Uuid,
    pub source_worker_id: Uuid,
}

impl Tenant {
    /// Records a move. Fails on the unique index when the team already has a move under way.
    pub async fn insert_relocation(
        &mut self,
        new: &NewRelocation<'_>,
    ) -> Result<RelocationRow, Error> {
        let org = self.org_id;
        sqlx::query_as!(
            RelocationRow,
            r#"
            INSERT INTO relocation (id, org_id, team_id, issue_id, target_worker_id, target_pool,
                requested_by_member_id, state)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            RETURNING id, team_id, issue_id, target_worker_id, target_pool, requested_by_member_id,
                state, detail, ask_id, hold_id, missing, created_at, cut_at, finished_at
            "#,
            new.id,
            org,
            new.team_id,
            new.issue_id,
            new.target_worker_id,
            new.target_pool,
            new.requested_by_member_id,
            new.state,
        )
        .fetch_one(self.conn())
        .await
    }

    pub async fn get_relocation(&mut self, id: Uuid) -> Result<Option<RelocationRow>, Error> {
        sqlx::query_as!(
            RelocationRow,
            r#"
            SELECT id, team_id, issue_id, target_worker_id, target_pool, requested_by_member_id,
                state, detail, ask_id, hold_id, missing, created_at, cut_at, finished_at
            FROM relocation WHERE id = $1
            "#,
            id,
        )
        .fetch_optional(self.conn())
        .await
    }

    pub async fn lock_relocation(&mut self, id: Uuid) -> Result<Option<RelocationRow>, Error> {
        sqlx::query_as!(
            RelocationRow,
            r#"
            SELECT id, team_id, issue_id, target_worker_id, target_pool, requested_by_member_id,
                state, detail, ask_id, hold_id, missing, created_at, cut_at, finished_at
            FROM relocation WHERE id = $1
            FOR UPDATE
            "#,
            id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// The team's move that has not finished, if any.
    pub async fn unfinished_relocation(
        &mut self,
        team_id: Uuid,
    ) -> Result<Option<RelocationRow>, Error> {
        sqlx::query_as!(
            RelocationRow,
            r#"
            SELECT id, team_id, issue_id, target_worker_id, target_pool, requested_by_member_id,
                state, detail, ask_id, hold_id, missing, created_at, cut_at, finished_at
            FROM relocation WHERE team_id = $1 AND finished_at IS NULL
            "#,
            team_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// The moves that have not finished, oldest first.
    pub async fn unfinished_relocations(
        &mut self,
        skip: &[Uuid],
        limit: i64,
    ) -> Result<Vec<Uuid>, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT id FROM relocation WHERE finished_at IS NULL AND id <> ALL($1)
            ORDER BY created_at, id
            LIMIT $2
            "#,
            skip,
            limit,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The unfinished move other than `except` that takes the issue: one of the issue alone,
    /// or a team's move whose cut-over took it, whichever team has the issue now.
    pub async fn issue_moving(
        &mut self,
        issue_id: Uuid,
        except: Option<Uuid>,
    ) -> Result<Option<Uuid>, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT r.id FROM relocation r
            WHERE r.finished_at IS NULL AND r.id IS DISTINCT FROM $2
              AND (r.issue_id = $1 OR EXISTS (
                  SELECT 1 FROM relocation_issue ri
                  WHERE ri.relocation_id = r.id AND ri.issue_id = $1))
            ORDER BY r.created_at
            LIMIT 1
            "#,
            issue_id,
            except,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Whether the move's cut-over began at least `seconds` ago, by the database's clock.
    pub async fn cut_waited(&mut self, id: Uuid, seconds: f64) -> Result<bool, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT COALESCE(cut_at <= now() - make_interval(secs => $2), false) AS "waited!"
            FROM relocation WHERE id = $1
            "#,
            id,
            seconds,
        )
        .fetch_one(self.conn())
        .await
    }

    /// Records what went wrong with a move's last step, leaving its state as it is.
    pub async fn set_relocation_detail(&mut self, id: Uuid, detail: &str) -> Result<(), Error> {
        sqlx::query!(
            "UPDATE relocation SET detail = $2 WHERE id = $1",
            id,
            detail,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Moves of a team, or of one issue (including the team moves that took it), newest first.
    pub async fn list_relocations(
        &mut self,
        team_id: Option<Uuid>,
        issue_id: Option<Uuid>,
        before: Option<Uuid>,
        limit: i64,
    ) -> Result<Vec<RelocationRow>, Error> {
        sqlx::query_as!(
            RelocationRow,
            r#"
            SELECT id, team_id, issue_id, target_worker_id, target_pool, requested_by_member_id,
                state, detail, ask_id, hold_id, missing, created_at, cut_at, finished_at
            FROM relocation r
            WHERE ($1::uuid IS NULL OR r.team_id = $1)
              AND ($2::uuid IS NULL OR r.issue_id = $2
                OR EXISTS (SELECT 1 FROM relocation_issue ri
                           WHERE ri.relocation_id = r.id AND ri.issue_id = $2))
              AND ($3::uuid IS NULL OR r.id < $3)
            ORDER BY r.id DESC
            LIMIT $4
            "#,
            team_id,
            issue_id,
            before,
            limit,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Sets a move's state, and its detail when given; a final state also sets finished_at and
    /// lets go of the issues the move took.
    pub async fn set_relocation_state(
        &mut self,
        id: Uuid,
        state: &str,
        detail: Option<&str>,
    ) -> Result<(), Error> {
        sqlx::query!(
            r#"
            WITH moved AS (
                UPDATE relocation SET state = $2, detail = COALESCE($3, detail),
                    finished_at = CASE WHEN $2 IN ('done', 'failed', 'cancelled') THEN now() END
                WHERE id = $1
                RETURNING finished_at
            )
            UPDATE relocation_issue SET live = false
            WHERE relocation_id = $1 AND live
              AND EXISTS (SELECT 1 FROM moved WHERE finished_at IS NOT NULL)
            "#,
            id,
            state,
            detail,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    pub async fn set_relocation_ask(
        &mut self,
        id: Uuid,
        ask_id: Option<Uuid>,
    ) -> Result<(), Error> {
        sqlx::query!(
            "UPDATE relocation SET ask_id = $2 WHERE id = $1",
            id,
            ask_id
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// The cut-over began: the hold that stops the runs, and when.
    pub async fn set_relocation_cut(&mut self, id: Uuid, hold_id: Uuid) -> Result<(), Error> {
        sqlx::query!(
            "UPDATE relocation SET state = 'cutting', hold_id = $2, cut_at = now() WHERE id = $1",
            id,
            hold_id,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Adds to what the platform's copies lack, one line per issue.
    pub async fn add_relocation_missing(&mut self, id: Uuid, line: &str) -> Result<(), Error> {
        sqlx::query!(
            r#"
            UPDATE relocation
            SET missing = left(CASE WHEN missing IS NULL THEN $2 ELSE missing || E'\n' || $2 END, 2000)
            WHERE id = $1
            "#,
            id,
            line,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    pub async fn insert_relocation_issue(
        &mut self,
        relocation_id: Uuid,
        issue_id: Uuid,
        source_worker_id: Option<Uuid>,
        run_id: Option<Uuid>,
    ) -> Result<(), Error> {
        let org = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO relocation_issue (relocation_id, org_id, issue_id, source_worker_id, run_id)
            VALUES ($1, $2, $3, $4, $5)
            "#,
            relocation_id,
            org,
            issue_id,
            source_worker_id,
            run_id,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    pub async fn relocation_issues(
        &mut self,
        relocation_id: Uuid,
    ) -> Result<Vec<RelocationIssueRow>, Error> {
        sqlx::query_as!(
            RelocationIssueRow,
            r#"
            SELECT ri.relocation_id, ri.issue_id, ri.source_worker_id, ri.run_id, ri.command_id,
                ri.checkpoint_id, ri.state, ri.detail, ri.restored_at, ri.source_released_at,
                ri.source_newer,
                EXISTS (SELECT 1 FROM run_attempt a JOIN run past ON past.id = a.run_id
                        WHERE past.issue_id = ri.issue_id
                          AND a.worker_id = ri.source_worker_id
                          AND a.created_at > r.cut_at) AS "back_on_source!"
            FROM relocation_issue ri JOIN relocation r ON r.id = ri.relocation_id
            WHERE ri.relocation_id = $1
            ORDER BY ri.issue_id
            "#,
            relocation_id,
        )
        .fetch_all(self.conn())
        .await
    }

    pub async fn set_relocation_command(
        &mut self,
        relocation_id: Uuid,
        issue_id: Uuid,
        command_id: Uuid,
    ) -> Result<(), Error> {
        sqlx::query!(
            "UPDATE relocation_issue SET command_id = $3 WHERE relocation_id = $1 AND issue_id = $2",
            relocation_id,
            issue_id,
            command_id,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// The issue moves with its last checkpoint: its source may hold newer work.
    pub async fn set_source_newer(
        &mut self,
        relocation_id: Uuid,
        issue_id: Uuid,
    ) -> Result<(), Error> {
        sqlx::query!(
            "UPDATE relocation_issue SET source_newer = true WHERE relocation_id = $1 AND issue_id = $2",
            relocation_id,
            issue_id,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Whether `worker_id` is the source of a move of the issue that may hold newer work than
    /// the platform has, and still keeps its copy: a checkpoint it sends now is a leftover.
    pub async fn source_left_behind(
        &mut self,
        issue_id: Uuid,
        worker_id: Uuid,
    ) -> Result<bool, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT EXISTS (
                SELECT 1 FROM relocation_issue
                WHERE issue_id = $1 AND source_worker_id = $2 AND source_newer
                  AND state = 'moved' AND source_released_at IS NULL
            ) AS "exists!"
            "#,
            issue_id,
            worker_id,
        )
        .fetch_one(self.conn())
        .await
    }

    pub async fn set_relocation_issue(
        &mut self,
        relocation_id: Uuid,
        issue_id: Uuid,
        state: &str,
        checkpoint_id: Option<Uuid>,
        detail: Option<&str>,
    ) -> Result<(), Error> {
        sqlx::query!(
            r#"
            UPDATE relocation_issue
            SET state = $3, checkpoint_id = COALESCE($4, checkpoint_id), detail = COALESCE($5, detail)
            WHERE relocation_id = $1 AND issue_id = $2
            "#,
            relocation_id,
            issue_id,
            state,
            checkpoint_id,
            detail,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Every issue of the move that is still pending becomes moved.
    pub async fn finish_relocation_issues(&mut self, relocation_id: Uuid) -> Result<(), Error> {
        sqlx::query!(
            "UPDATE relocation_issue SET state = 'moved' WHERE relocation_id = $1 AND state = 'checkpointed'",
            relocation_id,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// The run's attempt reached running: if its issue moved off another worker than the
    /// attempt's, the target has restored it.
    pub async fn confirm_restored(&mut self, run_id: Uuid, attempt: i32) -> Result<(), Error> {
        sqlx::query!(
            r#"
            UPDATE relocation_issue ri SET restored_at = now()
            FROM run r JOIN run_attempt a ON a.run_id = r.id
            WHERE r.id = $1 AND a.attempt = $2 AND ri.issue_id = r.issue_id
              AND ri.state = 'moved' AND ri.restored_at IS NULL
              AND ri.source_released_at IS NULL
              AND ri.source_worker_id IS DISTINCT FROM a.worker_id
            "#,
            run_id,
            attempt,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// The source copies to delete now, or with `only` that one copy if it is: the target
    /// restored an issue whose source holds nothing newer, or the cut-over is at least
    /// `kept_seconds` old by the database's clock. A copy a run went back to after the cut-over
    /// is the issue's ordinary workspace on that worker, and never due.
    pub async fn source_copies_due(
        &mut self,
        kept_seconds: f64,
        only: Option<(Uuid, Uuid)>,
        limit: i64,
    ) -> Result<Vec<SourceCopyRow>, Error> {
        sqlx::query_as!(
            SourceCopyRow,
            r#"
            SELECT ri.relocation_id, ri.issue_id, ri.source_worker_id AS "source_worker_id!"
            FROM relocation_issue ri
            JOIN relocation r ON r.id = ri.relocation_id
            WHERE ri.state = 'moved' AND ri.source_released_at IS NULL
              AND ri.source_worker_id IS NOT NULL
              AND ($2::uuid IS NULL OR (ri.relocation_id = $2 AND ri.issue_id = $3))
              AND ((ri.restored_at IS NOT NULL AND NOT ri.source_newer)
                OR r.cut_at <= now() - make_interval(secs => $1))
              AND NOT EXISTS (SELECT 1 FROM run_attempt a JOIN run past ON past.id = a.run_id
                              WHERE past.issue_id = ri.issue_id
                                AND a.worker_id = ri.source_worker_id
                                AND a.created_at > r.cut_at)
            ORDER BY r.cut_at, ri.issue_id
            LIMIT $4
            FOR UPDATE OF ri SKIP LOCKED
            "#,
            kept_seconds,
            only.map(|(relocation, _)| relocation),
            only.map(|(_, issue)| issue),
            limit,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The workers other than `holder` that hold a copy of the issue's workspace a move handed
    /// to the issue: a run went back to a move's source after its cut-over, and the issue left
    /// that worker since without a move. A copy a later move keeps is that move's to delete.
    pub async fn handed_over_copies(
        &mut self,
        issue_id: Uuid,
        holder: Option<Uuid>,
    ) -> Result<Vec<Uuid>, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT DISTINCT ri.source_worker_id AS "worker_id!"
            FROM relocation_issue ri
            JOIN relocation r ON r.id = ri.relocation_id
            WHERE ri.issue_id = $1 AND ri.state = 'moved' AND ri.source_released_at IS NULL
              AND ri.source_worker_id IS NOT NULL
              AND ri.source_worker_id IS DISTINCT FROM $2
              AND EXISTS (SELECT 1 FROM run_attempt a JOIN run past ON past.id = a.run_id
                          WHERE past.issue_id = ri.issue_id
                            AND a.worker_id = ri.source_worker_id
                            AND a.created_at > r.cut_at)
              AND NOT EXISTS (
                  SELECT 1 FROM relocation_issue later
                  JOIN relocation lr ON lr.id = later.relocation_id
                  WHERE later.issue_id = ri.issue_id
                    AND later.source_worker_id = ri.source_worker_id
                    AND later.state = 'moved' AND later.source_released_at IS NULL
                    AND NOT EXISTS (SELECT 1 FROM run_attempt a JOIN run past ON past.id = a.run_id
                                    WHERE past.issue_id = later.issue_id
                                      AND a.worker_id = later.source_worker_id
                                      AND a.created_at > lr.cut_at))
            "#,
            issue_id,
            holder,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The worker was told to delete its copy of the issue's workspace: every move that kept
    /// or handed over that copy has released it.
    pub async fn set_copies_released(
        &mut self,
        issue_id: Uuid,
        worker_id: Uuid,
    ) -> Result<(), Error> {
        sqlx::query!(
            r#"
            UPDATE relocation_issue SET source_released_at = now()
            WHERE issue_id = $1 AND source_worker_id = $2 AND state = 'moved'
              AND source_released_at IS NULL
            "#,
            issue_id,
            worker_id,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    pub async fn set_source_released(
        &mut self,
        relocation_id: Uuid,
        issue_id: Uuid,
    ) -> Result<(), Error> {
        sqlx::query!(
            r#"
            UPDATE relocation_issue SET source_released_at = now()
            WHERE relocation_id = $1 AND issue_id = $2
            "#,
            relocation_id,
            issue_id,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// The open issues assigned to the team, oldest first.
    pub async fn open_issues_of_team(&mut self, team_id: Uuid) -> Result<Vec<Uuid>, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT id FROM issue
            WHERE assignee_team_id = $1 AND closed_at IS NULL AND archived_at IS NULL
            ORDER BY created_at, id
            "#,
            team_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Sets the issue's own target; both null clears it.
    pub async fn set_issue_target(
        &mut self,
        issue_id: Uuid,
        worker_id: Option<Uuid>,
        pool: Option<&str>,
    ) -> Result<(), Error> {
        sqlx::query!(
            "UPDATE issue SET target_worker_id = $2, target_pool = $3 WHERE id = $1",
            issue_id,
            worker_id,
            pool,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Clears the own targets of the team's issues.
    pub async fn clear_issue_targets_of_team(&mut self, team_id: Uuid) -> Result<(), Error> {
        sqlx::query!(
            r#"
            UPDATE issue SET target_worker_id = NULL, target_pool = NULL
            WHERE assignee_team_id = $1 AND (target_worker_id IS NOT NULL OR target_pool IS NOT NULL)
            "#,
            team_id,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Sets the team's target.
    pub async fn set_team_target(
        &mut self,
        team_id: Uuid,
        worker_id: Option<Uuid>,
        pool: Option<&str>,
    ) -> Result<(), Error> {
        sqlx::query!(
            r#"
            UPDATE team SET target_worker_id = $2, target_pool = $3, updated_at = now(),
                config_revision = config_revision + 1
            WHERE id = $1
            "#,
            team_id,
            worker_id,
            pool,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// The own targets of these issues, for those that have one.
    pub async fn issue_targets(
        &mut self,
        issue_ids: &[Uuid],
    ) -> Result<Vec<(Uuid, Option<Uuid>, Option<String>)>, Error> {
        let rows = sqlx::query!(
            r#"
            SELECT id, target_worker_id, target_pool FROM issue
            WHERE id = ANY($1) AND (target_worker_id IS NOT NULL OR target_pool IS NOT NULL)
            "#,
            issue_ids,
        )
        .fetch_all(self.conn())
        .await?;
        Ok(rows
            .into_iter()
            .map(|row| (row.id, row.target_worker_id, row.target_pool))
            .collect())
    }

    /// The team's sessions of these issues move, or arrive: their state, and with `home` set
    /// their home worker.
    pub async fn set_sessions_moving(
        &mut self,
        team_id: Uuid,
        issue_ids: &[Uuid],
        state: &str,
        home: Option<Option<Uuid>>,
    ) -> Result<(), Error> {
        sqlx::query!(
            r#"
            UPDATE session SET state = $3,
                home_worker_id = CASE WHEN $4 THEN $5 ELSE home_worker_id END
            WHERE team_id = $1 AND issue_id = ANY($2) AND state <> 'archived'
            "#,
            team_id,
            issue_ids,
            state,
            home.is_some(),
            home.flatten(),
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Locks the team's row for the rest of the transaction, so that two moves of it cannot
    /// both be checked and started.
    pub async fn lock_team(&mut self, team_id: Uuid) -> Result<(), Error> {
        sqlx::query!("SELECT id FROM team WHERE id = $1 FOR UPDATE", team_id)
            .fetch_optional(self.conn())
            .await?;
        Ok(())
    }

    /// Makes the organization's orchestration due now.
    pub async fn wake_orchestration(&mut self) -> Result<(), Error> {
        let org = self.org_id;
        sqlx::query!("SELECT orchestration_wake($1, now())", org)
            .execute(self.conn())
            .await?;
        Ok(())
    }

    /// Whether the team has a session of the issue.
    pub async fn has_session(&mut self, issue_id: Uuid, team_id: Uuid) -> Result<bool, Error> {
        sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM session WHERE issue_id = $1 AND team_id = $2) AS "found!""#,
            issue_id,
            team_id,
        )
        .fetch_one(self.conn())
        .await
    }

    /// Whether the worker acknowledged the command, and whether it was queued at least
    /// `seconds` ago by the database's clock.
    pub async fn command_waited(
        &mut self,
        id: Uuid,
        seconds: f64,
    ) -> Result<Option<(bool, bool)>, Error> {
        let row = sqlx::query!(
            r#"
            SELECT acked_at IS NOT NULL AS "acked!",
                created_at <= now() - make_interval(secs => $2) AS "waited!"
            FROM worker_command WHERE id = $1
            "#,
            id,
            seconds,
        )
        .fetch_optional(self.conn())
        .await?;
        Ok(row.map(|row| (row.acked, row.waited)))
    }
}
