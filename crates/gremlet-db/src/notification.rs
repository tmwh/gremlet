//! Notifications and push subscriptions (NTF-1 to NTF-3, WP-29; architecture sections 8.16 and
//! 12.3): a member's inbox rows with their read and resolved state, the browsers and devices the
//! member receives web push on, and the member's push rules.

use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Error, InstanceSecretRow, System, Tenant};

/// One notification, with the key and title of its issue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationRow {
    pub id: Uuid,
    pub member_id: Uuid,
    pub kind: String,
    pub issue_id: Option<Uuid>,
    pub issue_key: Option<String>,
    pub issue_title: Option<String>,
    pub reference: String,
    pub title: String,
    pub excerpt: Option<String>,
    pub action_required: bool,
    pub created_at: OffsetDateTime,
    pub read_at: Option<OffsetDateTime>,
    pub resolved_at: Option<OffsetDateTime>,
}

/// A notification to raise.
#[derive(Debug, Clone)]
pub struct NewNotification<'a> {
    pub id: Uuid,
    pub member_id: Uuid,
    pub kind: &'a str,
    pub issue_id: Option<Uuid>,
    /// The cause, such as `ask:<id>`: one row per cause and member.
    pub reference: &'a str,
    pub title: &'a str,
    pub excerpt: Option<&'a str>,
    pub action_required: bool,
    /// The kinds that push for a member who has not set push rules.
    pub push_defaults: &'a [String],
}

/// Which of a member's notifications to list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationFilter {
    All,
    Unread,
    /// Asking the member to act and not resolved yet, read or not.
    ActionRequired,
}

/// A member's unread notifications and open action cards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotificationCounts {
    pub unread: i64,
    pub action_required: i64,
}

/// A browser or device a member receives web push on. The keys are not part of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushSubscriptionRow {
    pub id: Uuid,
    pub member_id: Uuid,
    pub device: Option<String>,
    pub created_at: OffsetDateTime,
    pub last_success_at: Option<OffsetDateTime>,
    pub failed_count: i32,
}

/// A subscription to record, or to move to the member who registers its endpoint again.
#[derive(Debug, Clone)]
pub struct NewPushSubscription<'a> {
    pub id: Uuid,
    pub member_id: Uuid,
    pub endpoint: &'a str,
    pub p256dh: &'a [u8],
    pub auth: &'a [u8],
    pub device: Option<&'a str>,
}

/// One push to send: a notification and one subscription of its member.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushDeliveryRow {
    pub notification_id: Uuid,
    pub kind: String,
    pub title: String,
    pub issue_key: Option<String>,
    pub action_required: bool,
    pub subscription_id: Uuid,
    pub endpoint: String,
    pub p256dh: Vec<u8>,
    pub auth: Vec<u8>,
}

/// What a push service answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushResult {
    Delivered,
    /// The push service no longer knows the subscription: it is deleted.
    Gone,
    /// Anything else: the subscription backs off.
    Failed,
}

impl Tenant {
    /// Raises a notification. None when the member already has one for this cause.
    pub async fn insert_notification(
        &mut self,
        new: &NewNotification<'_>,
    ) -> Result<Option<NotificationRow>, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            NotificationRow,
            r#"
            WITH changed AS (
                INSERT INTO notification (id, org_id, member_id, kind, issue_id, reference, title,
                    excerpt, action_required, push_pending)
                SELECT $1, $2, $3, $4, $5, $6, $7, $8, $9,
                    $4 = ANY(coalesce((SELECT m.push_kinds FROM member m WHERE m.id = $3),
                        $10::text[]))
                    AND EXISTS (SELECT 1 FROM push_subscription s WHERE s.member_id = $3)
                WHERE member_reads_issue($3, $5)
                ON CONFLICT (org_id, member_id, reference) DO NOTHING
                RETURNING *
            )
            SELECT n.id AS "id!", n.member_id AS "member_id!", n.kind AS "kind!", n.issue_id,
                p.key || '-' || i.number AS "issue_key?", i.title AS "issue_title?",
                n.reference AS "reference!", n.title AS "title!", n.excerpt,
                n.action_required AS "action_required!", n.created_at AS "created_at!",
                n.read_at, n.resolved_at
            FROM changed n
            LEFT JOIN issue i ON i.id = n.issue_id
            LEFT JOIN project p ON p.id = i.project_id
            "#,
            new.id,
            org_id,
            new.member_id,
            new.kind,
            new.issue_id,
            new.reference,
            new.title,
            new.excerpt,
            new.action_required,
            new.push_defaults,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// A member's notifications, newest first, older than `before` when it is set.
    pub async fn notifications(
        &mut self,
        member_id: Uuid,
        filter: NotificationFilter,
        before: Option<Uuid>,
        limit: i64,
    ) -> Result<Vec<NotificationRow>, Error> {
        let unread = filter == NotificationFilter::Unread;
        let open = filter == NotificationFilter::ActionRequired;
        sqlx::query_as!(
            NotificationRow,
            r#"
            WITH changed AS (
                SELECT * FROM notification
                WHERE member_id = $1 AND member_reads_issue(member_id, issue_id)
                  AND ($2::uuid IS NULL OR id < $2)
                  AND (NOT $3 OR read_at IS NULL)
                  AND (NOT $4 OR (action_required AND resolved_at IS NULL))
                ORDER BY id DESC
                LIMIT $5
            )
            SELECT n.id AS "id!", n.member_id AS "member_id!", n.kind AS "kind!", n.issue_id,
                p.key || '-' || i.number AS "issue_key?", i.title AS "issue_title?",
                n.reference AS "reference!", n.title AS "title!", n.excerpt,
                n.action_required AS "action_required!", n.created_at AS "created_at!",
                n.read_at, n.resolved_at
            FROM changed n
            LEFT JOIN issue i ON i.id = n.issue_id
            LEFT JOIN project p ON p.id = i.project_id
            ORDER BY n.id DESC
            "#,
            member_id,
            before,
            unread,
            open,
            limit,
        )
        .fetch_all(self.conn())
        .await
    }

