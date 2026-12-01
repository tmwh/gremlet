//! Workspace terminals (WRK-17, D71; architecture section 7.8): the platform's side of a live
//! shell into an issue's workspace. The operations open one with a single-use ticket, give its
//! member a new ticket to reattach, and close it; the gateway relays the bytes and calls back
//! here as a client attaches, goes away, and as the terminal ends. Each terminal's row is its
//! audit record, and every close writes an audit event that says why. Nothing typed or printed
//! reaches this module.

use std::time::Duration;

use gremlet_core::Result;
use gremlet_core::id::{IssueId, MemberId, OrganizationId, TerminalId, WorkerId};
use gremlet_core::worker::WorkerCredential;
use gremlet_db::{NewAuditEvent, Tenant, TerminalRow};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::Platform;
use crate::platform::internal;

/// The instance's limits on workspace terminals. Each is a setting of the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalSettings {
    /// A terminal nobody types into and that prints nothing for this long is closed.
    pub idle: Duration,
    /// How long a terminal whose client went away waits for a reattach.
    pub grace: Duration,
    /// Open workspace terminals per member.
    pub per_member: u32,
    /// Open workspace terminals per worker.
    pub per_worker: u32,
}

impl Default for TerminalSettings {
    fn default() -> Self {
        Self {
            idle: Duration::from_secs(30 * 60),
            grace: Duration::from_secs(60),
            per_member: 3,
            per_worker: 10,
        }
    }
}

/// Why a workspace terminal closed, as its record says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseReason {
    /// Its member closed it.
    Closed,
    /// The shell exited.
    Exited,
    /// Nothing went through it for the idle time.
    Idle,
    /// Its client went away and did not come back within the grace.
    Disconnected,
    /// The issue closed.
    IssueClosed,
    /// The issue's workspace was released.
    WorkspaceReleased,
    /// The worker disconnected.
    WorkerGone,
}

impl CloseReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Closed => "closed",
            Self::Exited => "exited",
            Self::Idle => "idle",
            Self::Disconnected => "disconnected",
            Self::IssueClosed => "issue_closed",
            Self::WorkspaceReleased => "workspace_released",
            Self::WorkerGone => "worker_gone",
        }
    }
}

/// A workspace terminal whose ticket the gateway just accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachedTerminal {
    pub terminal_id: TerminalId,
    /// The issue, whose id is its workspace's key on the worker.
    pub issue_id: IssueId,
    pub worker_id: WorkerId,
    pub member_id: MemberId,
    /// The first attach: the worker is to start the shell.
    pub first: bool,
}

/// Writes the audit event of a terminal that closed by itself or with its issue or workspace.
pub(crate) async fn audit_close(
    tenant: &mut Tenant,
    terminal: &TerminalRow,
    reason: CloseReason,
) -> Result<()> {
    let summary = format!(
        "closed the workspace terminal {} of member {} on issue {} on worker {}: {}",
        TerminalId::from_uuid(terminal.id),
        MemberId::from_uuid(terminal.member_id),
        IssueId::from_uuid(terminal.issue_id),
        WorkerId::from_uuid(terminal.worker_id),
        reason.as_str(),
    );
    tenant
        .append_audit_event(&NewAuditEvent {
            id: Uuid::now_v7(),
            occurred_at: OffsetDateTime::now_utc(),
            principal_type: "system",
            principal_id: Uuid::nil(),
            on_behalf_of_member_id: Some(terminal.member_id),
            via: "system",
            operation: "workspace_terminal.closed",
            resource_type: Some("terminal"),
            resource_id: Some(terminal.id),
            decision: "allowed",
            summary: &summary,
        })
        .await
        .map_err(internal)?;
    Ok(())
}

/// Closes the open terminals of an issue that closed, each with its audit event.
pub(crate) async fn close_for_issue(tenant: &mut Tenant, issue_id: Uuid) -> Result<()> {
    let closed = tenant
        .close_issue_terminals(
            issue_id,
            CloseReason::IssueClosed.as_str(),
            OffsetDateTime::now_utc(),
        )
        .await
        .map_err(internal)?;
    for terminal in &closed {
        audit_close(tenant, terminal, CloseReason::IssueClosed).await?;
    }
    Ok(())
}

