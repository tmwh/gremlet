//! Notification operations (NTF-1 to NTF-3, WP-29; architecture sections 8.16 and 12.3): a
//! member's inbox, its read state, the member's push rules, and the browsers and devices the
//! member receives web push on. Every operation acts on the caller's own rows only.

use base64::Engine as _;
use base64::engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD};
use gremlet_core::address::forbidden;
use gremlet_core::id::{MemberId, NotificationId, PushSubscriptionId};
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::{NewPushSubscription, NotificationFilter, PushSubscriptionRow};
use gremlet_integrations::webpush::{AUTH_SECRET_LEN, PUBLIC_KEY_LEN};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::worker::MEMBERS_ONLY;
use crate::notifications::{Notification, NotificationKind, kind_names};
use crate::operation::{
    Audience, Capability, Change, ChangeKind, Cx, Decision, Effect, HttpBinding, Operation,
    OperationDef,
};
use crate::platform::internal;

fn member(cx: &Cx) -> MemberId {
    cx.principal().member_id()
}

/// Reports the notifications whose read state changed, and the member's new counts, which a
/// change of read state always reports, so every client's badge follows.
async fn report(cx: &mut Cx, rows: Vec<gremlet_db::NotificationRow>) -> Result<Vec<Notification>> {
    let mut items = Vec::with_capacity(rows.len());
    for row in rows {
        cx.changed(Notification::change(row.clone(), ChangeKind::Updated)?);
        items.push(Notification::from_row(row)?);
    }
    let member = member(cx);
    let count = counts(cx).await?;
    cx.changed(Change::new(
        "notification_count",
        member.uuid(),
        ChangeKind::Updated,
        "Unread notifications",
        &count,
        Audience::member(member),
    )?);
    Ok(items)
}

async fn counts(cx: &mut Cx) -> Result<NotificationCount> {
    let member = member(cx).uuid();
    let counts = cx
        .tenant()
        .notification_counts(member)
        .await
        .map_err(internal)?;
    Ok(NotificationCount {
        unread: counts.unread,
        action_required: counts.action_required,
        updates_unread: counts.updates_unread,
    })
}

/// Which notifications to list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NotificationListFilter {
    /// Every notification.
    #[default]
    All,
    /// Those not read yet.
    Unread,
    /// Those that ask you to act and are not resolved yet, read or not.
    ActionRequired,
    /// Every one action_required leaves out: those that ask nothing, and settled ones.
    Updates,
}

/// Which of your notifications to list.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotificationListInput {
    /// all (the default), unread, action_required, or updates.
    pub filter: Option<NotificationListFilter>,
    /// How many to return, 1 to 100. Defaults to 50.
    #[schemars(range(min = 1, max = 100))]
    pub limit: Option<u32>,
    /// The `next_cursor` of the previous page.
    pub cursor: Option<String>,
}

/// One page of your notifications, newest first.
#[derive(Debug, Serialize, JsonSchema)]
pub struct NotificationPage {
    /// The notifications on this page.
    pub items: Vec<Notification>,
    /// Pass as `cursor` to get the next page. Null on the last page.
    pub next_cursor: Option<String>,
}

pub struct NotificationList;

impl Operation for NotificationList {
    type Input = NotificationListInput;
    type Output = NotificationPage;

