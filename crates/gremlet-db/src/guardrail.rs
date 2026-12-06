//! Asks, approvals, and gate settings (architecture sections 3.8, 9.5, and 9.12, ADR-0037): the
//! rows behind a team's questions to a person, the calls stored for a person's approval, and
//! the gates that decide which calls are stored.

use serde_json::Value;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Error, Tenant};

#[derive(Debug, Clone, PartialEq)]
pub struct AskRow {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub run_id: Option<Uuid>,
    pub team_id: Uuid,
    pub kind: String,
    pub prompt: String,
    pub options: Value,
    pub secret_name: Option<String>,
    pub command: Option<String>,
    pub state: String,
    pub answer: Option<Value>,
    pub answered_by_member_id: Option<Uuid>,
    pub answered_at: Option<OffsetDateTime>,
    pub replaced_by_ask_id: Option<Uuid>,
    pub created_at: OffsetDateTime,
    pub closed_at: Option<OffsetDateTime>,
    /// The issue's responsible member: the one person who answers.
    pub responsible_member_id: Uuid,
}

#[derive(Debug, Clone)]
pub struct NewAsk<'a> {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub run_id: Option<Uuid>,
    pub team_id: Uuid,
    pub kind: &'a str,
    pub prompt: &'a str,
    pub options: Value,
    pub secret_name: Option<&'a str>,
    pub command: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ApprovalRow {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub run_id: Option<Uuid>,
    pub requested_by_team_id: Uuid,
    pub requested_by_agent_id: Option<Uuid>,
    pub requested_by_agent: String,
    pub gate: Option<String>,
    pub operation: String,
    pub arguments: Value,
    pub arguments_hash: String,
    pub definition_hash: String,
    pub summary: String,
    pub state: String,
    pub expires_at: OffsetDateTime,
    pub decided_by_member_id: Option<Uuid>,
    pub decided_at: Option<OffsetDateTime>,
    pub note: Option<String>,
    pub result: Option<Value>,
    pub base: Option<Value>,
    pub finished_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
    /// The member the approval goes to, when a hiring policy names one.
    pub approver_member_id: Option<Uuid>,
    /// The issue's responsible member, who decides when no approver is named.
    pub responsible_member_id: Uuid,
    /// Whether the member who decides is deactivated, so any owner or admin decides instead.
    pub decider_deactivated: bool,
}

#[derive(Debug, Clone)]
pub struct NewApproval<'a> {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub run_id: Option<Uuid>,
    pub requested_by_team_id: Uuid,
    pub requested_by_agent_id: Option<Uuid>,
    pub requested_by_agent: &'a str,
    pub gate: Option<&'a str>,
    pub operation: &'a str,
    pub arguments: &'a Value,
    pub arguments_hash: &'a str,
    pub definition_hash: &'a str,
    pub summary: &'a str,
    pub expires_at: OffsetDateTime,
    /// What the call changes as it stood when the call was stored, for a diff.
    pub base: Option<&'a Value>,
    /// The member the approval goes to instead of the issue's responsible member.
    pub approver_member_id: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GatePolicyRow {
    pub id: Uuid,
    pub scope: String,
    pub project_id: Option<Uuid>,
    pub team_id: Option<Uuid>,
    pub gate: String,
    pub mode: String,
    pub updated_by_member_id: Option<Uuid>,
    pub updated_at: OffsetDateTime,
}

/// One gate's setting at one scope.
#[derive(Debug, Clone, Copy)]
pub struct NewGatePolicy<'a> {
    pub id: Uuid,
    pub scope: &'a str,
    pub project_id: Option<Uuid>,
    pub team_id: Option<Uuid>,
    pub gate: &'a str,
    pub mode: &'a str,
    pub member_id: Uuid,
}

/// Which asks to list.
#[derive(Debug, Clone, Copy, Default)]
pub struct GuardFilter<'a> {
    pub issue_id: Option<Uuid>,
    pub state: Option<&'a str>,
}