/// Closes the workspace terminals whose first ticket expired unused, each with its audit event,
/// so they no longer count against the limits.
pub(crate) async fn close_unattached(tenant: &mut Tenant) -> Result<()> {
    let closed = tenant
        .close_unattached_terminals(
            CloseReason::Disconnected.as_str(),
            OffsetDateTime::now_utc(),
        )
        .await
        .map_err(internal)?;
    for terminal in &closed {
        audit_close(tenant, terminal, CloseReason::Disconnected).await?;
    }
    Ok(())
}

/// Closes the open terminals of an issue whose workspace was released, each with its audit
/// event.
pub(crate) async fn close_for_release(tenant: &mut Tenant, issue_id: Uuid) -> Result<()> {
    let closed = tenant
        .close_issue_terminals(
            issue_id,
            CloseReason::WorkspaceReleased.as_str(),
            OffsetDateTime::now_utc(),
        )
        .await
        .map_err(internal)?;
    for terminal in &closed {
        audit_close(tenant, terminal, CloseReason::WorkspaceReleased).await?;
    }
    Ok(())
}

impl Platform {
    /// Uses a workspace terminal's ticket: once, before it expires, on a terminal still open.
    pub async fn attach_workspace_terminal(
        &self,
        org: OrganizationId,
        terminal_id: TerminalId,
        ticket_hash: [u8; 32],
    ) -> Result<Option<AttachedTerminal>> {
        let mut tenant = self.tenant(org.uuid()).await?;
        let attached = tenant
            .attach_workspace_terminal(terminal_id.uuid(), &ticket_hash, OffsetDateTime::now_utc())
            .await
            .map_err(internal)?;
        tenant.commit().await.map_err(internal)?;
        Ok(attached.map(|row| AttachedTerminal {
            terminal_id: TerminalId::from_uuid(row.id),
            issue_id: IssueId::from_uuid(row.issue_id),
            worker_id: WorkerId::from_uuid(row.worker_id),
            member_id: MemberId::from_uuid(row.member_id),
            first: row.first,
        }))
    }

    /// Why a workspace terminal closed once its member, its issue, or its workspace closed it;
    /// None while it is open.
    pub async fn workspace_terminal_closed(
        &self,
        org: OrganizationId,
        terminal_id: TerminalId,
    ) -> Result<Option<String>> {
        let mut tenant = self.tenant(org.uuid()).await?;
        let row = tenant
            .workspace_terminal(terminal_id.uuid())
            .await
            .map_err(internal)?;
        tenant.commit().await.map_err(internal)?;
        Ok(match row {
            Some(row) => row.close_reason,
            None => Some(CloseReason::Closed.as_str().to_owned()),
        })
    }

    /// A worker connected: the shells it had are gone, so the terminals people attached to on
    /// it close, each with its audit event.
    pub async fn close_worker_terminals(&self, worker: &WorkerCredential) -> Result<()> {
        let mut tenant = self.tenant(worker.organization_id.uuid()).await?;
        let closed = tenant
            .close_worker_terminals(
                worker.worker_id.uuid(),
                CloseReason::WorkerGone.as_str(),
                OffsetDateTime::now_utc(),
            )
            .await
            .map_err(internal)?;
        for terminal in &closed {
            audit_close(&mut tenant, terminal, CloseReason::WorkerGone).await?;
        }
        tenant.commit().await.map_err(internal)
    }

    /// Records that a workspace terminal's client went away; it waits for a reattach.
    pub async fn detach_workspace_terminal(
        &self,
        org: OrganizationId,
        terminal_id: TerminalId,
    ) -> Result<()> {
        let mut tenant = self.tenant(org.uuid()).await?;
        tenant
            .detach_terminal(terminal_id.uuid(), OffsetDateTime::now_utc())
            .await
            .map_err(internal)?;
        tenant.commit().await.map_err(internal)
    }

    /// Closes a workspace terminal that ended by itself, with its audit event. Nothing when it
    /// was closed already.
    pub async fn close_workspace_terminal(
        &self,
        org: OrganizationId,
        terminal_id: TerminalId,
        reason: CloseReason,
    ) -> Result<()> {
        let mut tenant = self.tenant(org.uuid()).await?;
        let closed = tenant
            .close_terminal(
                terminal_id.uuid(),
                reason.as_str(),
                OffsetDateTime::now_utc(),
            )
            .await
            .map_err(internal)?;
        if let Some(terminal) = &closed {
            audit_close(&mut tenant, terminal, reason).await?;
        }
        tenant.commit().await.map_err(internal)
    }

    /// The instance's terminal settings.
    pub fn terminal_settings(&self) -> TerminalSettings {
        self.terminals
    }
}