    const DEF: OperationDef = OperationDef {
        name: "notification.list",
        summary: "List your notifications",
        description: "Lists your inbox, newest first: the asks and approvals you may answer, \
            deliverables waiting for your review and reviews of yours, mentions of you, failed \
            runs and runs that need you on issues you are responsible for, runs a worker \
            refused to start, issues the orchestrator held, and, for owners and admins, budgets \
            that crossed a threshold or ran out. Each says whether it asks you to act, when you read it, and when \
            its cause was settled and by whom, the thing it is about, the team that raised it, and its \
            title's parts for a client to word. Filter by unread, action_required, or updates \
            (what asks nothing or is settled); pages with next_cursor. \
            Read state is kept on the server, so every client shows the same.",
        http: HttpBinding::get("/v1/notifications"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: MEMBERS_ONLY,
        example: r#"{"filter": "unread", "limit": 20}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let limit = input.limit.unwrap_or(50);
        if !(1..=100).contains(&limit) {
            return Err(Error::invalid_input("limit is 1 to 100"));
        }
        let before = input
            .cursor
            .as_deref()
            .map(|cursor| {
                URL_SAFE_NO_PAD
                    .decode(cursor)
                    .ok()
                    .and_then(|bytes| String::from_utf8(bytes).ok())
                    .and_then(|text| text.parse::<NotificationId>().ok())
                    .ok_or_else(|| Error::invalid_input("cursor is not one this API returned"))
            })
            .transpose()?;
        let filter = match input.filter.unwrap_or_default() {
            NotificationListFilter::All => NotificationFilter::All,
            NotificationListFilter::Unread => NotificationFilter::Unread,
            NotificationListFilter::ActionRequired => NotificationFilter::ActionRequired,
            NotificationListFilter::Updates => NotificationFilter::Updates,
        };
        let member = member(cx).uuid();
        let mut rows = cx
            .tenant()
            .notifications(
                member,
                filter,
                before.map(NotificationId::uuid),
                i64::from(limit) + 1,
            )
            .await
            .map_err(internal)?;
        let more = rows.len() > limit as usize;
        rows.truncate(limit as usize);
        let next_cursor = rows
            .last()
            .filter(|_| more)
            .map(|row| URL_SAFE_NO_PAD.encode(NotificationId::from_uuid(row.id).to_string()));
        Ok(NotificationPage {
            items: rows
                .into_iter()
                .map(Notification::from_row)
                .collect::<Result<_>>()?,
            next_cursor,
        })
    }
}

/// No input: your counts.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotificationCountInput {}

/// The counts behind the badge.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct NotificationCount {
    /// Your unread notifications: the badge every client shows.
    pub unread: i64,
    /// Your notifications that ask you to act and are not resolved, read or not.
    pub action_required: i64,
    /// Your unread notifications among those that ask nothing or are settled: the updates
    /// filter's unread ones.
    pub updates_unread: i64,
}

pub struct NotificationCountGet;

impl Operation for NotificationCountGet {
    type Input = NotificationCountInput;
    type Output = NotificationCount;

    const DEF: OperationDef = OperationDef {
        name: "notification.count",
        summary: "Count your unread notifications",
        description: "Counts your unread notifications, the ones that ask you to act and are not \
            resolved yet, and the unread ones among those that ask nothing or are settled.",
        http: HttpBinding::get("/v1/notifications/count"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: MEMBERS_ONLY,
        example: "{}",
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, _: Self::Input) -> Result<Self::Output> {
        counts(cx).await
    }
}

/// The notifications to mark.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotificationMarkReadInput {
    /// Your notifications, 1 to 100.
    #[schemars(length(min = 1, max = 100))]
    pub ids: Vec<NotificationId>,
    /// true (the default) marks them read, false marks them unread.
    pub read: Option<bool>,
}

/// The notifications whose read state changed.
#[derive(Debug, Serialize, JsonSchema)]
pub struct NotificationMarked {
    /// Each with its new read state. One already in that state is left out.
    pub items: Vec<Notification>,
}

pub struct NotificationMarkRead;

impl Operation for NotificationMarkRead {
    type Input = NotificationMarkReadInput;
    type Output = NotificationMarked;

    const DEF: OperationDef = OperationDef {
        name: "notification.mark_read",
        summary: "Mark notifications read or unread",
        description: "Marks some of your notifications read, or unread with read set to false. \
            Marking a card read does not settle what it asks: it stays in action_required until \
            its cause is settled.",
        http: HttpBinding::post("/v1/notifications/read"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"ids": ["ntf_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"]}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        if !(1..=100).contains(&input.ids.len()) {
            return Err(Error::invalid_input("ids holds 1 to 100 notifications"));
        }
        let ids: Vec<Uuid> = input.ids.iter().map(|id| id.uuid()).collect();
        let member = member(cx).uuid();
        let rows = cx
            .tenant()
            .mark_notifications_read(member, &ids, input.read.unwrap_or(true))
            .await
            .map_err(internal)?;
        Ok(NotificationMarked {
            items: report(cx, rows).await?,
        })
    }
}

