//! Notifications (NTF-1 to NTF-3, WP-29; architecture sections 8.16 and 12.3): the rows of a
//! member's inbox, raised in the transaction of their cause and resolved in the transaction that
//! settles it, and the web push the orchestrator sends for them afterwards. Pushing never runs in
//! the cause's transaction: a push service that fails or hangs cannot fail, slow, or roll back
//! what raised the notification.

use std::sync::Arc;
use std::time::Duration;

use gremlet_core::id::{
    ApprovalId, AskId, BudgetId, DeliverableId, HoldId, IssueId, MemberId, NotificationId, TeamId,
};
use gremlet_core::model::{
    AskKind, BudgetMetric, BudgetPeriod, BudgetScope, CannotRunCause, HoldReason, RunBlockedReason,
};
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::Sight;
use gremlet_db::{
    ApprovalRow, AskRow, BudgetRow, Db, HoldRow, NewNotification, NotificationRow, PushDeliveryRow,
    PushResult, RunRow, Tenant,
};
use gremlet_integrations::webpush::{PushOutcome, Subscription, Urgency, VapidKey, WebPush};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio::sync::{OnceCell, Semaphore};
use uuid::Uuid;

use crate::keys::Keyring;
use crate::operation::{Audience, Change, ChangeKind, Cx};
use crate::ops::deliverable::ReviewDecision;
use crate::platform::internal;

/// What a notification is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NotificationKind {
    /// A team asks a question the member may answer.
    Ask,
    /// A call waits for the member's approval.
    Approval,
    /// A deliverable waits for the member's review.
    ReviewRequested,
    /// Someone else reviewed a deliverable or a pull request of the member's issue.
    ReviewDecided,
    /// A comment mentions the member.
    Mention,
    /// A run on the member's issue failed.
    RunFailed,
    /// A run on the member's issue ended needing a person for a reason no other card carries.
    RunNeedsYou,
    /// A worker refused to start a run on the member's issue.
    AssignmentRefused,
    /// A budget the member may raise crossed one of its thresholds.
    BudgetThreshold,
    /// A budget the member may raise ran out: what it covers is held until it is raised.
    BudgetExhausted,
    /// The orchestrator held the member's issue, such as after runs that changed nothing.
    Hold,
    /// An issue the member's issue waits on cannot run, so the member's issue cannot move.
    Stuck,
}

impl NotificationKind {
    pub const ALL: [Self; 12] = [
        Self::Ask,
        Self::Approval,
        Self::ReviewRequested,
        Self::ReviewDecided,
        Self::Mention,
        Self::RunFailed,
        Self::RunNeedsYou,
        Self::AssignmentRefused,
        Self::BudgetThreshold,
        Self::BudgetExhausted,
        Self::Hold,
        Self::Stuck,
    ];

    /// What pushes for a member who has not set push rules: what asks the member to act.
    pub const DEFAULT_PUSH: [Self; 8] = [
        Self::Ask,
        Self::Approval,
        Self::ReviewRequested,
        Self::RunFailed,
        Self::RunNeedsYou,
        Self::AssignmentRefused,
        Self::BudgetExhausted,
        Self::Hold,
    ];

    /// What goes to an issue's responsible member, and moves to the next one when it changes.
    /// A stuck card is not moved but settled, and raised again for the next member as what
    /// that member may see (`responsible_changed`).
    pub const RESPONSIBLE: [Self; 7] = [
        Self::Ask,
        Self::Approval,
        Self::ReviewRequested,
        Self::RunFailed,
        Self::RunNeedsYou,
        Self::AssignmentRefused,
        Self::Hold,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Approval => "approval",
            Self::ReviewRequested => "review_requested",
            Self::ReviewDecided => "review_decided",
            Self::Mention => "mention",
            Self::RunFailed => "run_failed",
            Self::RunNeedsYou => "run_needs_you",
            Self::AssignmentRefused => "assignment_refused",
            Self::BudgetThreshold => "budget_threshold",
            Self::BudgetExhausted => "budget_exhausted",
            Self::Hold => "hold",
            Self::Stuck => "stuck",
        }
    }

    /// Whether it asks the member to act, and stays open until the cause is settled.
    pub fn action_required(self) -> bool {
        !matches!(
            self,
            Self::ReviewDecided | Self::Mention | Self::BudgetThreshold
        )
    }

    /// The path that opens a notification of this kind in the web app: a budget's on the
    /// usage page, any other on its issue, else the inbox.
    fn url(self, issue_key: Option<&str>) -> String {
        match (self, issue_key) {
            (Self::BudgetThreshold | Self::BudgetExhausted, _) => "/usage".to_owned(),
            (_, Some(key)) => format!("/issues?issue={key}"),
            (_, None) => "/inbox".to_owned(),
        }
    }
}

impl std::str::FromStr for NotificationKind {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == text)
            .ok_or_else(|| internal(format!("an unknown notification kind {text}")))
    }
}

pub(crate) fn kind_names(kinds: &[NotificationKind]) -> Vec<String> {
    kinds.iter().map(|kind| kind.as_str().to_owned()).collect()
}

