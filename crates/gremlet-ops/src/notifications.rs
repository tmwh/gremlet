//! Notifications (NTF-1 to NTF-3, WP-29; architecture sections 8.16 and 12.3): the rows of a
//! member's inbox, raised in the transaction of their cause and resolved in the transaction that
//! settles it, and the web push the orchestrator sends for them afterwards. Pushing never runs in
//! the cause's transaction: a push service that fails or hangs cannot fail, slow, or roll back
//! what raised the notification.

use std::sync::Arc;
use std::time::Duration;

use gremlet_core::id::{ApprovalId, AskId, DeliverableId, IssueId, MemberId, NotificationId};
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::{
    ApprovalRow, AskRow, Db, NewNotification, NotificationRow, PushDeliveryRow, PushResult, Tenant,
};
use gremlet_integrations::webpush::{PushOutcome, Subscription, Urgency, VapidKey, WebPush};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio::sync::{OnceCell, Semaphore};
use uuid::Uuid;

use crate::keys::Keyring;
use crate::operation::{Change, ChangeKind, Cx};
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
    /// A run on the member's issue ended needing a person.
    RunNeedsYou,
    /// A worker refused to start a run on the member's issue.
    AssignmentRefused,
}

impl NotificationKind {
    pub const ALL: [Self; 8] = [
        Self::Ask,
        Self::Approval,
        Self::ReviewRequested,
        Self::ReviewDecided,
        Self::Mention,
        Self::RunFailed,
        Self::RunNeedsYou,
        Self::AssignmentRefused,
    ];

    /// What pushes for a member who has not set push rules: what asks the member to act.
    pub const DEFAULT_PUSH: [Self; 6] = [
        Self::Ask,
        Self::Approval,
        Self::ReviewRequested,
        Self::RunFailed,
        Self::RunNeedsYou,
        Self::AssignmentRefused,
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
        }
    }

    /// Whether it asks the member to act, and stays open until the cause is settled.
    pub fn action_required(self) -> bool {
        !matches!(self, Self::ReviewDecided | Self::Mention)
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

/// One card in a member's inbox.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Notification {
    /// The notification's identifier.
    pub id: NotificationId,
    /// What it is about.
    pub kind: NotificationKind,
    /// The issue it is about.
    pub issue: Option<NotificationIssue>,
    /// What happened and what to do, in one line.
    pub title: String,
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
        Ok(Self {
            id: NotificationId::from_uuid(row.id),
            kind: row.kind.parse()?,
            url: issue_url(issue.as_ref().map(|issue| issue.key.as_str())),
            issue,
            title: row.title,
            excerpt: row.excerpt,
            action_required: row.action_required,
            created_at: row.created_at.into(),
            read_at: row.read_at.map(Into::into),
            resolved_at: row.resolved_at.map(Into::into),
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
        )?
        .for_member(member))
    }
}

fn issue_url(key: Option<&str>) -> String {
    match key {
        Some(key) => format!("/issues?issue={key}"),
        None => "/inbox".to_owned(),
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

/// A notification to raise.
pub(crate) struct Raise<'a> {
    pub kind: NotificationKind,
    pub member: Uuid,
    pub issue: Uuid,
    /// The cause, such as `ask:<id>`.
    pub reference: String,
    pub title: String,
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
    let title = clip(&new.title, TITLE_MAX_CHARS);
    let excerpt = new
        .excerpt
        .map(|excerpt| clip(excerpt, EXCERPT_MAX_CHARS))
        .filter(|excerpt| !excerpt.is_empty());
    let defaults = kind_names(&NotificationKind::DEFAULT_PUSH);
    let row = tenant
        .insert_notification(&NewNotification {
            id: Uuid::now_v7(),
            member_id: new.member,
            kind: new.kind.as_str(),
            issue_id: Some(new.issue),
            reference: &new.reference,
            title: &title,
            excerpt: excerpt.as_deref(),
            action_required: new.kind.action_required(),
            push_defaults: &defaults,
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
    let action = match row.kind.as_str() {
        "secret" => "Provide a secret",
        "manual_step" => "Do a step",
        _ => "Answer",
    };
    raise(
        tenant,
        changes,
        Raise {
            kind: NotificationKind::Ask,
            member: row.responsible_member_id,
            issue: row.issue_id,
            reference: ask_reference(row.id),
            title: format!("{action}: {}", headline(&row.prompt)),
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
            kind: NotificationKind::Approval,
            member: row.responsible_member_id,
            issue: row.issue_id,
            reference: approval_reference(row.id),
            title: format!("Approve or deny: {}", headline(&row.summary)),
            excerpt: Some(&row.summary),
            actor: None,
        },
    )
    .await
}

pub(crate) fn approval_reference(id: Uuid) -> String {
    format!("approval:{}", ApprovalId::from_uuid(id))
}

pub(crate) fn deliverable_reference(id: Uuid) -> String {
    format!("deliverable:{}", DeliverableId::from_uuid(id))
}

impl Cx {
    pub(crate) async fn notify(&mut self, new: Raise<'_>) -> Result<()> {
        raise(&mut self.tenant, &mut self.changes, new).await
    }

    pub(crate) async fn resolve_notifications(&mut self, reference: &str) -> Result<()> {
        resolve(&mut self.tenant, &mut self.changes, reference).await
    }
}

/// Resolves the open cards one cause raised.
pub(crate) async fn resolve(
    tenant: &mut Tenant,
    changes: &mut Vec<Change>,
    reference: &str,
) -> Result<()> {
    for row in tenant
        .resolve_notifications(reference)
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
                let payload = Payload {
                    kind: &delivery.kind,
                    issue: delivery.issue_key.as_deref(),
                    title: &delivery.title,
                    url: issue_url(delivery.issue_key.as_deref()),
                };
                let outcome = match serde_json::to_vec(&payload) {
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
        for (subscription, result) in results {
            tenant
                .record_push_result(*subscription, *result)
                .await
                .map_err(internal)?;
        }
        tenant.commit().await.map_err(internal)
    }
}