/// Which notifications to mark read.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotificationMarkAllReadInput {
    /// Only those raised at or before this time, such as when the list was shown, so that one
    /// arriving meanwhile stays unread. Leave out for every one.
    pub before: Option<Timestamp>,
}

/// How many were marked.
#[derive(Debug, Serialize, JsonSchema)]
pub struct NotificationsMarkedRead {
    /// How many notifications were unread and are read now.
    pub updated: usize,
}

pub struct NotificationMarkAllRead;

impl Operation for NotificationMarkAllRead {
    type Input = NotificationMarkAllReadInput;
    type Output = NotificationsMarkedRead;

    const DEF: OperationDef = OperationDef {
        name: "notification.mark_all_read",
        summary: "Mark all your notifications read",
        description: "Marks all your unread notifications read, or those raised at or before \
            `before`. What they ask stays in action_required until it is settled.",
        http: HttpBinding::post("/v1/notifications/read-all"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"before": "2026-12-01T12:00:00Z"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let member = member(cx).uuid();
        let rows = cx
            .tenant()
            .mark_all_notifications_read(member, None, input.before.map(|before| before.0))
            .await
            .map_err(internal)?;
        Ok(NotificationsMarkedRead {
            updated: report(cx, rows).await?.len(),
        })
    }
}

/// Your push rules.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct NotificationRules {
    /// The kinds that push to your browsers and devices. Every kind is in your inbox either way.
    pub push_kinds: Vec<NotificationKind>,
    /// Whether these are the defaults, not rules you set.
    pub default: bool,
    /// The kinds that push by default: what asks you to act.
    pub defaults: Vec<NotificationKind>,
}

async fn rules(cx: &mut Cx) -> Result<NotificationRules> {
    let member = member(cx).uuid();
    let set = cx.tenant().push_kinds(member).await.map_err(internal)?;
    let push_kinds = match &set {
        Some(kinds) => kinds
            .iter()
            .map(|kind| kind.parse())
            .collect::<Result<Vec<NotificationKind>>>()?,
        None => NotificationKind::DEFAULT_PUSH.to_vec(),
    };
    Ok(NotificationRules {
        push_kinds,
        default: set.is_none(),
        defaults: NotificationKind::DEFAULT_PUSH.to_vec(),
    })
}

/// No input: your push rules.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotificationRulesGetInput {}

pub struct NotificationRulesGet;

impl Operation for NotificationRulesGet {
    type Input = NotificationRulesGetInput;
    type Output = NotificationRules;

    const DEF: OperationDef = OperationDef {
        name: "notification_rules.get",
        summary: "Get your push rules",
        description: "Returns the kinds of notification that push to your browsers and devices. \
            Until you set them, they are the defaults: what asks you to act.",
        http: HttpBinding::get("/v1/notification-rules"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: MEMBERS_ONLY,
        example: "{}",
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, _: Self::Input) -> Result<Self::Output> {
        rules(cx).await
    }
}

/// Your new push rules.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotificationRulesUpdateInput {
    /// The kinds that push; an empty list pushes nothing. Null goes back to the defaults.
    pub push_kinds: Option<Vec<NotificationKind>>,
}

pub struct NotificationRulesUpdate;

impl Operation for NotificationRulesUpdate {
    type Input = NotificationRulesUpdateInput;
    type Output = NotificationRules;