/// The issue a notification is about.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct NotificationIssue {
    /// The issue's identifier.
    pub id: IssueId,
    /// Its key, such as WEB-12.
    pub key: String,
    /// Its title.
    pub title: String,
}

/// What a card's cause is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReferenceKind {
    /// A team's ask.
    Ask,
    /// A call waiting for approval.
    Approval,
    /// A deliverable to review.
    Deliverable,
    /// A review of a deliverable.
    DeliverableReview,
    /// A comment that mentions the member.
    Comment,
    /// A run.
    Run,
    /// A hold, such as a budget's.
    Hold,
    /// A budget.
    Budget,
    /// An issue other issues wait on, which cannot run.
    Issue,
}

/// The thing a card is about: its kind and its identifier, such as an ask and `ask_…`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct NotificationReference {
    /// What kind of thing it is.
    pub kind: ReferenceKind,
    /// Its identifier, such as `ask_…` or `run_…`. Empty on a stuck card about an issue the
    /// member may not read.
    pub id: String,
}

impl NotificationReference {
    /// From a stored cause, such as `ask:<id>`, `refused:<run id>`, or
    /// `budget:<id>:<period start>:<threshold>`.
    fn parse(stored: &str) -> Result<Self> {
        let mut segments = stored.split(':');
        let kind = match segments.next() {
            Some("ask") => ReferenceKind::Ask,
            Some("approval") => ReferenceKind::Approval,
            Some("deliverable") => ReferenceKind::Deliverable,
            Some("review") => ReferenceKind::DeliverableReview,
            Some("comment") => ReferenceKind::Comment,
            Some("run" | "refused") => ReferenceKind::Run,
            Some("hold") => ReferenceKind::Hold,
            Some("budget") => ReferenceKind::Budget,
            Some("stuck") => ReferenceKind::Issue,
            _ => {
                return Err(internal(format!(
                    "a notification with an unknown cause {stored}"
                )));
            }
        };
        let id = segments
            .next()
            .filter(|id| !id.is_empty())
            .ok_or_else(|| internal(format!("a notification cause without an id: {stored}")))?;
        Ok(Self {
            kind,
            id: id.to_owned(),
        })
    }
}

/// A budget, as its cards name it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BudgetParts {
    /// The budget's identifier.
    pub id: BudgetId,
    /// What it covers.
    pub scope: BudgetScope,
    /// The project's or team's name or the issue's key; null for the organization.
    pub scope_name: Option<String>,
    /// What it counts.
    pub metric: BudgetMetric,
    /// The period its counter covers.
    pub period: BudgetPeriod,
    /// Its limit, in the metric's unit.
    pub limit: f64,
}

impl BudgetParts {
    /// Such as "project Core" or "the organization".
    fn label(&self) -> String {
        match (self.scope, &self.scope_name) {
            (BudgetScope::Organization, _) => "the organization".to_owned(),
            (BudgetScope::Subtree, Some(name)) => format!("team {name} and the teams below it"),
            (scope, Some(name)) => format!("{} {name}", scope.as_str()),
            (scope, None) => scope.as_str().to_owned(),
        }
    }

    /// Such as "daily run time".
    fn limit_name(&self) -> String {
        let metric = match self.metric {
            BudgetMetric::RunSeconds => "run time",
            other => other.as_str(),
        };
        let period = match self.period {
            BudgetPeriod::Day => "daily ",
            BudgetPeriod::Week => "weekly ",
            BudgetPeriod::Month => "monthly ",
            BudgetPeriod::Total => "",
        };
        format!("{period}{metric}")
    }
}

/// The parts of a card's title as data, so a client words and translates the sentence itself.
/// `title` is the English sentence made of them. Text parts are the first line of what they
/// quote, clipped.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[schemars(transform = describe_kind)]
pub enum NotificationParts {
    /// "Answer: <prompt>", "Provide a secret: <prompt>", or "Do a step: <prompt>".
    Ask {
        /// What the team asks for.
        ask: AskKind,
        /// The question or the step.
        prompt: String,
    },
    /// "Approve or deny: <summary>".
    Approval {
        /// What the call would do.
        summary: String,
    },
    /// "Review: <deliverable>".
    ReviewRequested {
        /// The deliverable's title.
        deliverable: String,
    },
    /// "Approved: <deliverable>" or "Changes requested: <deliverable>".
    ReviewDecided {
        /// What the reviewer decided.
        decision: ReviewDecision,
        /// The deliverable's title.
        deliverable: String,
    },
    /// "Mentioned: <comment>".
    Mention {
        /// The comment.
        comment: String,
    },
    /// "A run failed", with what it said when it said something.
    RunFailed {
        /// The error or the lead's note; null when the run said nothing.
        said: Option<String>,
    },
    /// "A run needs you: <reason>", for a reason no other card carries: a run that waits on an
    /// ask, an approval, or a review raises no card of its own.
    RunNeedsYou {
        /// Why the run needs a person.
        reason: String,
    },
    /// "A worker refused to start the run: <reason>".
    AssignmentRefused {
        /// Why the worker refused.
        reason: RunBlockedReason,
    },
    /// "Budget of <budget> at <threshold>% of its <limit> limit".
    BudgetThreshold {
        /// The budget.
        budget: BudgetParts,
        /// The threshold crossed, in percent of the limit.
        threshold: i32,
        /// How much of the limit is used.
        used: f64,
    },
    /// "Raise the budget of <budget>: its <limit> limit is used up".
    BudgetExhausted {
        /// The budget.
        budget: BudgetParts,
    },
    /// "The issue is held: release the hold to resume it".
    Hold {
        /// Why the issue is held.
        reason: HoldReason,
    },
    /// "<issue> cannot run, and your issue waits on it: <text>", or "An issue you cannot see
    /// cannot run, and your issue waits on it" when the member may not read that issue.
    Stuck {
        /// The key of the issue that cannot run; null when the member may not read it.
        issue: Option<String>,
        /// Why its team cannot run it.
        cause: CannotRunCause,
        /// The statement that issue shows, in plain words; null when the member may not read
        /// it.
        text: Option<String>,
    },
}