#[derive(Debug, Clone, Copy)]
pub struct ApprovalFilter<'a> {
    pub issue_id: Option<Uuid>,
    pub state: Option<&'a str>,
    pub team_id: Option<Uuid>,
    pub requester: Option<&'a str>,
    pub see_private: bool,
}

impl Tenant {
    pub async fn insert_ask(&mut self, new: &NewAsk<'_>) -> Result<AskRow, Error> {
        let org_id = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO ask (id, org_id, issue_id, run_id, team_id, kind, prompt, options,
                secret_name, command)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
            "#,
            new.id,
            org_id,
            new.issue_id,
            new.run_id,
            new.team_id,
            new.kind,
            new.prompt,
            new.options,
            new.secret_name,
            new.command,
        )
        .execute(self.conn())
        .await?;
        self.get_ask(new.id).await?.ok_or(Error::RowNotFound)
    }

    pub async fn get_ask(&mut self, id: Uuid) -> Result<Option<AskRow>, Error> {
        sqlx::query_as!(
            AskRow,
            r#"
            SELECT a.id, a.issue_id, a.run_id, a.team_id, a.kind, a.prompt, a.options,
                a.secret_name, a.command, a.state, a.answer, a.answered_by_member_id,
                a.answered_at, a.replaced_by_ask_id, a.created_at, a.closed_at,
                i.responsible_member_id
            FROM ask a JOIN issue i ON i.id = a.issue_id
            WHERE a.id = $1
            "#,
            id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Locks an ask for an answer or a withdrawal.
    pub async fn lock_ask(&mut self, id: Uuid) -> Result<Option<AskRow>, Error> {
        sqlx::query_scalar!("SELECT id FROM ask WHERE id = $1 FOR UPDATE", id)
            .fetch_optional(self.conn())
            .await?;
        self.get_ask(id).await
    }

    /// Asks, newest first, at most 200.
    pub async fn list_asks(&mut self, filter: GuardFilter<'_>) -> Result<Vec<AskRow>, Error> {
        sqlx::query_as!(
            AskRow,
            r#"
            SELECT a.id, a.issue_id, a.run_id, a.team_id, a.kind, a.prompt, a.options,
                a.secret_name, a.command, a.state, a.answer, a.answered_by_member_id,
                a.answered_at, a.replaced_by_ask_id, a.created_at, a.closed_at,
                i.responsible_member_id
            FROM ask a JOIN issue i ON i.id = a.issue_id
            WHERE ($1::uuid IS NULL OR a.issue_id = $1)
              AND ($2::text IS NULL OR a.state = $2)
            ORDER BY a.created_at DESC, a.id DESC
            LIMIT 200
            "#,
            filter.issue_id,
            filter.state,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Closes an open ask as answered or withdrawn. False when it was no longer open.
    pub async fn close_ask(
        &mut self,
        id: Uuid,
        state: &str,
        answer: Option<&Value>,
        answered_by_member_id: Option<Uuid>,
        replaced_by_ask_id: Option<Uuid>,
    ) -> Result<bool, Error> {
        let closed = sqlx::query!(
            r#"
            UPDATE ask SET state = $2, answer = $3, answered_by_member_id = $4,
                answered_at = CASE WHEN $2 = 'answered' THEN now() END,
                replaced_by_ask_id = $5, closed_at = now()
            WHERE id = $1 AND state = 'open'
            "#,
            id,
            state,
            answer,
            answered_by_member_id,
            replaced_by_ask_id,
        )
        .execute(self.conn())
        .await?;
        Ok(closed.rows_affected() > 0)
    }

    /// Stores a call for approval. When the same call on the same issue is already pending, no
    /// second row is made and that one is returned, with false.
    pub async fn insert_approval(
        &mut self,
        new: &NewApproval<'_>,
    ) -> Result<(ApprovalRow, bool), Error> {
        let org_id = self.org_id;
        let inserted = sqlx::query_scalar!(
            r#"
            INSERT INTO approval (id, org_id, issue_id, run_id, requested_by_team_id,
                requested_by_agent_id, requested_by_agent, gate, operation, arguments,
                arguments_hash, definition_hash, summary, expires_at, base, approver_member_id)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16)
            ON CONFLICT (issue_id, operation, arguments_hash) WHERE state = 'pending' DO NOTHING
            RETURNING id
            "#,
            new.id,
            org_id,
            new.issue_id,
            new.run_id,
            new.requested_by_team_id,
            new.requested_by_agent_id,
            new.requested_by_agent,
            new.gate,
            new.operation,
            new.arguments,
            new.arguments_hash,
            new.definition_hash,
            new.summary,
            new.expires_at,
            new.base,
            new.approver_member_id,
        )
        .fetch_optional(self.conn())
        .await?;
        let (id, created) = match inserted {
            Some(id) => (id, true),
            None => (
                sqlx::query_scalar!(
                    r#"
                    SELECT id FROM approval
                    WHERE issue_id = $1 AND operation = $2 AND arguments_hash = $3
                      AND state = 'pending'
                    "#,
                    new.issue_id,
                    new.operation,
                    new.arguments_hash,
                )
                .fetch_one(self.conn())
                .await?,
                false,
            ),
        };
        let row = self.get_approval(id).await?.ok_or(Error::RowNotFound)?;
        Ok((row, created))
    }

    pub async fn get_approval(&mut self, id: Uuid) -> Result<Option<ApprovalRow>, Error> {
        sqlx::query_as!(
            ApprovalRow,
            r#"
            SELECT a.id, a.issue_id, a.run_id, a.requested_by_team_id, a.requested_by_agent_id,
                a.requested_by_agent, a.gate, a.operation, a.arguments, a.arguments_hash,
                a.definition_hash, a.summary, a.state, a.expires_at, a.decided_by_member_id,
                a.decided_at, a.note, a.result, a.base, a.finished_at, a.created_at,
                a.approver_member_id, i.responsible_member_id,
                EXISTS (
                    SELECT 1 FROM member d
                    WHERE d.org_id = a.org_id
                      AND d.id = coalesce(a.approver_member_id, i.responsible_member_id)
                      AND d.deactivated_at IS NOT NULL
                ) AS "decider_deactivated!"
            FROM approval a JOIN issue i ON i.id = a.issue_id
            WHERE a.id = $1
            "#,
            id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Locks an approval for a decision or for running its call.
    pub async fn lock_approval(&mut self, id: Uuid) -> Result<Option<ApprovalRow>, Error> {
        sqlx::query_scalar!("SELECT id FROM approval WHERE id = $1 FOR UPDATE", id)
            .fetch_optional(self.conn())
            .await?;
        self.get_approval(id).await
    }

    /// Visible approvals, pending first and newest within each group.
    pub async fn list_approvals(
        &mut self,
        filter: ApprovalFilter<'_>,
        before: Option<(bool, OffsetDateTime, Uuid)>,
        limit: i64,
    ) -> Result<Vec<ApprovalRow>, Error> {
        sqlx::query_as!(
            ApprovalRow,
            r#"
            SELECT a.id, a.issue_id, a.run_id, a.requested_by_team_id, a.requested_by_agent_id,
                a.requested_by_agent, a.gate, a.operation, a.arguments, a.arguments_hash,
                a.definition_hash, a.summary, a.state, a.expires_at, a.decided_by_member_id,
                a.decided_at, a.note, a.result, a.base, a.finished_at, a.created_at,
                a.approver_member_id, i.responsible_member_id,
                EXISTS (
                    SELECT 1 FROM member d
                    WHERE d.org_id = a.org_id
                      AND d.id = coalesce(a.approver_member_id, i.responsible_member_id)
                      AND d.deactivated_at IS NOT NULL
                ) AS "decider_deactivated!"
            FROM approval a JOIN issue i ON i.id = a.issue_id
            JOIN project p ON p.id = i.project_id
            WHERE ($1::uuid IS NULL OR a.issue_id = $1)
              AND ($2::text IS NULL OR a.state = $2)
              AND ($3::uuid IS NULL OR a.requested_by_team_id = $3)
              AND ($4::text IS NULL OR a.requested_by_agent = $4)
              AND ($5 OR p.visibility = 'organization')
              AND ($8::uuid IS NULL OR (a.state = 'pending', a.created_at, a.id) < ($6, $7, $8))
            ORDER BY (a.state = 'pending') DESC, a.created_at DESC, a.id DESC
            LIMIT $9
            "#,
            filter.issue_id,
            filter.state,
            filter.team_id,
            filter.requester,
            filter.see_private,
            before.map(|key| key.0),
            before.map(|key| key.1),
            before.map(|key| key.2),
            limit,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Approves or rejects a pending approval that has not expired. False otherwise.
    pub async fn decide_approval(
        &mut self,
        id: Uuid,
        state: &str,
        member_id: Uuid,
        note: Option<&str>,
    ) -> Result<bool, Error> {
        let decided = sqlx::query!(
            r#"
            UPDATE approval SET state = $2, decided_by_member_id = $3, decided_at = now(),
                note = $4, finished_at = CASE WHEN $2 = 'rejected' THEN now() END
            WHERE id = $1 AND state = 'pending' AND expires_at > now()
            "#,
            id,
            state,
            member_id,
            note,
        )
        .execute(self.conn())
        .await?;
        Ok(decided.rows_affected() > 0)
    }

    /// Records how an approved call ended. False when it was not approved and waiting.
    pub async fn finish_approval(
        &mut self,
        id: Uuid,
        state: &str,
        result: &Value,
    ) -> Result<bool, Error> {
        let finished = sqlx::query!(
            r#"
            UPDATE approval SET state = $2, result = $3, finished_at = now()
            WHERE id = $1 AND state = 'approved'
            "#,
            id,
            state,
            result,
        )
        .execute(self.conn())
        .await?;
        Ok(finished.rows_affected() > 0)
    }

    /// Takes the approved harness prompt with these arguments on this issue, if there is one,
    /// and marks it used: it allows exactly one prompt.
    pub async fn use_approved_prompt(
        &mut self,
        issue_id: Uuid,
        tool: &str,
        arguments_hash: &str,
    ) -> Result<Option<ApprovalRow>, Error> {
        let id = sqlx::query_scalar!(
            r#"
            UPDATE approval SET state = 'executed', finished_at = now(),
                result = '{"allowed": true}'::jsonb
            WHERE id = (
                SELECT id FROM approval
                WHERE issue_id = $1 AND operation = $2 AND arguments_hash = $3
                  AND gate = 'harness_permission' AND state = 'approved'
                ORDER BY decided_at
                LIMIT 1
                FOR UPDATE SKIP LOCKED
            )
            RETURNING id
            "#,
            issue_id,
            tool,
            arguments_hash,
        )
        .fetch_optional(self.conn())
        .await?;
        match id {
            Some(id) => self.get_approval(id).await,
            None => Ok(None),
        }
    }

    /// Locks the pending approvals whose time is up, oldest first, leaving out those in `skip`.
    pub async fn lock_expired_approvals(
        &mut self,
        skip: &[Uuid],
        limit: i64,
    ) -> Result<Vec<Uuid>, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT id FROM approval
            WHERE state = 'pending' AND expires_at <= now() AND id <> ALL($1)
            ORDER BY expires_at
            LIMIT $2
            FOR UPDATE SKIP LOCKED
            "#,
            skip,
            limit,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Expires one pending approval whose time is up and returns it.
    pub async fn expire_approval(&mut self, id: Uuid) -> Result<Option<ApprovalRow>, Error> {
        let expired = sqlx::query_scalar!(
            r#"
            UPDATE approval SET state = 'expired', finished_at = now()
            WHERE id = $1 AND state = 'pending' AND expires_at <= now()
            RETURNING id
            "#,
            id,
        )
        .fetch_optional(self.conn())
        .await?;
        match expired {
            Some(id) => self.get_approval(id).await,
            None => Ok(None),
        }
    }

    /// Approved calls the platform has not run yet, decided before `before`: the ones a
    /// restart interrupted, leaving out those in `skip`.
    pub async fn approved_calls(
        &mut self,
        before: OffsetDateTime,
        skip: &[Uuid],
        limit: i64,
    ) -> Result<Vec<Uuid>, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT id FROM approval
            WHERE state = 'approved' AND gate IS DISTINCT FROM 'harness_permission'
              AND decided_at < $1 AND id <> ALL($2)
            ORDER BY decided_at
            LIMIT $3
            "#,
            before,
            skip,
            limit,
        )
        .fetch_all(self.conn())
        .await
    }

    pub async fn list_gate_policies(&mut self) -> Result<Vec<GatePolicyRow>, Error> {
        sqlx::query_as!(
            GatePolicyRow,
            r#"
            SELECT id, scope, project_id, team_id, gate, mode, updated_by_member_id, updated_at
            FROM gate_policy
            ORDER BY gate, scope, project_id, team_id
            "#,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Sets one gate at one scope.
    pub async fn set_gate_policy(
        &mut self,
        new: &NewGatePolicy<'_>,
    ) -> Result<GatePolicyRow, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            GatePolicyRow,
            r#"
            INSERT INTO gate_policy (id, org_id, scope, project_id, team_id, gate, mode,
                updated_by_member_id)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            ON CONFLICT (org_id, scope, (coalesce(project_id, team_id, org_id)), gate)
                DO UPDATE SET mode = EXCLUDED.mode,
                    updated_by_member_id = EXCLUDED.updated_by_member_id, updated_at = now()
            RETURNING id, scope, project_id, team_id, gate, mode, updated_by_member_id, updated_at
            "#,
            new.id,
            org_id,
            new.scope,
            new.project_id,
            new.team_id,
            new.gate,
            new.mode,
            new.member_id,
        )
        .fetch_one(self.conn())
        .await
    }

    /// The settings of a gate that reach a team, most specific first: its own, then its
    /// project's, then the organization's, each as its scope and its mode. Empty when no row
    /// sets the gate.
    pub async fn gate_modes(
        &mut self,
        team_id: Uuid,
        gate: &str,
    ) -> Result<Vec<(String, String)>, Error> {
        Ok(sqlx::query!(
            r#"
            SELECT g.scope, g.mode FROM gate_policy g, team t
            WHERE t.id = $1 AND g.gate = $2
              AND (
                (g.scope = 'team' AND g.team_id = t.id)
                OR (g.scope = 'project' AND g.project_id = t.project_id)
                OR g.scope = 'organization'
              )
            ORDER BY CASE g.scope WHEN 'team' THEN 0 WHEN 'project' THEN 1 ELSE 2 END
            "#,
            team_id,
            gate,
        )
        .fetch_all(self.conn())
        .await?
        .into_iter()
        .map(|row| (row.scope, row.mode))
        .collect())
    }

    /// Makes another member responsible for an issue.
    pub async fn set_issue_responsible(
        &mut self,
        issue_id: Uuid,
        member_id: Uuid,
    ) -> Result<bool, Error> {
        let updated = sqlx::query!(
            "UPDATE issue SET responsible_member_id = $2, updated_at = now() WHERE id = $1",
            issue_id,
            member_id,
        )
        .execute(self.conn())
        .await?;
        Ok(updated.rows_affected() > 0)
    }
}
