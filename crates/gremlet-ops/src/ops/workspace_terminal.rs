//! Workspace terminal operations (WRK-17, D71; architecture section 7.8): open a live shell
//! into an issue's workspace on the worker that holds it, get a new ticket to reattach to it,
//! and close it. Each open terminal has a row that records who opened it, on which issue and
//! worker, and when and why it closed; the bytes go through the gateway and are never stored.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use gremlet_core::id::{IssueId, MemberId, TerminalId, WorkerId};
use gremlet_core::model::Role;
use gremlet_core::timestamp::Timestamp;
use gremlet_core::worker::{parse_terminal_ticket, terminal_ticket};
use gremlet_core::{Error, Result};
use gremlet_db::{NewWorkspaceTerminal, TerminalRow, TerminalTargetRow};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::{Duration, OffsetDateTime};

use super::issue::find_row;
use super::worker::MEMBERS_ONLY;
use crate::operation::{
    Audience, Capability, Change, ChangeKind, Cx, Decision, Effect, HttpBinding, Operation,
    OperationDef,
};
use crate::platform::internal;
use crate::terminals::{self, CloseReason};

/// How long a workspace terminal's ticket can be used to attach to it.
const TICKET_TTL: Duration = Duration::seconds(60);
/// The path a client opens a workspace terminal's WebSocket on, with the terminal id after it.
pub const WORKSPACE_TERMINAL_PATH: &str = "/terminal/v1/workspace/";
/// The feature a worker offers when it opens terminals in workspaces.
pub const TERMINAL_FEATURE: &str = "terminal.v1";

/// A workspace terminal to attach to: where, with what, and until when.
#[derive(Debug, Serialize, JsonSchema)]
pub struct WorkspaceTerminal {
    /// The terminal's identifier.
    pub terminal_id: TerminalId,
    /// The issue whose workspace it opens.
    pub issue_id: IssueId,
    /// The worker the shell runs on.
    pub worker_id: WorkerId,
    /// Where to open the terminal's WebSocket on this instance: binary messages carry the
    /// terminal's bytes both ways, a text message `{"cols": 120, "rows": 40}` resizes it, and a
    /// last text message says why it ended.
    pub stream_path: String,
    /// Offer it as a WebSocket subprotocol, next to gremlet-terminal.v1, to attach. Single
    /// use and short-lived; it attaches to this terminal only.
    pub ticket: String,
    /// When the ticket stops attaching.
    pub expires_at: Timestamp,
    /// A terminal nothing goes through for this long is closed.
    pub idle_seconds: u64,
    /// A terminal whose connection dropped stays open this long for a reattach with
    /// workspace_terminal.attach.
    pub grace_seconds: u64,
}

/// What the change feed shows of a workspace terminal, to its member only.
#[derive(Debug, Serialize)]
struct TerminalChange {
    id: TerminalId,
    issue_id: IssueId,
    worker_id: WorkerId,
    member_id: MemberId,
    created_at: Timestamp,
    closed_at: Option<Timestamp>,
    close_reason: Option<String>,
}

fn terminal_change(row: &TerminalRow, kind: ChangeKind, label: String) -> Result<Change> {
    let member_id = MemberId::from_uuid(row.member_id);
    Change::new(
        "terminal",
        row.id,
        kind,
        label,
        &TerminalChange {
            id: TerminalId::from_uuid(row.id),
            issue_id: IssueId::from_uuid(row.issue_id),
            worker_id: WorkerId::from_uuid(row.worker_id),
            member_id,
            created_at: row.created_at.into(),
            closed_at: row.closed_at.map(Into::into),
            close_reason: row.close_reason.clone(),
        },
        Audience::member(member_id),
    )
}

/// A fresh ticket and the SHA-256 the row keeps of it.
fn ticket(cx: &Cx) -> Result<(String, [u8; 32])> {
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret).expect("the operating system provides randomness");
    let ticket = terminal_ticket(cx.principal().org_id(), &URL_SAFE_NO_PAD.encode(secret));
    let (_, hash) =
        parse_terminal_ticket(&ticket).ok_or_else(|| internal("a fresh ticket did not parse"))?;
    Ok((ticket, hash))
}