/// Describes the tag every variant of NotificationParts carries.
fn describe_kind(schema: &mut schemars::Schema) {
    let variants = schema
        .get_mut("oneOf")
        .and_then(serde_json::Value::as_array_mut);
    for variant in variants.into_iter().flatten() {
        if let Some(kind) = variant.pointer_mut("/properties/kind")
            && let Some(kind) = kind.as_object_mut()
        {
            kind.insert(
                "description".to_owned(),
                "The card's kind, the same as the notification's.".into(),
            );
        }
    }
}

impl NotificationParts {
    pub fn kind(&self) -> NotificationKind {
        match self {
            Self::Ask { .. } => NotificationKind::Ask,
            Self::Approval { .. } => NotificationKind::Approval,
            Self::ReviewRequested { .. } => NotificationKind::ReviewRequested,
            Self::ReviewDecided { .. } => NotificationKind::ReviewDecided,
            Self::Mention { .. } => NotificationKind::Mention,
            Self::RunFailed { .. } => NotificationKind::RunFailed,
            Self::RunNeedsYou { .. } => NotificationKind::RunNeedsYou,
            Self::AssignmentRefused { .. } => NotificationKind::AssignmentRefused,
            Self::BudgetThreshold { .. } => NotificationKind::BudgetThreshold,
            Self::BudgetExhausted { .. } => NotificationKind::BudgetExhausted,
            Self::Hold { .. } => NotificationKind::Hold,
            Self::Stuck { .. } => NotificationKind::Stuck,
        }
    }

    /// The English title.
    fn title(&self) -> String {
        match self {
            Self::Ask { ask, prompt } => {
                let action = match ask {
                    AskKind::Secret => "Provide a secret",
                    AskKind::ManualStep => "Do a step",
                    _ => "Answer",
                };
                format!("{action}: {prompt}")
            }
            Self::Approval { summary } => format!("Approve or deny: {summary}"),
            Self::ReviewRequested { deliverable } => format!("Review: {deliverable}"),
            Self::ReviewDecided {
                decision,
                deliverable,
            } => format!(
                "{}: {deliverable}",
                match decision {
                    ReviewDecision::Approve => "Approved",
                    ReviewDecision::RequestChanges => "Changes requested",
                }
            ),
            Self::Mention { comment } => format!("Mentioned: {comment}"),
            Self::RunFailed { said: Some(said) } => format!("A run failed: {said}"),
            Self::RunFailed { said: None } => "A run failed".to_owned(),
            Self::RunNeedsYou { reason } => format!("A run needs you: {reason}"),
            Self::AssignmentRefused { reason } => format!(
                "A worker refused to start the run: {}",
                reason.as_str().replace('_', " ")
            ),
            Self::BudgetThreshold {
                budget, threshold, ..
            } => format!(
                "Budget of {} at {threshold}% of its {} limit",
                budget.label(),
                budget.limit_name()
            ),
            Self::BudgetExhausted { budget } => format!(
                "Raise the budget of {}: its {} limit is used up",
                budget.label(),
                budget.limit_name()
            ),
            Self::Hold { .. } => "The issue is held: release the hold to resume it".to_owned(),
            Self::Stuck {
                issue: Some(issue),
                text: Some(text),
                ..
            } => format!("{issue} cannot run, and your issue waits on it: {text}"),
            Self::Stuck { .. } => {
                "An issue you cannot see cannot run, and your issue waits on it".to_owned()
            }
        }
    }
}