    const DEF: OperationDef = OperationDef {
        name: "notification_rules.update",
        summary: "Set your push rules",
        description: "Sets the kinds of notification that push to your browsers and devices, or \
            goes back to the defaults with null. Your inbox keeps every kind either way. Applies \
            to notifications raised from now on.",
        http: HttpBinding::post("/v1/notification-rules"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"push_kinds": ["ask", "approval", "run_failed", "mention"]}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let member = member(cx);
        let kinds = input.push_kinds.map(|mut kinds| {
            kinds.sort_by_key(|kind| NotificationKind::ALL.iter().position(|all| all == kind));
            kinds.dedup();
            kind_names(&kinds)
        });
        cx.tenant()
            .set_push_kinds(member.uuid(), kinds.as_deref())
            .await
            .map_err(internal)?;
        let rules = rules(cx).await?;
        cx.changed(Change::new(
            "notification_rules",
            member.uuid(),
            ChangeKind::Updated,
            "Push rules",
            &rules,
            Audience::member(member),
        )?);
        Ok(rules)
    }
}

/// No input.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PushPublicKeyInput {}

/// The instance's VAPID public key.
#[derive(Debug, Serialize, JsonSchema)]
pub struct PushPublicKey {
    /// The uncompressed P-256 public key, base64url without padding: the
    /// `applicationServerKey` a browser subscribes with.
    pub public_key: String,
}

pub struct PushPublicKeyGet;

impl Operation for PushPublicKeyGet {
    type Input = PushPublicKeyInput;
    type Output = PushPublicKey;

    const DEF: OperationDef = OperationDef {
        name: "push.public_key",
        summary: "Get the instance's web push key",
        description: "Returns the instance's VAPID public key, which a browser passes as \
            applicationServerKey when it subscribes to web push. The instance generates its key \
            pair on first use and keeps the private key as an instance secret; pushes go \
            straight from the instance to the browser's push service, with no relay.",
        http: HttpBinding::get("/v1/push/public-key"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: MEMBERS_ONLY,
        example: "{}",
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, _: Self::Input) -> Result<Self::Output> {
        Ok(PushPublicKey {
            public_key: cx.push.public_key().await?,
        })
    }
}

/// A browser or device you receive web push on. Its endpoint and keys are never returned.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PushSubscription {
    /// The subscription's identifier.
    pub id: PushSubscriptionId,
    /// The label it was registered with, such as "Phone".
    pub device: Option<String>,
    /// When it was registered.
    pub created_at: Timestamp,
    /// When a push last reached its push service.
    pub last_success_at: Option<Timestamp>,
    /// Pushes that failed since the last one that reached it. It backs off while they last.
    pub failed_count: i32,
}

impl PushSubscription {
    fn from_row(row: PushSubscriptionRow) -> Self {
        Self {
            id: PushSubscriptionId::from_uuid(row.id),
            device: row.device,
            created_at: row.created_at.into(),
            last_success_at: row.last_success_at.map(Into::into),
            failed_count: row.failed_count,
        }
    }

    fn changed(&self, cx: &mut Cx, member: MemberId, kind: ChangeKind) -> Result<()> {
        let label = self
            .device
            .clone()
            .unwrap_or_else(|| "Push subscription".to_owned());
        let change = Change::new(
            "push_subscription",
            self.id.uuid(),
            kind,
            label,
            self,
            Audience::member(member),
        )?;
        cx.changed(change);
        Ok(())
    }
}

/// The browser's subscription keys, as `PushSubscription.toJSON()` gives them.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PushSubscriptionKeys {
    /// The browser's P-256 public key, base64url.
    pub p256dh: String,
    /// The browser's authentication secret, base64url.
    pub auth: String,
}

/// The subscription to register.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PushSubscriptionCreateInput {
    /// The push service's URL for this browser, https.
    pub endpoint: String,
    /// The keys pushes are encrypted to.
    pub keys: PushSubscriptionKeys,
    /// A label to tell your devices apart, such as "Phone", at most 100 characters.
    pub device: Option<String>,
    /// What the browser's `toJSON()` also carries; ignored.
    #[serde(rename = "expirationTime")]
    #[schemars(skip)]
    pub expiration_time: Option<serde_json::Value>,
}