fn attachable(
    cx: &Cx,
    row: &TerminalRow,
    ticket: String,
    expires_at: OffsetDateTime,
) -> WorkspaceTerminal {
    WorkspaceTerminal {
        terminal_id: TerminalId::from_uuid(row.id),
        issue_id: IssueId::from_uuid(row.issue_id),
        worker_id: WorkerId::from_uuid(row.worker_id),
        stream_path: format!("{WORKSPACE_TERMINAL_PATH}{}", TerminalId::from_uuid(row.id)),
        ticket,
        expires_at: expires_at.into(),
        idle_seconds: cx.terminals.idle.as_secs(),
        grace_seconds: cx.terminals.grace.as_secs(),
    }
}

/// Who may open a terminal into an issue's workspace (section 7.8): on a personal worker its
/// owner; on a shared worker the issue's responsible member, and owners and admins. Seeing the
/// issue is not enough, and a team never may.
fn may_open(cx: &Cx, target: &TerminalTargetRow) -> Decision {
    if cx.principal().team().is_some() {
        return Decision::Deny("a team cannot open a terminal".to_owned());
    }
    let member = cx.principal().member_id().uuid();
    match target.owner_member_id {
        Some(owner) if owner == member => Decision::Allow,
        Some(_) => Decision::Deny(
            "this issue's workspace is on another member's personal worker: only its owner opens \
             a terminal there"
                .to_owned(),
        ),
        None if target.responsible_member_id == member
            || matches!(cx.principal().role(), Role::Owner | Role::Admin) =>
        {
            Decision::Allow
        }
        None => Decision::Deny(
            "only the issue's responsible member, owners, and admins open a terminal into its \
             workspace"
                .to_owned(),
        ),
    }
}

async fn target(cx: &mut Cx, issue: &str) -> Result<TerminalTargetRow> {
    let issue = find_row(cx, issue).await?;
    cx.tenant()
        .terminal_target(issue.id)
        .await
        .map_err(internal)?
        .ok_or_else(|| Error::not_found("no issue has this id or key"))
}

/// The issue whose workspace to open a terminal in.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceTerminalOpenInput {
    /// The issue: an id or a key.
    pub issue: String,
}

pub struct WorkspaceTerminalOpen;

impl Operation for WorkspaceTerminalOpen {
    type Input = WorkspaceTerminalOpenInput;
    type Output = WorkspaceTerminal;

    const DEF: OperationDef = OperationDef {
        name: "workspace_terminal.open",
        summary: "Open a terminal in an issue's workspace",
        description: "Opens a live shell in the directory of an issue's workspace on the worker \
            that holds it, beside any run, without interrupting the agent, and returns a \
            single-use ticket to attach to it. On a personal worker that runs workspaces on its \
            host, the shell runs unconfined as the worker's operating-system user, with \
            everything that user can reach, which is why only that worker's owner can open one. \
            On a shared worker, the issue's responsible member and the organization's owners and \
            admins can; the shell runs in a container over the workspace, with none of the run's \
            secrets and no harness login. Nothing typed or printed is stored; the audit log \
            records who opened and closed it. It closes when you close it, after the idle time, \
            when the issue closes, or when its connection stays away past the grace.",
        http: HttpBinding::post("/v1/workspace-terminals").created(),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"issue": "iss_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(cx: &mut Cx, input: &Self::Input) -> Result<Decision> {
        let target = target(cx, &input.issue).await?;
        Ok(may_open(cx, &target))
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let target = target(cx, &input.issue).await?;
        if target.issue_closed {
            return Err(Error::conflict(
                "the issue is closed, and so is its workspace",
            ));
        }
        let (Some(workspace_id), Some(worker_id)) = (target.workspace_id, target.worker_id) else {
            return Err(Error::conflict(
                "the issue has no workspace on a worker yet; it gets one at its first run",
            ));
        };
        if target.worker_revoked || target.worker_status.as_deref() != Some("online") {
            return Err(Error::conflict(
                "the worker that holds the issue's workspace is not connected",
            ));
        }
        if !target
            .worker_features
            .iter()
            .flatten()
            .any(|feature| feature == TERMINAL_FEATURE)
        {
            return Err(Error::conflict(
                "the worker that holds the issue's workspace does not open terminals; update it",
            ));
        }
        terminals::close_unattached(cx.tenant()).await?;
        let member_id = cx.principal().member_id();
        let settings = cx.terminals;
        let (by_member, by_worker) = cx
            .tenant()
            .open_terminal_counts(member_id.uuid(), worker_id)
            .await
            .map_err(internal)?;
        if by_member >= i64::from(settings.per_member) {
            return Err(Error::conflict(format!(
                "you have {by_member} open terminals, the most one person may have; close one first"
            )));
        }
        if by_worker >= i64::from(settings.per_worker) {
            return Err(Error::conflict(format!(
                "the worker has {by_worker} open terminals, the most it takes; try again when one closes"
            )));
        }
        let (ticket, ticket_hash) = ticket(cx)?;
        let terminal_id = TerminalId::new();
        let expires_at = OffsetDateTime::now_utc() + TICKET_TTL;
        cx.tenant()
            .insert_workspace_terminal(&NewWorkspaceTerminal {
                id: terminal_id.uuid(),
                issue_id: target.issue_id,
                workspace_id,
                worker_id,
                member_id: member_id.uuid(),
                ticket_hash: &ticket_hash,
                expires_at,
            })
            .await
            .map_err(internal)?;
        let row = cx
            .tenant()
            .workspace_terminal(terminal_id.uuid())
            .await
            .map_err(internal)?
            .ok_or_else(|| internal("a terminal just recorded is gone"))?;
        let label = format!(
            "{terminal_id} on issue {} on worker {}",
            IssueId::from_uuid(row.issue_id),
            WorkerId::from_uuid(worker_id),
        );
        cx.changed(terminal_change(&row, ChangeKind::Created, label)?);
        Ok(attachable(cx, &row, ticket, expires_at))
    }
}