/// One card in a member's inbox.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Notification {
    /// The notification's identifier.
    pub id: NotificationId,
    /// What it is about.
    pub kind: NotificationKind,
    /// The issue it is about.
    pub issue: Option<NotificationIssue>,
    /// The thing it is about, such as the ask or the run. Every card of one cause has the same.
    pub reference: NotificationReference,
    /// The team that raised it, such as the team that asked or whose run failed; null for what
    /// a person or the platform raised.
    pub team_id: Option<TeamId>,
    /// What happened and what to do, in one line of English.
    pub title: String,
    /// The title's parts, for a client to word the sentence in its own language. Null only on a
    /// card raised before cards had them: show its title.
    pub parts: Option<NotificationParts>,
    /// The start of the question, the error, or the comment.
    pub excerpt: Option<String>,
    /// Whether it asks the member to act. Such a card stays open until its cause is settled.
    pub action_required: bool,
    /// When it was raised.
    pub created_at: Timestamp,
    /// When the member read it; null while it is unread.
    pub read_at: Option<Timestamp>,
    /// When its cause was settled: the ask answered, the approval decided, a later run started.
    pub resolved_at: Option<Timestamp>,
    /// The member who settled it, such as by answering the ask.
    pub resolved_by_member_id: Option<MemberId>,
    /// The team that settled it, such as by withdrawing its deliverable. With neither, a settled
    /// card was settled by the platform: a later run started, the approval expired.
    pub resolved_by_team_id: Option<TeamId>,
    /// Set when the card was settled by moving it to this member, the issue's new responsible
    /// member, who has it now.
    pub moved_to_member_id: Option<MemberId>,
    /// The path that opens it in the web app.
    pub url: String,
}

impl Notification {
    pub(crate) fn from_row(row: NotificationRow) -> Result<Self> {
        let issue = match (row.issue_id, row.issue_key, row.issue_title) {
            (Some(id), Some(key), Some(title)) => Some(NotificationIssue {
                id: IssueId::from_uuid(id),
                key,
                title,
            }),
            _ => None,
        };
        let kind: NotificationKind = row.kind.parse()?;
        let parts: Option<NotificationParts> = row
            .parts
            .map(serde_json::from_value)
            .transpose()
            .map_err(internal)?;
        let mut reference = NotificationReference::parse(&row.reference)?;
        if matches!(parts, Some(NotificationParts::Stuck { issue: None, .. })) {
            reference.id.clear();
        }
        Ok(Self {
            id: NotificationId::from_uuid(row.id),
            kind,
            url: kind.url(issue.as_ref().map(|issue| issue.key.as_str())),
            issue,
            reference,
            team_id: row.team_id.map(TeamId::from_uuid),
            title: row.title,
            parts,
            excerpt: row.excerpt,
            action_required: row.action_required,
            created_at: row.created_at.into(),
            read_at: row.read_at.map(Into::into),
            resolved_at: row.resolved_at.map(Into::into),
            resolved_by_member_id: row.resolved_by_member_id.map(MemberId::from_uuid),
            resolved_by_team_id: row.resolved_by_team_id.map(TeamId::from_uuid),
            moved_to_member_id: row.moved_to_member_id.map(MemberId::from_uuid),
        })
    }

    /// The change-feed entry, shown only to the notification's member.
    pub(crate) fn change(row: NotificationRow, kind: ChangeKind) -> Result<Change> {
        let member = MemberId::from_uuid(row.member_id);
        let notification = Self::from_row(row)?;
        let label = notification.title.clone();
        Ok(Change::new(
            "notification",
            notification.id.uuid(),
            kind,
            label,
            &notification,
            Audience::member(member),
        )?)
    }
}

const TITLE_MAX_CHARS: usize = 200;
const EXCERPT_MAX_CHARS: usize = 500;

fn clip(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut clipped: String = text.chars().take(max - 1).collect();
    clipped.push('…');
    clipped
}

/// One line of `text` for a title: its first line, clipped.
pub(crate) fn headline(text: &str) -> String {
    clip(text.lines().next().unwrap_or_default(), 120)
}

/// A notification to raise: its kind and title come from its parts.
pub(crate) struct Raise<'a> {
    pub parts: NotificationParts,
    pub member: Uuid,
    pub issue: Option<Uuid>,
    /// The team that raised it.
    pub team: Option<Uuid>,
    /// The cause, such as `ask:<id>`.
    pub reference: String,
    pub excerpt: Option<&'a str>,
    /// Who caused it: never notified of their own act.
    pub actor: Option<Uuid>,
}

/// Raises a notification in the cause's transaction, once per cause and member, and reports it
/// to the member's change feed. Whether it pushes is decided by the member's rules, as it is
/// stored; the push itself is the orchestrator's, after the transaction commits.
pub(crate) async fn raise(
    tenant: &mut Tenant,
    changes: &mut Vec<Change>,
    new: Raise<'_>,
) -> Result<()> {
    if new.actor == Some(new.member) {
        return Ok(());
    }
    let kind = new.parts.kind();
    let title = clip(&new.parts.title(), TITLE_MAX_CHARS);
    let parts = serde_json::to_value(&new.parts).map_err(internal)?;
    let excerpt = new
        .excerpt
        .map(|excerpt| clip(excerpt, EXCERPT_MAX_CHARS))
        .filter(|excerpt| !excerpt.is_empty());
    let defaults = kind_names(&NotificationKind::DEFAULT_PUSH);
    let row = tenant
        .insert_notification(&NewNotification {
            id: Uuid::now_v7(),
            member_id: new.member,
            kind: kind.as_str(),
            issue_id: new.issue,
            reference: &new.reference,
            title: &title,
            excerpt: excerpt.as_deref(),
            action_required: kind.action_required(),
            push_defaults: &defaults,
            team_id: new.team,
            parts: &parts,
        })
        .await
        .map_err(internal)?;
    if let Some(row) = row {
        changes.push(Notification::change(row, ChangeKind::Created)?);
    }
    Ok(())
}