fn base64url(name: &str, text: &str, len: usize) -> Result<Vec<u8>> {
    let text = text.trim();
    URL_SAFE_NO_PAD
        .decode(text.trim_end_matches('='))
        .or_else(|_| URL_SAFE.decode(text))
        .ok()
        .filter(|bytes| bytes.len() == len)
        .ok_or_else(|| Error::invalid_input(format!("keys.{name} is not {len} bytes in base64url")))
}

pub struct PushSubscriptionCreate;

/// The browsers and devices one member may register.
const MAX_SUBSCRIPTIONS: usize = 30;

/// Refuses an endpoint at an address the instance does not reach: an address written in the URL,
/// or one its name resolves to now. A name that does not resolve now is accepted, since every
/// push resolves it again and connects only where the address rules allow.
async fn reachable(endpoint: &url::Url) -> Result<()> {
    let refuse = |kind: &str| {
        Error::invalid_input(format!(
            "endpoint is {kind}; register the push service's own https URL"
        ))
    };
    let host = match endpoint.host() {
        Some(url::Host::Ipv4(ip)) => {
            return forbidden(ip.into()).map_or(Ok(()), |kind| Err(refuse(kind)));
        }
        Some(url::Host::Ipv6(ip)) => {
            return forbidden(ip.into()).map_or(Ok(()), |kind| Err(refuse(kind)));
        }
        Some(url::Host::Domain(host)) => host.to_owned(),
        None => return Ok(()),
    };
    let port = endpoint.port_or_known_default().unwrap_or(443);
    let lookup = tokio::net::lookup_host((host.as_str(), port));
    if let Ok(Ok(addrs)) = tokio::time::timeout(LOOKUP_TIMEOUT, lookup).await {
        for addr in addrs {
            if let Some(kind) = forbidden(addr.ip()) {
                return Err(refuse(&format!("a name for {kind}")));
            }
        }
    }
    Ok(())
}

/// How long registering waits for the endpoint's name to resolve.
const LOOKUP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);

impl Operation for PushSubscriptionCreate {
    type Input = PushSubscriptionCreateInput;
    type Output = PushSubscription;

    const DEF: OperationDef = OperationDef {
        name: "push_subscription.create",
        summary: "Register a browser for web push",
        description: "Registers a browser or device of yours for web push: post what the \
            browser's PushSubscription.toJSON() gives, after subscribing with the key from \
            push.public_key. Registering an endpoint again keeps the subscription, takes the new \
            keys and label, and clears its failures; an endpoint another member registered is \
            removed from their devices and becomes yours. An endpoint at a loopback, private, \
            link-local, or reserved address is refused, and a member registers at most 30. \
            Which notifications push is set by your push rules.",
        http: HttpBinding::post("/v1/push-subscriptions").created(),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"endpoint": "https://push.example.net/push/JzLQ3raZJfFBR0aqvOMsLrt54w4rJUsV", "keys": {"p256dh": "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4", "auth": "BTBZMqHH6r4Tts7J_aSIgg"}, "device": "Phone"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let endpoint = input.endpoint.trim();
        let parsed =
            url::Url::parse(endpoint).map_err(|_| Error::invalid_input("endpoint is not a URL"))?;
        if parsed.scheme() != "https" || parsed.host().is_none() || endpoint.len() > 2048 {
            return Err(Error::invalid_input(
                "endpoint is the push service's https URL, at most 2048 characters",
            ));
        }
        let p256dh = base64url("p256dh", &input.keys.p256dh, PUBLIC_KEY_LEN)?;
        if p256dh.first() != Some(&4) {
            return Err(Error::invalid_input(
                "keys.p256dh is not an uncompressed P-256 public key",
            ));
        }
        let auth = base64url("auth", &input.keys.auth, AUTH_SECRET_LEN)?;
        let device = input
            .device
            .as_deref()
            .map(str::trim)
            .filter(|device| !device.is_empty());
        if device.is_some_and(|device| device.chars().count() > 100) {
            return Err(Error::invalid_input("device is at most 100 characters"));
        }
        if !cx.push.allows_private() {
            reachable(&parsed).await?;
        }
        let member = member(cx);
        cx.tenant()
            .lock_member_subscriptions(member.uuid())
            .await
            .map_err(internal)?;
        let registered = cx
            .tenant()
            .push_subscription_at(endpoint)
            .await
            .map_err(internal)?;
        match registered {
            Some(row) if row.member_id == member.uuid() => {}
            registered => {
                if let Some(row) = registered {
                    let before = MemberId::from_uuid(row.member_id);
                    if let Some(row) = cx
                        .tenant()
                        .delete_push_subscription(row.member_id, row.id)
                        .await
                        .map_err(internal)?
                    {
                        PushSubscription::from_row(row).changed(cx, before, ChangeKind::Deleted)?;
                    }
                }
                let held = cx
                    .tenant()
                    .push_subscriptions(member.uuid())
                    .await
                    .map_err(internal)?
                    .len();
                if held >= MAX_SUBSCRIPTIONS {
                    return Err(Error::conflict(format!(
                        "you have {MAX_SUBSCRIPTIONS} browsers and devices registered for push; \
                         remove one with push_subscription.delete first"
                    )));
                }
            }
        }
        let row = cx
            .tenant()
            .upsert_push_subscription(&NewPushSubscription {
                id: Uuid::now_v7(),
                member_id: member.uuid(),
                endpoint,
                p256dh: &p256dh,
                auth: &auth,
                device,
            })
            .await
            .map_err(internal)?;
        let subscription = PushSubscription::from_row(row);
        subscription.changed(cx, member, ChangeKind::Created)?;
        Ok(subscription)
    }
}