/// Whose terminals to list: the caller's own, of one issue or of all.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceTerminalListInput {
    /// Only this issue's terminals, by id or key. Leave it out for all of yours.
    pub issue: Option<String>,
}

/// One of your workspace terminals that is open.
#[derive(Debug, Serialize, JsonSchema)]
pub struct OpenTerminal {
    /// The terminal's identifier.
    pub terminal_id: TerminalId,
    /// The issue whose workspace it is in.
    pub issue_id: IssueId,
    /// The worker the shell runs on.
    pub worker_id: WorkerId,
    /// Where to open its WebSocket, with a ticket from workspace_terminal.attach.
    pub stream_path: String,
    /// When it was opened.
    pub created_at: Timestamp,
    /// When a client first attached to it; null until one does.
    pub attached_at: Option<Timestamp>,
    /// When its client went away, if none is attached now: it closes once the grace passes.
    pub detached_at: Option<Timestamp>,
}

/// Your open workspace terminals.
#[derive(Debug, Serialize, JsonSchema)]
pub struct WorkspaceTerminalListing {
    /// Oldest first.
    pub items: Vec<OpenTerminal>,
}

pub struct WorkspaceTerminalList;

impl Operation for WorkspaceTerminalList {
    type Input = WorkspaceTerminalListInput;
    type Output = WorkspaceTerminalListing;

    const DEF: OperationDef = OperationDef {
        name: "workspace_terminal.list",
        summary: "List your open workspace terminals",
        description: "Lists the workspace terminals you opened that are still open, of one issue \
            or of all, so a client that reloaded can find the ones to reattach to with \
            workspace_terminal.attach. Never lists another member's terminals.",
        http: HttpBinding::get("/v1/workspace-terminals"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: MEMBERS_ONLY,
        example: r#"{"issue": "iss_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(cx: &mut Cx, _input: &Self::Input) -> Result<Decision> {
        if cx.principal().team().is_some() {
            return Ok(Decision::Deny("a team has no terminals".to_owned()));
        }
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let issue = match &input.issue {
            Some(issue) => Some(find_row(cx, issue).await?.id),
            None => None,
        };
        let member = cx.principal().member_id().uuid();
        let rows = cx
            .tenant()
            .open_member_terminals(member, issue, OffsetDateTime::now_utc())
            .await
            .map_err(internal)?;
        Ok(WorkspaceTerminalListing {
            items: rows
                .into_iter()
                .map(|row| OpenTerminal {
                    terminal_id: TerminalId::from_uuid(row.id),
                    issue_id: IssueId::from_uuid(row.issue_id),
                    worker_id: WorkerId::from_uuid(row.worker_id),
                    stream_path: format!(
                        "{WORKSPACE_TERMINAL_PATH}{}",
                        TerminalId::from_uuid(row.id)
                    ),
                    created_at: row.created_at.into(),
                    attached_at: row.opened_at.map(Into::into),
                    detached_at: row.detached_at.map(Into::into),
                })
                .collect(),
        })
    }
}

/// The terminal to reattach to.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceTerminalAttachInput {
    /// The terminal.
    pub terminal_id: TerminalId,
}