/// The card for the issue's responsible member when a team asks.
pub(crate) async fn ask_raised(
    tenant: &mut Tenant,
    changes: &mut Vec<Change>,
    row: &AskRow,
) -> Result<()> {
    raise(
        tenant,
        changes,
        Raise {
            parts: NotificationParts::Ask {
                ask: row.kind.parse().map_err(internal)?,
                prompt: headline(&row.prompt),
            },
            member: row.responsible_member_id,
            issue: Some(row.issue_id),
            team: Some(row.team_id),
            reference: ask_reference(row.id),
            excerpt: Some(&row.prompt),
            actor: None,
        },
    )
    .await
}

pub(crate) fn ask_reference(id: Uuid) -> String {
    format!("ask:{}", AskId::from_uuid(id))
}

/// The card for the issue's responsible member when a call waits for approval.
pub(crate) async fn approval_raised(
    tenant: &mut Tenant,
    changes: &mut Vec<Change>,
    row: &ApprovalRow,
) -> Result<()> {
    raise(
        tenant,
        changes,
        Raise {
            parts: NotificationParts::Approval {
                summary: headline(&row.summary),
            },
            member: row.responsible_member_id,
            issue: Some(row.issue_id),
            team: Some(row.requested_by_team_id),
            reference: approval_reference(row.id),
            excerpt: Some(&row.summary),
            actor: None,
        },
    )
    .await
}

pub(crate) fn approval_reference(id: Uuid) -> String {
    format!("approval:{}", ApprovalId::from_uuid(id))
}

/// The cause of a card about a hold: resolved when the hold is released.
pub(crate) fn hold_reference(id: Uuid) -> String {
    format!("hold:{}", HoldId::from_uuid(id))
}

/// The card for the issue's responsible member when the orchestrator held the issue, such as
/// after runs that changed nothing; resolved when the hold is released.
pub(crate) async fn issue_held(
    tenant: &mut Tenant,
    changes: &mut Vec<Change>,
    run: &RunRow,
    hold: &HoldRow,
) -> Result<()> {
    let member = tenant
        .issue_responsible(run.issue_id)
        .await
        .map_err(internal)?
        .unwrap_or(run.responsible_member_id);
    raise(
        tenant,
        changes,
        Raise {
            parts: NotificationParts::Hold {
                reason: hold.reason.parse().map_err(internal)?,
            },
            member,
            issue: Some(run.issue_id),
            team: Some(run.team_id),
            reference: hold_reference(hold.id),
            excerpt: hold.note.as_deref(),
            actor: None,
        },
    )
    .await
}

/// The start of the cause of every stuck card about one cause on one issue: a card's cause adds
/// a mark of its own, so the same cause raises a new card after an earlier one was resolved.
fn stuck_prefix(source: Uuid, cause: CannotRunCause) -> String {
    format!("stuck:{}:{}:", IssueId::from_uuid(source), cause.as_str())
}

/// The card for the responsible member of `issue`, which waits on `source`, when `source`
/// cannot run: one open card per cause and member, however many of the member's issues wait
/// on it. A cause that clears with time (the team busy, the run caps, a limit with a known
/// reset) raises nothing.
pub(crate) async fn issue_stuck(
    tenant: &mut Tenant,
    changes: &mut Vec<Change>,
    issue: Uuid,
    member: Uuid,
    source: Uuid,
    cause: &crate::guards::CannotRun,
) -> Result<()> {
    let clears_with_time = match cause.cause {
        CannotRunCause::Busy | CannotRunCause::Capped => true,
        CannotRunCause::AccountLimited => cause.until.is_some(),
        _ => false,
    };
    if clears_with_time {
        return Ok(());
    }
    let prefix = stuck_prefix(source, cause.cause);
    if tenant
        .open_notification_like(member, &prefix)
        .await
        .map_err(internal)?
    {
        return Ok(());
    }
    let key = if tenant
        .member_reads_issue(member, source)
        .await
        .map_err(internal)?
    {
        tenant
            .issue_keys(&[source], &Sight::all())
            .await
            .map_err(internal)?
            .pop()
            .map(|(_, key)| key)
    } else {
        None
    };
    let text = key.as_ref().map(|_| headline(&cause.text));
    raise(
        tenant,
        changes,
        Raise {
            parts: NotificationParts::Stuck {
                issue: key,
                cause: cause.cause,
                text,
            },
            member,
            issue: Some(issue),
            team: None,
            reference: format!("{prefix}{}", Uuid::now_v7().simple()),
            excerpt: None,
            actor: None,
        },
    )
    .await
}

