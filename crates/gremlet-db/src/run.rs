use serde_json::Value;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Error, Tenant};

/// Attempt phases after which an attempt sends nothing more.
pub const FINISHED_PHASES: &[&str] = &["ended", "rejected", "fenced", "lost"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamSessionRow {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub team_id: Uuid,
    pub harness: String,
    pub harness_session_id: Option<String>,
    pub state: String,
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionAgentRow {
    pub id: Uuid,
    pub session_id: Uuid,
    pub agent_id: Option<Uuid>,
    pub kind: String,
    pub native_ref: String,
    pub parent_id: Option<Uuid>,
    pub label: String,
    pub first_run_id: Uuid,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttemptRow {
    pub run_id: Uuid,
    pub attempt: i32,
    pub worker_id: Uuid,
    pub session_id: Uuid,
    pub workspace_id: String,
    pub phase: String,
    pub acked_seq: i64,
    pub harness_session_id: Option<String>,
    pub end_reason: Option<String>,
    pub end_report: Option<Value>,
    pub reject_reason: Option<String>,
    pub worker_link: String,
    pub worker_offline_since: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
    pub ended_at: Option<OffsetDateTime>,
    /// The worker's login the attempt used, once placement chose one.
    pub account_id: Option<Uuid>,
    /// The organization's key the attempt used, once placement chose it.
    pub organization_key_id: Option<Uuid>,
}

impl AttemptRow {
    pub fn finished(&self) -> bool {
        FINISHED_PHASES.contains(&self.phase.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandRow {
    pub id: Uuid,
    pub kind: String,
    pub run_id: Option<Uuid>,
    pub attempt: Option<i32>,
    pub comment_id: Option<Uuid>,
    pub payload: Value,
    pub delivered_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone)]
pub struct NewCommand<'a> {
    pub id: Uuid,
    pub worker_id: Uuid,
    pub kind: &'a str,
    pub run: Option<(Uuid, i32)>,
    pub comment_id: Option<Uuid>,
    pub payload: &'a Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TranscriptRow {
    pub issue_id: Uuid,
    pub seq: i64,
    pub run_id: Uuid,
    pub attempt: Option<i32>,
    pub attempt_seq: Option<i64>,
    pub session_agent_id: Option<Uuid>,
    pub kind: String,
    pub item_id: String,
    pub payload: Value,
    pub occurred_at: OffsetDateTime,
    pub backfilled: bool,
}

/// An event to append to an issue's transcript. A worker's event carries its attempt and
/// sequence number; one the platform writes has neither.
#[derive(Debug, Clone)]
pub struct NewEvent {
    pub attempt: Option<(i32, i64)>,
    pub session_agent_id: Option<Uuid>,
    pub kind: String,
    pub item_id: String,
    pub payload: Value,
    pub occurred_at: OffsetDateTime,
    pub backfilled: bool,
}

/// Which events of an issue to read.
#[derive(Debug, Clone, Default)]
pub struct TranscriptFilter {
    pub after: i64,
    pub limit: i64,
    pub session_agent_id: Option<Uuid>,
    pub run_id: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingAnswer {
    pub state: String,
}

impl Tenant {
    /// The team's session of an issue, created on first use.
    pub async fn session_for(
        &mut self,
        issue_id: Uuid,
        team_id: Uuid,
        harness: &str,
    ) -> Result<TeamSessionRow, Error> {
        let org = self.org_id;
        sqlx::query_as!(
            TeamSessionRow,
            r#"
            INSERT INTO session (id, org_id, issue_id, team_id, harness)
            VALUES ($1, $2, $3, $4, $5)
            ON CONFLICT (issue_id, team_id) DO UPDATE SET state = session.state
            RETURNING id, issue_id, team_id, harness, harness_session_id, state, created_at
            "#,
            Uuid::now_v7(),
            org,
            issue_id,
            team_id,
            harness,
        )
        .fetch_one(self.conn())
        .await
    }

    pub async fn set_session_harness_id(
        &mut self,
        session_id: Uuid,
        harness_session_id: &str,
        worker_id: Uuid,
    ) -> Result<(), Error> {
        sqlx::query!(
            "UPDATE session SET harness_session_id = $2, home_worker_id = $3 WHERE id = $1",
            session_id,
            harness_session_id,
            worker_id,
        )
        .execute(self.conn())
        .await
        .map(drop)
    }

    pub async fn sessions_of_issue(
        &mut self,
        issue_id: Uuid,
    ) -> Result<Vec<TeamSessionRow>, Error> {
        sqlx::query_as!(
            TeamSessionRow,
            r#"
            SELECT id, issue_id, team_id, harness, harness_session_id, state, created_at
            FROM session WHERE issue_id = $1 ORDER BY id
            "#,
            issue_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The session agent the worker names `native_ref`, created on first sight.
    pub async fn session_agent(
        &mut self,
        session_id: Uuid,
        native_ref: &str,
        agent_id: Option<Uuid>,
        run_id: Uuid,
    ) -> Result<Uuid, Error> {
        let org = self.org_id;
        let kind = if native_ref == "lead" {
            "lead"
        } else {
            "subagent"
        };
        let label = native_ref.strip_prefix("subagent:").unwrap_or(native_ref);
        sqlx::query_scalar!(
            r#"
            INSERT INTO session_agent (id, org_id, session_id, agent_id, kind, native_ref, parent_id,
                label, first_run_id)
            VALUES ($1, $2, $3, $4, $5, $6,
                CASE WHEN $5 = 'subagent' THEN
                    (SELECT id FROM session_agent WHERE session_id = $3 AND native_ref = 'lead')
                END,
                $7, $8)
            ON CONFLICT (session_id, native_ref)
                DO UPDATE SET agent_id = COALESCE(session_agent.agent_id, excluded.agent_id)
            RETURNING id
            "#,
            Uuid::now_v7(),
            org,
            session_id,
            agent_id,
            kind,
            native_ref,
            label,
            run_id,
        )
        .fetch_one(self.conn())
        .await
    }

    pub async fn session_agents_of_issue(
        &mut self,
        issue_id: Uuid,
    ) -> Result<Vec<SessionAgentRow>, Error> {
        sqlx::query_as!(
            SessionAgentRow,
            r#"
            SELECT a.id, a.session_id, a.agent_id, a.kind, a.native_ref, a.parent_id, a.label,
                a.first_run_id
            FROM session_agent a JOIN session s ON s.id = a.session_id
            WHERE s.issue_id = $1 ORDER BY a.id
            "#,
            issue_id,
        )
        .fetch_all(self.conn())
        .await
    }
    /// Records the attempt the orchestrator started on a worker.
    pub async fn insert_attempt(
        &mut self,
        run_id: Uuid,
        attempt: i32,
        worker_id: Uuid,
        session_id: Uuid,
        workspace_id: &str,
    ) -> Result<AttemptRow, Error> {
        let org = self.org_id;
        sqlx::query_as!(
            AttemptRow,
            r#"
            INSERT INTO run_attempt (org_id, run_id, attempt, worker_id, session_id, workspace_id)
            VALUES ($1, $2, $3, $4, $5, $6)
            RETURNING run_id, attempt, worker_id, session_id, workspace_id, phase, acked_seq,
                harness_session_id, end_reason, end_report, reject_reason, worker_link,
                worker_offline_since, created_at, ended_at, account_id, organization_key_id
            "#,
            org,
            run_id,
            attempt,
            worker_id,
            session_id,
            workspace_id,
        )
        .fetch_one(self.conn())
        .await
    }

    /// An attempt, locked for the rest of the transaction.
    pub async fn lock_attempt(
        &mut self,
        run_id: Uuid,
        attempt: i32,
    ) -> Result<Option<AttemptRow>, Error> {
        sqlx::query_as!(
            AttemptRow,
            r#"
            SELECT run_id, attempt, worker_id, session_id, workspace_id, phase, acked_seq, harness_session_id,
                end_reason, end_report, reject_reason, worker_link, worker_offline_since, created_at,
                ended_at, account_id, organization_key_id
            FROM run_attempt WHERE run_id = $1 AND attempt = $2 FOR UPDATE
            "#,
            run_id,
            attempt,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Every attempt of every run of an issue, oldest first.
    pub async fn attempts_of_issue(&mut self, issue_id: Uuid) -> Result<Vec<AttemptRow>, Error> {
        sqlx::query_as!(
            AttemptRow,
            r#"
            SELECT a.run_id, a.attempt, a.worker_id, a.session_id, a.workspace_id, a.phase,
                a.acked_seq, a.harness_session_id, a.end_reason, a.end_report, a.reject_reason,
                a.worker_link, a.worker_offline_since, a.created_at, a.ended_at, a.account_id,
                a.organization_key_id
            FROM run_attempt a JOIN run r ON r.id = a.run_id
            WHERE r.issue_id = $1 ORDER BY a.run_id, a.attempt
            "#,
            issue_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The current attempt of a run: which worker it went to and which team session it
    /// continues. None until the run's current attempt reached a worker.
    pub async fn current_attempt(&mut self, run_id: Uuid) -> Result<Option<AttemptRow>, Error> {
        sqlx::query_as!(
            AttemptRow,
            r#"
            SELECT a.run_id, a.attempt, a.worker_id, a.session_id, a.workspace_id, a.phase,
                a.acked_seq, a.harness_session_id, a.end_reason, a.end_report, a.reject_reason,
                a.worker_link, a.worker_offline_since, a.created_at, a.ended_at, a.account_id,
                a.organization_key_id
            FROM run r JOIN run_attempt a ON a.run_id = r.id AND a.attempt = r.current_attempt
            WHERE r.id = $1
            "#,
            run_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// The attempts placed on a worker that have not finished.
    pub async fn live_attempts_on_worker(
        &mut self,
        worker_id: Uuid,
    ) -> Result<Vec<AttemptRow>, Error> {
        sqlx::query_as!(
            AttemptRow,
            r#"
            SELECT run_id, attempt, worker_id, session_id, workspace_id, phase, acked_seq, harness_session_id,
                end_reason, end_report, reject_reason, worker_link, worker_offline_since, created_at,
                ended_at, account_id, organization_key_id
            FROM run_attempt
            WHERE worker_id = $1 AND phase NOT IN ('ended', 'rejected', 'fenced', 'lost')
            ORDER BY run_id, attempt
            "#,
            worker_id,
        )
        .fetch_all(self.conn())
        .await
    }

    pub async fn set_attempt_phase(
        &mut self,
        run_id: Uuid,
        attempt: i32,
        phase: &str,
    ) -> Result<(), Error> {
        sqlx::query!(
            r#"
            UPDATE run_attempt SET phase = $3,
                ended_at = CASE WHEN $3 IN ('ended', 'rejected', 'fenced', 'lost')
                    THEN COALESCE(ended_at, now()) ELSE ended_at END
            WHERE run_id = $1 AND attempt = $2
            "#,
            run_id,
            attempt,
            phase,
        )
        .execute(self.conn())
        .await
        .map(drop)
    }

    /// Counts compactions the run's harness reported.
    pub async fn add_run_compactions(&mut self, run_id: Uuid, count: i32) -> Result<(), Error> {
        sqlx::query!(
            "UPDATE run SET compactions = compactions + $2 WHERE id = $1",
            run_id,
            count,
        )
        .execute(self.conn())
        .await
        .map(drop)
    }

    pub async fn set_attempt_acked(
        &mut self,
        run_id: Uuid,
        attempt: i32,
        acked_seq: i64,
    ) -> Result<(), Error> {
        sqlx::query!(
            "UPDATE run_attempt SET acked_seq = $3 WHERE run_id = $1 AND attempt = $2",
            run_id,
            attempt,
            acked_seq,
        )
        .execute(self.conn())
        .await
        .map(drop)
    }

    /// Records an attempt's end report.
    pub async fn end_attempt(
        &mut self,
        run_id: Uuid,
        attempt: i32,
        end_reason: &str,
        end_report: &Value,
        harness_session_id: Option<&str>,
    ) -> Result<(), Error> {
        sqlx::query!(
            r#"
            UPDATE run_attempt SET phase = 'ended', end_reason = $3, end_report = $4,
                harness_session_id = COALESCE($5, harness_session_id),
                ended_at = COALESCE(ended_at, now())
            WHERE run_id = $1 AND attempt = $2
            "#,
            run_id,
            attempt,
            end_reason,
            end_report,
            harness_session_id,
        )
        .execute(self.conn())
        .await
        .map(drop)
    }

    /// Records that the worker refused an attempt, and why.
    pub async fn reject_attempt(
        &mut self,
        run_id: Uuid,
        attempt: i32,
        reason: &str,
    ) -> Result<(), Error> {
        sqlx::query!(
            r#"
            UPDATE run_attempt SET phase = 'rejected', reject_reason = $3,
                ended_at = COALESCE(ended_at, now())
            WHERE run_id = $1 AND attempt = $2
            "#,
            run_id,
            attempt,
            reason,
        )
        .execute(self.conn())
        .await
        .map(drop)
    }

    /// Whether the worker acknowledged an attempt's assignment.
    pub async fn assignment_acked(&mut self, run_id: Uuid, attempt: i32) -> Result<bool, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT EXISTS (
                SELECT 1 FROM worker_command
                WHERE run_id = $1 AND attempt = $2 AND kind = 'assign' AND acked_at IS NOT NULL
            ) AS "exists!"
            "#,
            run_id,
            attempt,
        )
        .fetch_one(self.conn())
        .await
    }

    /// Record the secrets an attempt's assignment carried.
    pub async fn set_attempt_secrets(
        &mut self,
        run_id: Uuid,
        attempt: i32,
        secret_ids: &[Uuid],
    ) -> Result<(), Error> {
        sqlx::query!(
            "UPDATE run_attempt SET secret_ids = $3 WHERE run_id = $1 AND attempt = $2",
            run_id,
            attempt,
            secret_ids,
        )
        .execute(self.conn())
        .await
        .map(drop)
    }

    /// The attempts of a run that have not finished.
    pub async fn live_attempts_of_run(&mut self, run_id: Uuid) -> Result<Vec<AttemptRow>, Error> {
        sqlx::query_as!(
            AttemptRow,
            r#"
            SELECT run_id, attempt, worker_id, session_id, workspace_id, phase, acked_seq, harness_session_id,
                end_reason, end_report, reject_reason, worker_link, worker_offline_since, created_at,
                ended_at, account_id, organization_key_id
            FROM run_attempt
            WHERE run_id = $1 AND phase NOT IN ('ended', 'rejected', 'fenced', 'lost')
            ORDER BY attempt
            "#,
            run_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Whether a worker has a live connection to a gateway now.
    pub async fn worker_online(&mut self, worker_id: Uuid) -> Result<bool, Error> {
        Ok(sqlx::query_scalar!(
            r#"SELECT status = 'online' AS "online!" FROM worker WHERE id = $1"#,
            worker_id,
        )
        .fetch_optional(self.conn())
        .await?
        .unwrap_or(false))
    }
    /// Marks the link of every run's current attempt that is live on the worker. Returns the
    /// runs that changed.
    pub async fn set_worker_link(
        &mut self,
        worker_id: Uuid,
        online: bool,
    ) -> Result<Vec<Uuid>, Error> {
        sqlx::query_scalar!(
            r#"
            UPDATE run_attempt a SET
                worker_link = CASE WHEN $2 THEN 'online' ELSE 'offline' END,
                worker_offline_since = CASE WHEN $2 THEN NULL ELSE now() END
            FROM run r
            WHERE a.run_id = r.id AND a.attempt = r.current_attempt AND a.worker_id = $1
                AND a.phase NOT IN ('ended', 'rejected', 'fenced', 'lost')
                AND r.state <> 'ended'
                AND a.worker_link <> CASE WHEN $2 THEN 'online' ELSE 'offline' END
            RETURNING a.run_id
            "#,
            worker_id,
            online,
        )
        .fetch_all(self.conn())
        .await
    }

    pub async fn insert_worker_command(&mut self, command: &NewCommand<'_>) -> Result<(), Error> {
        let org = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO worker_command (id, org_id, worker_id, kind, run_id, attempt, comment_id, payload)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            "#,
            command.id,
            org,
            command.worker_id,
            command.kind,
            command.run.map(|(run, _)| run),
            command.run.map(|(_, attempt)| attempt),
            command.comment_id,
            command.payload,
        )
        .execute(self.conn())
        .await
        .map(drop)
    }

    /// The commands a worker has not acknowledged, oldest first.
    pub async fn worker_outbox(
        &mut self,
        worker_id: Uuid,
        limit: i64,
    ) -> Result<Vec<CommandRow>, Error> {
        sqlx::query_as!(
            CommandRow,
            r#"
            SELECT id, kind, run_id, attempt, comment_id, payload, delivered_at
            FROM worker_command WHERE worker_id = $1 AND acked_at IS NULL
            ORDER BY id LIMIT $2
            "#,
            worker_id,
            limit,
        )
        .fetch_all(self.conn())
        .await
    }

    pub async fn mark_commands_delivered(&mut self, ids: &[Uuid]) -> Result<(), Error> {
        sqlx::query!(
            "UPDATE worker_command SET delivered_at = COALESCE(delivered_at, now()) WHERE id = ANY($1)",
            ids,
        )
        .execute(self.conn())
        .await
        .map(drop)
    }

    /// Records the worker's acknowledgements. Returns the commands acknowledged for the
    /// first time.
    pub async fn ack_commands(
        &mut self,
        worker_id: Uuid,
        ids: &[Uuid],
    ) -> Result<Vec<CommandRow>, Error> {
        sqlx::query_as!(
            CommandRow,
            r#"
            UPDATE worker_command SET acked_at = now(), delivered_at = COALESCE(delivered_at, now())
            WHERE worker_id = $1 AND id = ANY($2) AND acked_at IS NULL
            RETURNING id, kind, run_id, attempt, comment_id, payload, delivered_at
            "#,
            worker_id,
            ids,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The command that carries a comment to a run, if one was made.
    pub async fn command_for_comment(
        &mut self,
        comment_id: Uuid,
    ) -> Result<Option<CommandRow>, Error> {
        sqlx::query_as!(
            CommandRow,
            r#"
            SELECT id, kind, run_id, attempt, comment_id, payload, delivered_at
            FROM worker_command WHERE comment_id = $1 ORDER BY id DESC LIMIT 1
            FOR UPDATE
            "#,
            comment_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Withdraws a command no worker has received yet. Returns whether it was withdrawn.
    pub async fn withdraw_command(&mut self, id: Uuid) -> Result<bool, Error> {
        let deleted = sqlx::query!(
            "DELETE FROM worker_command WHERE id = $1 AND delivered_at IS NULL",
            id,
        )
        .execute(self.conn())
        .await?;
        Ok(deleted.rows_affected() > 0)
    }

    /// Replaces what a command no worker has received yet carries.
    pub async fn rewrite_command(&mut self, id: Uuid, payload: &Value) -> Result<bool, Error> {
        let updated = sqlx::query!(
            "UPDATE worker_command SET payload = $2 WHERE id = $1 AND delivered_at IS NULL",
            id,
            payload,
        )
        .execute(self.conn())
        .await?;
        Ok(updated.rows_affected() > 0)
    }

    /// Whether an attempt already has a command of this kind.
    pub async fn attempt_has_command(
        &mut self,
        run_id: Uuid,
        attempt: i32,
        kind: &str,
    ) -> Result<bool, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT EXISTS (
                SELECT 1 FROM worker_command WHERE run_id = $1 AND attempt = $2 AND kind = $3
            ) AS "exists!"
            "#,
            run_id,
            attempt,
            kind,
        )
        .fetch_one(self.conn())
        .await
    }

    /// Appends events to an issue's transcript under the lock of its counter, so that commit
    /// order is sequence order (section 11.2).
    pub async fn append_events(
        &mut self,
        issue_id: Uuid,
        run_id: Uuid,
        events: &[NewEvent],
    ) -> Result<Vec<TranscriptRow>, Error> {
        let org = self.org_id;
        let last = sqlx::query_scalar!(
            r#"
            INSERT INTO transcript_stream (issue_id, org_id) VALUES ($1, $2)
            ON CONFLICT (issue_id) DO UPDATE SET last_seq = transcript_stream.last_seq
            RETURNING last_seq
            "#,
            issue_id,
            org,
        )
        .fetch_one(self.conn())
        .await?;
        let mut stored = Vec::with_capacity(events.len());
        for (seq, event) in (last + 1..).zip(events) {
            let row = sqlx::query_as!(
                TranscriptRow,
                r#"
                INSERT INTO transcript_event (org_id, issue_id, seq, run_id, attempt, attempt_seq,
                    session_agent_id, kind, item_id, payload, occurred_at, backfilled)
                VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
                RETURNING issue_id, seq, run_id, attempt, attempt_seq, session_agent_id, kind,
                    item_id, payload, occurred_at, backfilled
                "#,
                org,
                issue_id,
                seq,
                run_id,
                event.attempt.map(|(attempt, _)| attempt),
                event.attempt.map(|(_, seq)| seq),
                event.session_agent_id,
                event.kind,
                event.item_id,
                event.payload,
                event.occurred_at,
                event.backfilled,
            )
            .fetch_one(self.conn())
            .await?;
            stored.push(row);
        }
        if let Some(row) = stored.last() {
            sqlx::query!(
                "UPDATE transcript_stream SET last_seq = $2 WHERE issue_id = $1",
                issue_id,
                row.seq,
            )
            .execute(self.conn())
            .await?;
        }
        Ok(stored)
    }

    /// The events of an issue's transcript that carry one of these item ids, as their agent, item
    /// id and kind. The partial index on the issue and item id serves it.
    pub async fn stored_items(
        &mut self,
        issue_id: Uuid,
        item_ids: &[String],
    ) -> Result<Vec<(Option<Uuid>, String, String)>, Error> {
        Ok(sqlx::query!(
            r#"
            SELECT session_agent_id, item_id, kind FROM transcript_event
            WHERE issue_id = $1 AND item_id = ANY($2) AND item_id <> ''
            "#,
            issue_id,
            item_ids,
        )
        .fetch_all(self.conn())
        .await?
        .into_iter()
        .map(|row| (row.session_agent_id, row.item_id, row.kind))
        .collect())
    }

    /// An issue's events after a sequence number, in order.
    pub async fn transcript(
        &mut self,
        issue_id: Uuid,
        filter: &TranscriptFilter,
    ) -> Result<Vec<TranscriptRow>, Error> {
        sqlx::query_as!(
            TranscriptRow,
            r#"
            SELECT issue_id, seq, run_id, attempt, attempt_seq, session_agent_id, kind, item_id,
                payload, occurred_at, backfilled
            FROM transcript_event
            WHERE issue_id = $1 AND seq > $2
                AND ($4::uuid IS NULL OR session_agent_id = $4)
                AND ($5::uuid IS NULL OR run_id = $5)
            ORDER BY seq
            LIMIT $3
            "#,
            issue_id,
            filter.after,
            filter.limit,
            filter.session_agent_id,
            filter.run_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The highest sequence number of an issue's transcript.
    pub async fn transcript_head(&mut self, issue_id: Uuid) -> Result<i64, Error> {
        let head = sqlx::query_scalar!(
            "SELECT last_seq FROM transcript_stream WHERE issue_id = $1",
            issue_id,
        )
        .fetch_optional(self.conn())
        .await?;
        Ok(head.unwrap_or(0))
    }

    /// Stores a signal once. Returns false when it was stored before.
    pub async fn insert_signal(
        &mut self,
        run_id: Uuid,
        attempt: i32,
        signal_id: &str,
        kind: &str,
        payload: &Value,
        occurred_at: OffsetDateTime,
    ) -> Result<bool, Error> {
        let org = self.org_id;
        let inserted = sqlx::query!(
            r#"
            INSERT INTO run_signal (org_id, run_id, attempt, signal_id, kind, payload, occurred_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            ON CONFLICT (run_id, signal_id) DO NOTHING
            "#,
            org,
            run_id,
            attempt,
            signal_id,
            kind,
            payload,
            occurred_at,
        )
        .execute(self.conn())
        .await?;
        Ok(inserted.rows_affected() > 0)
    }

    /// Stores a toolset call once. Returns its state: pending, or answered.
    pub async fn insert_tool_call(
        &mut self,
        run_id: Uuid,
        attempt: i32,
        call_id: &str,
        agent: &str,
        tool: &str,
        arguments: &Value,
    ) -> Result<String, Error> {
        let org = self.org_id;
        sqlx::query_scalar!(
            r#"
            INSERT INTO run_tool_call (org_id, run_id, attempt, call_id, agent, tool, arguments)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            ON CONFLICT (run_id, attempt, call_id) DO UPDATE SET state = run_tool_call.state
            RETURNING state
            "#,
            org,
            run_id,
            attempt,
            call_id,
            agent,
            tool,
            arguments,
        )
        .fetch_one(self.conn())
        .await
    }

    /// Records the answer to a pending toolset call. Returns false when it was answered before.
    pub async fn answer_tool_call(
        &mut self,
        run_id: Uuid,
        attempt: i32,
        call_id: &str,
        is_error: bool,
        retryable: bool,
        result: &Value,
    ) -> Result<bool, Error> {
        let updated = sqlx::query!(
            r#"
            UPDATE run_tool_call SET state = 'answered', is_error = $4, retryable = $5,
                result = $6, answered_at = now()
            WHERE run_id = $1 AND attempt = $2 AND call_id = $3 AND state = 'pending'
            "#,
            run_id,
            attempt,
            call_id,
            is_error,
            retryable,
            result,
        )
        .execute(self.conn())
        .await?;
        Ok(updated.rows_affected() > 0)
    }

    /// Stores a permission prompt once. Returns its state: pending, or decided.
    pub async fn insert_permission_request(
        &mut self,
        run_id: Uuid,
        attempt: i32,
        request_id: &str,
        agent: &str,
        tool: &str,
        input: &Value,
    ) -> Result<String, Error> {
        let org = self.org_id;
        sqlx::query_scalar!(
            r#"
            INSERT INTO run_permission_request (org_id, run_id, attempt, request_id, agent, tool, input)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            ON CONFLICT (run_id, attempt, request_id)
                DO UPDATE SET state = run_permission_request.state
            RETURNING state
            "#,
            org,
            run_id,
            attempt,
            request_id,
            agent,
            tool,
            input,
        )
        .fetch_one(self.conn())
        .await
    }

    /// Records the decision on a pending prompt. Returns false when it was decided before.
    pub async fn decide_permission_request(
        &mut self,
        run_id: Uuid,
        attempt: i32,
        request_id: &str,
        allow: bool,
        message: &str,
        decided_by: &str,
    ) -> Result<bool, Error> {
        let updated = sqlx::query!(
            r#"
            UPDATE run_permission_request SET state = 'decided', allow = $4, message = $5,
                decided_by = $6, decided_at = now()
            WHERE run_id = $1 AND attempt = $2 AND request_id = $3 AND state = 'pending'
            "#,
            run_id,
            attempt,
            request_id,
            allow,
            message,
            decided_by,
        )
        .execute(self.conn())
        .await?;
        Ok(updated.rows_affected() > 0)
    }

    /// A pending steer or interrupt was handed to a run.
    pub async fn mark_comment_delivered(
        &mut self,
        comment_id: Uuid,
        run_id: Uuid,
    ) -> Result<bool, Error> {
        let updated = sqlx::query!(
            r#"
            UPDATE comment SET delivery_state = 'delivered', run_id = $2
            WHERE id = $1 AND delivery_state = 'pending'
            "#,
            comment_id,
            run_id,
        )
        .execute(self.conn())
        .await?;
        Ok(updated.rows_affected() > 0)
    }

    /// The run took a steer or an interrupt (its `steer.accepted` or `input` event).
    pub async fn mark_comment_accepted(
        &mut self,
        comment_id: Uuid,
        run_id: Uuid,
    ) -> Result<bool, Error> {
        let updated = sqlx::query!(
            r#"
            UPDATE comment SET delivery_state = 'accepted', run_id = $2
            WHERE id = $1 AND delivery_state IN ('pending', 'delivered')
            "#,
            comment_id,
            run_id,
        )
        .execute(self.conn())
        .await?;
        Ok(updated.rows_affected() > 0)
    }
    /// Withdraws the steers and interrupts of an attempt that no connection sent: the attempt
    /// ended, and the orchestrator turns their comments into triggers.
    pub async fn withdraw_unsent_deliveries(
        &mut self,
        run_id: Uuid,
        attempt: i32,
    ) -> Result<u64, Error> {
        Ok(sqlx::query!(
            r#"
            DELETE FROM worker_command
            WHERE run_id = $1 AND attempt = $2 AND kind = 'deliver' AND delivered_at IS NULL
            "#,
            run_id,
            attempt,
        )
        .execute(self.conn())
        .await?
        .rows_affected())
    }
}