/// No input: your subscriptions.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PushSubscriptionListInput {}

/// Your subscriptions, oldest first.
#[derive(Debug, Serialize, JsonSchema)]
pub struct PushSubscriptionListing {
    /// The browsers and devices you receive web push on.
    pub items: Vec<PushSubscription>,
}

pub struct PushSubscriptionList;

impl Operation for PushSubscriptionList {
    type Input = PushSubscriptionListInput;
    type Output = PushSubscriptionListing;

    const DEF: OperationDef = OperationDef {
        name: "push_subscription.list",
        summary: "List your web push subscriptions",
        description: "Lists the browsers and devices you receive web push on, with when a push \
            last reached each and how many failed since. Their endpoints and keys are never \
            returned.",
        http: HttpBinding::get("/v1/push-subscriptions"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: MEMBERS_ONLY,
        example: "{}",
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, _: Self::Input) -> Result<Self::Output> {
        let member = member(cx).uuid();
        let rows = cx
            .tenant()
            .push_subscriptions(member)
            .await
            .map_err(internal)?;
        Ok(PushSubscriptionListing {
            items: rows.into_iter().map(PushSubscription::from_row).collect(),
        })
    }
}

/// The subscription to remove.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PushSubscriptionDeleteInput {
    /// One of your subscriptions.
    pub id: PushSubscriptionId,
}

pub struct PushSubscriptionDelete;

impl Operation for PushSubscriptionDelete {
    type Input = PushSubscriptionDeleteInput;
    type Output = PushSubscription;

    const DEF: OperationDef = OperationDef {
        name: "push_subscription.delete",
        summary: "Remove a web push subscription",
        description: "Stops web push to one of your browsers or devices, such as when you sign \
            out on it. Returns what was removed.",
        http: HttpBinding::post("/v1/push-subscriptions/delete"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: MEMBERS_ONLY,
        example: r#"{"id": "psub_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let member = member(cx);
        let row = cx
            .tenant()
            .delete_push_subscription(member.uuid(), input.id.uuid())
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::not_found("you have no such push subscription"))?;
        let subscription = PushSubscription::from_row(row);
        subscription.changed(cx, member, ChangeKind::Deleted)?;
        Ok(subscription)
    }
}