/// Resolves the stuck cards whose cause no issue shows any more.
pub(crate) async fn settle_stuck(tenant: &mut Tenant, changes: &mut Vec<Change>) -> Result<()> {
    for reference in tenant
        .open_references(NotificationKind::Stuck.as_str())
        .await
        .map_err(internal)?
    {
        let mut segments = reference.split(':').skip(1);
        let source = segments.next().and_then(|id| id.parse::<IssueId>().ok());
        let cause = segments.next();
        let (Some(source), Some(cause)) = (source, cause) else {
            continue;
        };
        if !tenant
            .stuck_on(source.uuid(), cause)
            .await
            .map_err(internal)?
        {
            resolve(tenant, changes, &reference, None, None).await?;
        }
    }
    Ok(())
}

/// A budget as its cards name it, with the name of what it covers.
async fn budget_parts(tenant: &mut Tenant, budget: &BudgetRow) -> Result<BudgetParts> {
    let id = budget.scope_id;
    let scope: BudgetScope = budget.scope_type.parse().map_err(internal)?;
    let scope_name = match scope {
        BudgetScope::Organization => None,
        BudgetScope::Project => tenant
            .get_project(id, &Sight::all())
            .await
            .map_err(internal)?
            .map(|project| project.name),
        BudgetScope::Team | BudgetScope::Subtree => tenant
            .get_team(id, &Sight::all())
            .await
            .map_err(internal)?
            .map(|team| team.name),
        BudgetScope::Issue => tenant
            .issue_keys(&[id], &Sight::all())
            .await
            .map_err(internal)?
            .pop()
            .map(|(_, key)| key),
    };
    Ok(BudgetParts {
        id: BudgetId::from_uuid(budget.id),
        scope,
        scope_name,
        metric: budget.metric.parse().map_err(internal)?,
        period: budget.period.parse().map_err(internal)?,
        limit: budget.limit_value,
    })
}

/// An amount with at most two decimals and no trailing zeros.
fn amount(value: f64) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// One card for each member who may raise a budget: owners and admins (section 13.2).
async fn to_managers(
    tenant: &mut Tenant,
    changes: &mut Vec<Change>,
    budget: &BudgetRow,
    parts: NotificationParts,
    reference: String,
    excerpt: &str,
) -> Result<()> {
    let managers: Vec<Uuid> = tenant
        .list_members(false)
        .await
        .map_err(internal)?
        .into_iter()
        .filter(|member| matches!(member.role.as_str(), "owner" | "admin"))
        .map(|member| member.id)
        .collect();
    let issue = (budget.scope_type == "issue").then_some(budget.scope_id);
    for member in managers {
        raise(
            tenant,
            changes,
            Raise {
                parts: parts.clone(),
                member,
                issue,
                team: None,
                reference: reference.clone(),
                excerpt: Some(excerpt),
                actor: None,
            },
        )
        .await?;
    }
    Ok(())
}

/// The cards for a budget that crossed thresholds short of its limit: the highest one, once
/// per budget, period, and threshold.
pub(crate) async fn budget_crossed(
    tenant: &mut Tenant,
    changes: &mut Vec<Change>,
    budget: &BudgetRow,
    period_start: time::OffsetDateTime,
    threshold: i32,
    used: f64,
) -> Result<()> {
    let parts = NotificationParts::BudgetThreshold {
        budget: budget_parts(tenant, budget).await?,
        threshold,
        used,
    };
    to_managers(
        tenant,
        changes,
        budget,
        parts,
        format!(
            "budget:{}:{}:{threshold}",
            BudgetId::from_uuid(budget.id),
            period_start.date()
        ),
        &format!("Used {} of {}.", amount(used), amount(budget.limit_value)),
    )
    .await
}

/// The cards asking to raise a budget that ran out and placed `hold`.
pub(crate) async fn budget_exhausted(
    tenant: &mut Tenant,
    changes: &mut Vec<Change>,
    budget: &BudgetRow,
    hold: Uuid,
) -> Result<()> {
    let parts = NotificationParts::BudgetExhausted {
        budget: budget_parts(tenant, budget).await?,
    };
    let held = if budget.metric == "runs" {
        "No new run starts in what it covers until it is raised or its period ends."
    } else {
        "The runs it covers are stopped, and none starts until it is raised or its period ends."
    };
    to_managers(tenant, changes, budget, parts, hold_reference(hold), held).await
}

pub(crate) fn deliverable_reference(id: Uuid) -> String {
    format!("deliverable:{}", DeliverableId::from_uuid(id))
}

impl Cx {
    pub(crate) async fn notify(&mut self, new: Raise<'_>) -> Result<()> {
        raise(&mut self.tenant, &mut self.changes, new).await
    }

    /// Resolves the open cards one cause raised, settled by the caller: a member or a team.
    pub(crate) async fn resolve_notifications(&mut self, reference: &str) -> Result<()> {
        let (member, team) = match self.principal().team() {
            Some(caller) => (None, Some(caller.team_id.uuid())),
            None => (Some(self.principal().member_id().uuid()), None),
        };
        resolve(&mut self.tenant, &mut self.changes, reference, member, team).await
    }
}