/// One of your workspace terminals that is still open.
async fn own_open(cx: &mut Cx, terminal_id: TerminalId) -> Result<TerminalRow> {
    let row = cx
        .tenant()
        .workspace_terminal(terminal_id.uuid())
        .await
        .map_err(internal)?
        .filter(|row| row.member_id == cx.principal().member_id().uuid())
        .ok_or_else(|| Error::not_found("you have no terminal with this id"))?;
    if let Some(reason) = &row.close_reason {
        return Err(Error::conflict(format!("the terminal is closed: {reason}")));
    }
    Ok(row)
}

pub struct WorkspaceTerminalAttach;

impl Operation for WorkspaceTerminalAttach {
    type Input = WorkspaceTerminalAttachInput;
    type Output = WorkspaceTerminal;

    const DEF: OperationDef = OperationDef {
        name: "workspace_terminal.attach",
        summary: "Get a new ticket for one of your workspace terminals",
        description: "Returns a new single-use ticket to attach to a workspace terminal you \
            opened that is still open, for example after its connection dropped: within the \
            grace the shell is still there, with whatever it was running. Only the member who \
            opened a terminal can attach to it.",
        http: HttpBinding::post("/v1/workspace-terminals/{terminal_id}/attach"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"terminal_id": "term_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(cx: &mut Cx, _input: &Self::Input) -> Result<Decision> {
        if cx.principal().team().is_some() {
            return Ok(Decision::Deny(
                "a team cannot attach to a terminal".to_owned(),
            ));
        }
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let row = own_open(cx, input.terminal_id).await?;
        let (ticket, ticket_hash) = ticket(cx)?;
        let expires_at = OffsetDateTime::now_utc() + TICKET_TTL;
        if !cx
            .tenant()
            .renew_terminal_ticket(row.id, &ticket_hash, expires_at)
            .await
            .map_err(internal)?
        {
            return Err(Error::conflict("the terminal closed"));
        }
        let label = format!("{} for a reattach", input.terminal_id);
        cx.changed(terminal_change(&row, ChangeKind::Updated, label)?);
        Ok(attachable(cx, &row, ticket, expires_at))
    }
}

/// The terminal to close.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceTerminalCloseInput {
    /// The terminal.
    pub terminal_id: TerminalId,
}

/// A workspace terminal that is closed.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ClosedTerminal {
    /// The terminal's identifier.
    pub terminal_id: TerminalId,
    /// When it closed.
    pub closed_at: Timestamp,
    /// Why: closed, exited, idle, disconnected, issue_closed, workspace_released, or
    /// worker_gone.
    pub close_reason: String,
}

pub struct WorkspaceTerminalClose;

impl Operation for WorkspaceTerminalClose {
    type Input = WorkspaceTerminalCloseInput;
    type Output = ClosedTerminal;

    const DEF: OperationDef = OperationDef {
        name: "workspace_terminal.close",
        summary: "Close one of your workspace terminals",
        description: "Closes a workspace terminal you opened: the shell and what runs in it end. \
            Closing one that is closed already says when and why it closed.",
        http: HttpBinding::post("/v1/workspace-terminals/{terminal_id}/close"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"terminal_id": "term_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(cx: &mut Cx, _input: &Self::Input) -> Result<Decision> {
        if cx.principal().team().is_some() {
            return Ok(Decision::Deny("a team cannot close a terminal".to_owned()));
        }
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let row = cx
            .tenant()
            .workspace_terminal(input.terminal_id.uuid())
            .await
            .map_err(internal)?
            .filter(|row| row.member_id == cx.principal().member_id().uuid())
            .ok_or_else(|| Error::not_found("you have no terminal with this id"))?;
        let row = match cx
            .tenant()
            .close_terminal(
                row.id,
                CloseReason::Closed.as_str(),
                OffsetDateTime::now_utc(),
            )
            .await
            .map_err(internal)?
        {
            Some(closed) => closed,
            None => row,
        };
        let (Some(closed_at), Some(close_reason)) = (row.closed_at, row.close_reason.clone())
        else {
            return Err(internal("a closed terminal has no close time"));
        };
        let label = format!("{} ({close_reason})", input.terminal_id);
        cx.changed(terminal_change(&row, ChangeKind::Updated, label)?);
        Ok(ClosedTerminal {
            terminal_id: input.terminal_id,
            closed_at: closed_at.into(),
            close_reason,
        })
    }
}
