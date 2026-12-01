//! Workspace terminals (architecture section 7.8, D71): each row records who opened a terminal
//! on which issue, workspace and worker, and when and why it closed. Nothing typed or printed is
//! stored. A row's ticket opens it once; a person's reattach within the grace sets a new one.

use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Error, Tenant};

/// Where an issue's workspace terminal would run: the issue's workspace and the worker that
/// holds it, with what deciding who may open one needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalTargetRow {
    pub issue_id: Uuid,
    pub responsible_member_id: Uuid,
    pub issue_closed: bool,
    pub workspace_id: Option<Uuid>,
    pub worker_id: Option<Uuid>,
    pub owner_member_id: Option<Uuid>,
    pub worker_status: Option<String>,
    pub worker_features: Option<Vec<String>>,
    pub worker_revoked: bool,
}

/// A workspace terminal to record as it is opened.
#[derive(Debug, Clone)]
pub struct NewWorkspaceTerminal<'a> {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub workspace_id: Uuid,
    pub worker_id: Uuid,
    pub member_id: Uuid,
    pub ticket_hash: &'a [u8],
    pub expires_at: OffsetDateTime,
}

/// One workspace terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalRow {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub workspace_id: Uuid,
    pub worker_id: Uuid,
    pub member_id: Uuid,
    pub created_at: OffsetDateTime,
    pub opened_at: Option<OffsetDateTime>,
    pub detached_at: Option<OffsetDateTime>,
    pub closed_at: Option<OffsetDateTime>,
    pub close_reason: Option<String>,
}

/// A workspace terminal whose ticket was just used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachedTerminalRow {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub workspace_id: Uuid,
    pub worker_id: Uuid,
    pub member_id: Uuid,
    /// The first attach: the worker has no PTY for it yet.
    pub first: bool,
}