    pub async fn notification_counts(
        &mut self,
        member_id: Uuid,
    ) -> Result<NotificationCounts, Error> {
        sqlx::query_as!(
            NotificationCounts,
            r#"
            SELECT count(*) FILTER (WHERE read_at IS NULL) AS "unread!",
                count(*) FILTER (WHERE action_required AND resolved_at IS NULL)
                    AS "action_required!"
            FROM notification WHERE member_id = $1 AND member_reads_issue(member_id, issue_id)
            "#,
            member_id,
        )
        .fetch_one(self.conn())
        .await
    }

    /// Marks a member's notifications read, or unread, and returns the ones that changed.
    pub async fn mark_notifications_read(
        &mut self,
        member_id: Uuid,
        ids: &[Uuid],
        read: bool,
    ) -> Result<Vec<NotificationRow>, Error> {
        sqlx::query_as!(
            NotificationRow,
            r#"
            WITH changed AS (
                UPDATE notification
                SET read_at = CASE WHEN $3 THEN clock_timestamp() END
                WHERE member_id = $1 AND id = ANY($2) AND (read_at IS NULL) = $3
                  AND member_reads_issue(member_id, issue_id)
                RETURNING *
            )
            SELECT n.id AS "id!", n.member_id AS "member_id!", n.kind AS "kind!", n.issue_id,
                p.key || '-' || i.number AS "issue_key?", i.title AS "issue_title?",
                n.reference AS "reference!", n.title AS "title!", n.excerpt,
                n.action_required AS "action_required!", n.created_at AS "created_at!",
                n.read_at, n.resolved_at
            FROM changed n
            LEFT JOIN issue i ON i.id = n.issue_id
            LEFT JOIN project p ON p.id = i.project_id
            ORDER BY n.id DESC
            "#,
            member_id,
            ids,
            read,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Marks every unread notification of a member read, those of one issue when `issue_id` is
    /// set, and those created at or before `before` when it is set.
    pub async fn mark_all_notifications_read(
        &mut self,
        member_id: Uuid,
        issue_id: Option<Uuid>,
        before: Option<OffsetDateTime>,
    ) -> Result<Vec<NotificationRow>, Error> {
        sqlx::query_as!(
            NotificationRow,
            r#"
            WITH changed AS (
                UPDATE notification
                SET read_at = clock_timestamp()
                WHERE member_id = $1 AND read_at IS NULL
                  AND member_reads_issue(member_id, issue_id)
                  AND ($2::uuid IS NULL OR issue_id = $2)
                  AND ($3::timestamptz IS NULL OR created_at <= $3)
                RETURNING *
            )
            SELECT n.id AS "id!", n.member_id AS "member_id!", n.kind AS "kind!", n.issue_id,
                p.key || '-' || i.number AS "issue_key?", i.title AS "issue_title?",
                n.reference AS "reference!", n.title AS "title!", n.excerpt,
                n.action_required AS "action_required!", n.created_at AS "created_at!",
                n.read_at, n.resolved_at
            FROM changed n
            LEFT JOIN issue i ON i.id = n.issue_id
            LEFT JOIN project p ON p.id = i.project_id
            ORDER BY n.id DESC
            "#,
            member_id,
            issue_id,
            before,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Resolves the open action cards of every member raised by one cause.
    pub async fn resolve_notifications(
        &mut self,
        reference: &str,
    ) -> Result<Vec<NotificationRow>, Error> {
        sqlx::query_as!(
            NotificationRow,
            r#"
            WITH changed AS (
                UPDATE notification
                SET resolved_at = clock_timestamp()
                WHERE reference = $1 AND action_required AND resolved_at IS NULL
                RETURNING *
            )
            SELECT n.id AS "id!", n.member_id AS "member_id!", n.kind AS "kind!", n.issue_id,
                p.key || '-' || i.number AS "issue_key?", i.title AS "issue_title?",
                n.reference AS "reference!", n.title AS "title!", n.excerpt,
                n.action_required AS "action_required!", n.created_at AS "created_at!",
                n.read_at, n.resolved_at
            FROM changed n
            LEFT JOIN issue i ON i.id = n.issue_id
            LEFT JOIN project p ON p.id = i.project_id
            WHERE member_reads_issue(n.member_id, n.issue_id)
            "#,
            reference,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Resolves the open action cards of these kinds on an issue.
    pub async fn resolve_issue_notifications(
        &mut self,
        issue_id: Uuid,
        kinds: &[String],
    ) -> Result<Vec<NotificationRow>, Error> {
        sqlx::query_as!(
            NotificationRow,
            r#"
            WITH changed AS (
                UPDATE notification
                SET resolved_at = clock_timestamp()
                WHERE issue_id = $1 AND kind = ANY($2) AND action_required
                  AND resolved_at IS NULL
                RETURNING *
            )
            SELECT n.id AS "id!", n.member_id AS "member_id!", n.kind AS "kind!", n.issue_id,
                p.key || '-' || i.number AS "issue_key?", i.title AS "issue_title?",
                n.reference AS "reference!", n.title AS "title!", n.excerpt,
                n.action_required AS "action_required!", n.created_at AS "created_at!",
                n.read_at, n.resolved_at
            FROM changed n
            LEFT JOIN issue i ON i.id = n.issue_id
            LEFT JOIN project p ON p.id = i.project_id
            WHERE member_reads_issue(n.member_id, n.issue_id)
            "#,
            issue_id,
            kinds,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The kinds that push for a member, or None for the defaults.
    pub async fn push_kinds(&mut self, member_id: Uuid) -> Result<Option<Vec<String>>, Error> {
        sqlx::query_scalar!("SELECT push_kinds FROM member WHERE id = $1", member_id)
            .fetch_one(self.conn())
            .await
    }

    pub async fn set_push_kinds(
        &mut self,
        member_id: Uuid,
        kinds: Option<&[String]>,
    ) -> Result<(), Error> {
        sqlx::query!(
            "UPDATE member SET push_kinds = $2 WHERE id = $1",
            member_id,
            kinds,
        )
        .execute(self.conn())
        .await
        .map(drop)
    }

    /// Records a subscription. Registering an endpoint again keeps its id, takes the new keys,
    /// and clears its failures; the caller removes another member's registration first.
    pub async fn upsert_push_subscription(
        &mut self,
        new: &NewPushSubscription<'_>,
    ) -> Result<PushSubscriptionRow, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            PushSubscriptionRow,
            r#"
            INSERT INTO push_subscription (id, org_id, member_id, endpoint, p256dh, auth, device)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            ON CONFLICT (org_id, endpoint) DO UPDATE SET member_id = EXCLUDED.member_id,
                p256dh = EXCLUDED.p256dh, auth = EXCLUDED.auth, device = EXCLUDED.device,
                failed_count = 0, retry_after = NULL
            RETURNING id, member_id, device, created_at, last_success_at, failed_count
            "#,
            new.id,
            org_id,
            new.member_id,
            new.endpoint,
            new.p256dh,
            new.auth,
            new.device,
        )
        .fetch_one(self.conn())
        .await
    }

    pub async fn push_subscriptions(
        &mut self,
        member_id: Uuid,
    ) -> Result<Vec<PushSubscriptionRow>, Error> {
        sqlx::query_as!(
            PushSubscriptionRow,
            r#"
            SELECT id, member_id, device, created_at, last_success_at, failed_count
            FROM push_subscription WHERE member_id = $1 ORDER BY created_at, id
            "#,
            member_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Locks a member's row until the transaction ends, so that registrations of one member
    /// count their subscriptions one after another.
    pub async fn lock_member_subscriptions(&mut self, member_id: Uuid) -> Result<(), Error> {
        sqlx::query!("SELECT id FROM member WHERE id = $1 FOR UPDATE", member_id)
            .fetch_optional(self.conn())
            .await
            .map(drop)
    }

    /// The subscription registered at `endpoint`, whoever it is.
    pub async fn push_subscription_at(
        &mut self,
        endpoint: &str,
    ) -> Result<Option<PushSubscriptionRow>, Error> {
        sqlx::query_as!(
            PushSubscriptionRow,
            r#"
            SELECT id, member_id, device, created_at, last_success_at, failed_count
            FROM push_subscription WHERE endpoint = $1
            "#,
            endpoint,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Deletes one of a member's subscriptions; None when the member has no such subscription.
    pub async fn delete_push_subscription(
        &mut self,
        member_id: Uuid,
        id: Uuid,
    ) -> Result<Option<PushSubscriptionRow>, Error> {
        sqlx::query_as!(
            PushSubscriptionRow,
            r#"
            DELETE FROM push_subscription WHERE member_id = $1 AND id = $2
            RETURNING id, member_id, device, created_at, last_success_at, failed_count
            "#,
            member_id,
            id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Takes up to `limit` notifications that wait to be pushed, and returns one delivery for each
    /// of their members' subscriptions that is not backing off. A taken notification is not
    /// pushed again, whatever its deliveries answer.
    pub async fn claim_push_deliveries(
        &mut self,
        limit: i64,
    ) -> Result<Vec<PushDeliveryRow>, Error> {
        sqlx::query_as!(
            PushDeliveryRow,
            r#"
            WITH claimed AS (
                UPDATE notification SET push_pending = false
                WHERE id IN (
                    SELECT id FROM notification WHERE push_pending
                    ORDER BY id LIMIT $1 FOR UPDATE SKIP LOCKED
                )
                RETURNING id, member_id, kind, issue_id, title, action_required
            )
            SELECT c.id AS "notification_id!", c.kind AS "kind!", c.title AS "title!",
                p.key || '-' || i.number AS "issue_key?",
                c.action_required AS "action_required!", s.id AS "subscription_id!",
                s.endpoint AS "endpoint!", s.p256dh AS "p256dh!", s.auth AS "auth!"
            FROM claimed c
            JOIN push_subscription s ON s.member_id = c.member_id
            LEFT JOIN issue i ON i.id = c.issue_id
            LEFT JOIN project p ON p.id = i.project_id
            WHERE (s.retry_after IS NULL OR s.retry_after <= now())
              AND member_reads_issue(c.member_id, c.issue_id)
            ORDER BY c.id, s.id
            "#,
            limit,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Records what a push service answered for a subscription: a delivery clears its
    /// failures, a failure backs it off (one minute, doubling, at most a day), and a
    /// subscription the service no longer knows is deleted.
    pub async fn record_push_result(
        &mut self,
        subscription_id: Uuid,
        result: PushResult,
    ) -> Result<(), Error> {
        let query = match result {
            PushResult::Delivered => sqlx::query!(
                r#"
                UPDATE push_subscription
                SET last_success_at = now(), failed_count = 0, retry_after = NULL
                WHERE id = $1
                "#,
                subscription_id,
            ),
            PushResult::Gone => sqlx::query!(
                "DELETE FROM push_subscription WHERE id = $1",
                subscription_id,
            ),
            PushResult::Failed => sqlx::query!(
                r#"
                UPDATE push_subscription
                SET failed_count = failed_count + 1,
                    retry_after = now() + least(interval '1 minute' * power(2, least(failed_count, 11)),
                        interval '1 day')
                WHERE id = $1
                "#,
                subscription_id,
            ),
        };
        query.execute(self.conn()).await.map(drop)
    }
}

impl System<'_> {
    /// Stores an instance secret unless one with this name is there. False when it was: the
    /// stored one stays, so replicas that race to create a secret all end up using one.
    pub async fn insert_instance_secret(
        &self,
        name: &str,
        sealed: &InstanceSecretRow,
    ) -> Result<bool, Error> {
        sqlx::query!(
            r#"
            INSERT INTO instance_secret (name, ciphertext, nonce, master_key_id)
            VALUES ($1, $2, $3, $4)
            ON CONFLICT (name) DO NOTHING
            "#,
            name,
            sealed.ciphertext,
            sealed.nonce,
            sealed.master_key_id,
        )
        .execute(self.pool)
        .await
        .map(|done| done.rows_affected() == 1)
    }
}