/// Resolves the open cards one cause raised, settled by a member or a team, or by the platform
/// when neither is given.
pub(crate) async fn resolve(
    tenant: &mut Tenant,
    changes: &mut Vec<Change>,
    reference: &str,
    member: Option<Uuid>,
    team: Option<Uuid>,
) -> Result<()> {
    for row in tenant
        .resolve_notifications(reference, member, team)
        .await
        .map_err(internal)?
    {
        changes.push(Notification::change(row, ChangeKind::Updated)?);
    }
    Ok(())
}

/// Moves the open cards that go to an issue's responsible member to `to`, who `by` made
/// responsible: settled for whoever had them, raised for `to`, pushing as `to`'s rules say
/// unless `to` made the change. The issue's stuck cards are settled instead: the next pass
/// raises them for `to` as what `to` may see. Runs in the transaction of the change.
pub(crate) async fn responsible_changed(
    tenant: &mut Tenant,
    changes: &mut Vec<Change>,
    issue: Uuid,
    to: Uuid,
    by: Uuid,
) -> Result<()> {
    let (settled, raised) = tenant
        .move_issue_notifications(
            issue,
            to,
            by,
            &kind_names(&NotificationKind::RESPONSIBLE),
            &kind_names(&NotificationKind::DEFAULT_PUSH),
        )
        .await
        .map_err(internal)?;
    for row in settled {
        changes.push(Notification::change(row, ChangeKind::Updated)?);
    }
    for row in raised {
        changes.push(Notification::change(row, ChangeKind::Created)?);
    }
    for row in tenant
        .resolve_issue_notifications(issue, &kind_names(&[NotificationKind::Stuck]))
        .await
        .map_err(internal)?
    {
        changes.push(Notification::change(row, ChangeKind::Updated)?);
    }
    Ok(())
}

/// Resolves the open run cards of an issue: a run of it started or ended since.
pub(crate) async fn resolve_runs(
    tenant: &mut Tenant,
    changes: &mut Vec<Change>,
    issue: Uuid,
) -> Result<()> {
    let kinds = kind_names(&[
        NotificationKind::RunFailed,
        NotificationKind::RunNeedsYou,
        NotificationKind::AssignmentRefused,
    ]);
    for row in tenant
        .resolve_issue_notifications(issue, &kinds)
        .await
        .map_err(internal)?
    {
        changes.push(Notification::change(row, ChangeKind::Updated)?);
    }
    Ok(())
}

/// How the instance pushes.
#[derive(Debug, Clone)]
pub struct PushSettings {
    /// The contact a push service may reach the instance's operator at: a mailto: or https:
    /// URL, such as the instance's public address.
    pub subject: String,
    /// How long a push service has to answer one push.
    pub timeout: Duration,
    /// Register and push to endpoints at loopback, private, link-local, and reserved
    /// addresses. Off on every instance; a test with a local push service turns it on.
    pub allow_private: bool,
}

impl Default for PushSettings {
    fn default() -> Self {
        Self {
            subject: "mailto:admin@localhost".to_owned(),
            timeout: Duration::from_secs(10),
            allow_private: false,
        }
    }
}

/// The instance secret that holds the VAPID private key, as PKCS#8.
const VAPID_KEY: &str = "vapid.private_key";
/// Notifications one organization's pass takes to push.
const BATCH: i64 = 100;
/// Pushes in flight at once on this replica.
const IN_FLIGHT: usize = 32;

/// The instance's web push: its VAPID key, generated on first use and kept as an instance
/// secret, and the deliveries.
#[derive(Clone)]
pub struct PushService {
    inner: Arc<PushInner>,
}

struct PushInner {
    db: Db,
    keys: Keyring,
    settings: PushSettings,
    sender: OnceCell<Arc<WebPush>>,
    in_flight: Arc<Semaphore>,
}

/// What the service worker reads (apps/web/src/push.ts): the kind, the issue's key, the
/// title, and the path to open. The detail is fetched after the tap.
#[derive(Debug, Serialize)]
struct Payload<'a> {
    kind: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    issue: Option<&'a str>,
    title: &'a str,
    url: String,
}

impl PushService {
    pub(crate) fn new(db: Db, keys: Keyring, settings: PushSettings) -> Self {
        Self {
            inner: Arc::new(PushInner {
                db,
                keys,
                settings,
                sender: OnceCell::new(),
                in_flight: Arc::new(Semaphore::new(IN_FLIGHT)),
            }),
        }
    }

    /// Whether endpoints at private and reserved addresses may be registered and pushed to.
    pub(crate) fn allows_private(&self) -> bool {
        self.inner.settings.allow_private
    }

    /// The VAPID public key, base64url, that browsers subscribe with.
    pub async fn public_key(&self) -> Result<String> {
        Ok(self.sender().await?.vapid().public_key_base64())
    }