impl Tenant {
    /// The issue, its workspace, and the worker that holds the workspace.
    pub async fn terminal_target(
        &mut self,
        issue_id: Uuid,
    ) -> Result<Option<TerminalTargetRow>, Error> {
        sqlx::query_as!(
            TerminalTargetRow,
            r#"
            SELECT i.id AS issue_id, i.responsible_member_id, i.closed_at IS NOT NULL AS "issue_closed!",
                ws.id AS "workspace_id?", w.id AS "worker_id?", w.owner_member_id,
                w.status AS "worker_status?", w.features AS "worker_features?",
                EXISTS (SELECT 1 FROM worker_key k WHERE k.worker_id = w.id AND k.revoked_at IS NOT NULL)
                    AS "worker_revoked!"
            FROM issue i
            LEFT JOIN workspace ws ON ws.issue_id = i.id
            LEFT JOIN worker w ON w.id = ws.worker_id
            WHERE i.id = $1
            "#,
            issue_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// The open terminals of a member, and of a worker, of either kind that a person holds:
    /// workspace terminals not yet closed.
    pub async fn open_terminal_counts(
        &mut self,
        member_id: Uuid,
        worker_id: Uuid,
    ) -> Result<(i64, i64), Error> {
        let row = sqlx::query!(
            r#"
            SELECT count(*) FILTER (WHERE member_id = $1) AS "member!",
                count(*) FILTER (WHERE worker_id = $2) AS "worker!"
            FROM terminal
            WHERE kind = 'workspace' AND closed_at IS NULL
            "#,
            member_id,
            worker_id,
        )
        .fetch_one(self.conn())
        .await?;
        Ok((row.member, row.worker))
    }

    pub async fn insert_workspace_terminal(
        &mut self,
        terminal: &NewWorkspaceTerminal<'_>,
    ) -> Result<(), Error> {
        let org = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO terminal (id, org_id, kind, issue_id, workspace_id, worker_id, member_id,
                ticket_hash, expires_at)
            VALUES ($1, $2, 'workspace', $3, $4, $5, $6, $7, $8)
            "#,
            terminal.id,
            org,
            terminal.issue_id,
            terminal.workspace_id,
            terminal.worker_id,
            terminal.member_id,
            terminal.ticket_hash,
            terminal.expires_at,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// One workspace terminal.
    pub async fn workspace_terminal(&mut self, id: Uuid) -> Result<Option<TerminalRow>, Error> {
        sqlx::query_as!(
            TerminalRow,
            r#"
            SELECT id, issue_id AS "issue_id!", workspace_id AS "workspace_id!", worker_id,
                member_id, created_at, opened_at, detached_at, closed_at, close_reason
            FROM terminal
            WHERE id = $1 AND kind = 'workspace'
            "#,
            id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// A member's open workspace terminals, of one issue or of all, oldest first. A terminal
    /// whose first ticket expired unused is not one.
    pub async fn open_member_terminals(
        &mut self,
        member_id: Uuid,
        issue_id: Option<Uuid>,
        now: OffsetDateTime,
    ) -> Result<Vec<TerminalRow>, Error> {
        sqlx::query_as!(
            TerminalRow,
            r#"
            SELECT id, issue_id AS "issue_id!", workspace_id AS "workspace_id!", worker_id,
                member_id, created_at, opened_at, detached_at, closed_at, close_reason
            FROM terminal
            WHERE kind = 'workspace' AND closed_at IS NULL AND member_id = $1
                AND ($2::uuid IS NULL OR issue_id = $2)
                AND (opened_at IS NOT NULL OR expires_at > $3)
            ORDER BY created_at, id
            "#,
            member_id,
            issue_id,
            now,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Gives an open workspace terminal a new ticket, for its member to reattach.
    pub async fn renew_terminal_ticket(
        &mut self,
        id: Uuid,
        ticket_hash: &[u8],
        expires_at: OffsetDateTime,
    ) -> Result<bool, Error> {
        let renewed = sqlx::query!(
            r#"
            UPDATE terminal SET ticket_hash = $2, expires_at = $3
            WHERE id = $1 AND kind = 'workspace' AND closed_at IS NULL
            "#,
            id,
            ticket_hash,
            expires_at,
        )
        .execute(self.conn())
        .await?;
        Ok(renewed.rows_affected() == 1)
    }

    /// Uses a workspace terminal's ticket: once, before it expires, on a terminal still open.
    pub async fn attach_workspace_terminal(
        &mut self,
        id: Uuid,
        ticket_hash: &[u8],
        now: OffsetDateTime,
    ) -> Result<Option<AttachedTerminalRow>, Error> {
        sqlx::query_as!(
            AttachedTerminalRow,
            r#"
            WITH before AS (
                SELECT opened_at FROM terminal
                WHERE id = $1 AND kind = 'workspace'
                FOR UPDATE
            )
            UPDATE terminal t
            SET opened_at = COALESCE(t.opened_at, $3), detached_at = NULL, expires_at = $3
            FROM before
            WHERE t.id = $1 AND t.kind = 'workspace' AND t.ticket_hash = $2 AND t.expires_at > $3
                AND t.closed_at IS NULL
            RETURNING t.id, t.issue_id AS "issue_id!", t.workspace_id AS "workspace_id!",
                t.worker_id, t.member_id, before.opened_at IS NULL AS "first!"
            "#,
            id,
            ticket_hash,
            now,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Records that a workspace terminal's client went away; it waits for a reattach.
    pub async fn detach_terminal(&mut self, id: Uuid, now: OffsetDateTime) -> Result<(), Error> {
        sqlx::query!(
            "UPDATE terminal SET detached_at = $2 WHERE id = $1 AND kind = 'workspace' AND closed_at IS NULL",
            id,
            now,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Closes a workspace terminal with a reason, once. The terminal as it closed, or None
    /// when it was closed already.
    pub async fn close_terminal(
        &mut self,
        id: Uuid,
        reason: &str,
        now: OffsetDateTime,
    ) -> Result<Option<TerminalRow>, Error> {
        sqlx::query_as!(
            TerminalRow,
            r#"
            UPDATE terminal SET closed_at = $3, close_reason = $2, detached_at = NULL
            WHERE id = $1 AND kind = 'workspace' AND closed_at IS NULL
            RETURNING id, issue_id AS "issue_id!", workspace_id AS "workspace_id!", worker_id,
                member_id, created_at, opened_at, detached_at, closed_at, close_reason
            "#,
            id,
            reason,
            now,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Closes every open terminal of an issue with a reason; the terminals it closed.
    pub async fn close_issue_terminals(
        &mut self,
        issue_id: Uuid,
        reason: &str,
        now: OffsetDateTime,
    ) -> Result<Vec<TerminalRow>, Error> {
        sqlx::query_as!(
            TerminalRow,
            r#"
            UPDATE terminal SET closed_at = $3, close_reason = $2, detached_at = NULL
            WHERE issue_id = $1 AND kind = 'workspace' AND closed_at IS NULL
            RETURNING id, issue_id AS "issue_id!", workspace_id AS "workspace_id!", worker_id,
                member_id, created_at, opened_at, detached_at, closed_at, close_reason
            "#,
            issue_id,
            reason,
            now,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Closes the workspace terminals of a worker that a person attached to: when the worker
    /// connects again, the shells it had are gone. A terminal not attached yet is left to its
    /// ticket.
    pub async fn close_worker_terminals(
        &mut self,
        worker_id: Uuid,
        reason: &str,
        now: OffsetDateTime,
    ) -> Result<Vec<TerminalRow>, Error> {
        sqlx::query_as!(
            TerminalRow,
            r#"
            UPDATE terminal SET closed_at = $3, close_reason = $2, detached_at = NULL
            WHERE worker_id = $1 AND kind = 'workspace' AND closed_at IS NULL
                AND opened_at IS NOT NULL
            RETURNING id, issue_id AS "issue_id!", workspace_id AS "workspace_id!", worker_id,
                member_id, created_at, opened_at, detached_at, closed_at, close_reason
            "#,
            worker_id,
            reason,
            now,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Closes the workspace terminals whose first ticket expired unused; the terminals it
    /// closed.
    pub async fn close_unattached_terminals(
        &mut self,
        reason: &str,
        now: OffsetDateTime,
    ) -> Result<Vec<TerminalRow>, Error> {
        sqlx::query_as!(
            TerminalRow,
            r#"
            UPDATE terminal SET closed_at = $2, close_reason = $1, detached_at = NULL
            WHERE kind = 'workspace' AND closed_at IS NULL AND opened_at IS NULL
                AND expires_at <= $2
            RETURNING id, issue_id AS "issue_id!", workspace_id AS "workspace_id!", worker_id,
                member_id, created_at, opened_at, detached_at, closed_at, close_reason
            "#,
            reason,
            now,
        )
        .fetch_all(self.conn())
        .await
    }
}