    async fn sender(&self) -> Result<Arc<WebPush>> {
        self.inner
            .sender
            .get_or_try_init(|| async {
                let vapid = VapidKey::from_pkcs8(&self.vapid_key().await?).map_err(internal)?;
                let sender = WebPush::new(
                    vapid,
                    self.inner.settings.subject.clone(),
                    self.inner.settings.timeout,
                    self.inner.settings.allow_private,
                )
                .map_err(internal)?;
                Ok(Arc::new(sender))
            })
            .await
            .cloned()
    }

    /// The VAPID private key: the stored one, or a new one stored first. Replicas that race to
    /// create it all use the one stored first.
    async fn vapid_key(&self) -> Result<zeroize::Zeroizing<Vec<u8>>> {
        let system = self.inner.db.system();
        if system
            .instance_secret(VAPID_KEY)
            .await
            .map_err(internal)?
            .is_none()
        {
            let key = VapidKey::generate().map_err(internal)?;
            let sealed = self
                .inner
                .keys
                .seal_instance(VAPID_KEY, &key)
                .map_err(internal)?;
            if system
                .insert_instance_secret(VAPID_KEY, &sealed)
                .await
                .map_err(internal)?
            {
                tracing::info!("generated the instance's VAPID key for web push");
            }
        }
        let sealed = system
            .instance_secret(VAPID_KEY)
            .await
            .map_err(internal)?
            .ok_or_else(|| internal("the VAPID key was stored and is gone"))?;
        self.inner
            .keys
            .open_instance(VAPID_KEY, &sealed)
            .map_err(internal)
    }

    /// Takes the organization's notifications that wait to be pushed and sends them on a task
    /// of their own, so the orchestrator's pass never waits on a push service.
    pub(crate) async fn deliver(&self, org: Uuid) -> Result<()> {
        let mut tenant = self.inner.db.begin_tenant(org).await.map_err(internal)?;
        let deliveries = tenant
            .claim_push_deliveries(BATCH)
            .await
            .map_err(internal)?;
        tenant.commit().await.map_err(internal)?;
        if deliveries.is_empty() {
            return Ok(());
        }
        let sender = self.sender().await?;
        let service = self.clone();
        tokio::spawn(async move { service.send_all(org, sender, deliveries).await });
        Ok(())
    }

    async fn send_all(&self, org: Uuid, sender: Arc<WebPush>, deliveries: Vec<PushDeliveryRow>) {
        let mut sends = tokio::task::JoinSet::new();
        for delivery in deliveries {
            let sender = sender.clone();
            let in_flight = self.inner.in_flight.clone();
            sends.spawn(async move {
                let _permit = in_flight.acquire_owned().await;
                let payload = delivery
                    .kind
                    .parse::<NotificationKind>()
                    .map(|kind| Payload {
                        kind: &delivery.kind,
                        issue: delivery.issue_key.as_deref(),
                        title: &delivery.title,
                        url: kind.url(delivery.issue_key.as_deref()),
                    })
                    .and_then(|payload| serde_json::to_vec(&payload).map_err(internal));
                let outcome = match payload {
                    Ok(payload) => {
                        sender
                            .send(
                                Subscription {
                                    endpoint: &delivery.endpoint,
                                    p256dh: &delivery.p256dh,
                                    auth: &delivery.auth,
                                },
                                &payload,
                                if delivery.action_required {
                                    Urgency::High
                                } else {
                                    Urgency::Normal
                                },
                            )
                            .await
                    }
                    Err(error) => PushOutcome::Failed(error.to_string()),
                };
                (delivery.subscription_id, outcome)
            });
        }
        let mut results = Vec::new();
        while let Some(joined) = sends.join_next().await {
            match joined {
                Ok((subscription, PushOutcome::Delivered)) => {
                    results.push((subscription, PushResult::Delivered));
                }
                Ok((subscription, PushOutcome::Gone)) => {
                    tracing::info!(%subscription, "a push service no longer knows a subscription; deleting it");
                    results.push((subscription, PushResult::Gone));
                }
                Ok((subscription, PushOutcome::Failed(reason))) => {
                    tracing::warn!(%subscription, %reason, "a push failed");
                    results.push((subscription, PushResult::Failed));
                }
                Err(error) => tracing::warn!(%error, "a push task failed"),
            }
        }
        if let Err(error) = self.record(org, &results).await {
            tracing::warn!(%error, "cannot record what the push services answered");
        }
    }

    async fn record(&self, org: Uuid, results: &[(Uuid, PushResult)]) -> Result<()> {
        let mut tenant = self.inner.db.begin_tenant(org).await.map_err(internal)?;
        let recorded: std::result::Result<(), gremlet_db::Error> = async {
            for (subscription, result) in results {
                tenant.record_push_result(*subscription, *result).await?;
            }
            Ok(())
        }
        .await;
        match recorded {
            Ok(()) => tenant.commit().await.map_err(internal),
            Err(error) => {
                let _ = tenant.rollback().await;
                Err(internal(error))
            }
        }
    }
}
