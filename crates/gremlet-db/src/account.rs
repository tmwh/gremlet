use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Error, Tenant};

/// A harness account. A subscription's login is not on the platform at all; an API key
/// account references the member secret that holds the key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountRow {
    pub id: Uuid,
    pub member_id: Uuid,
    pub harness: String,
    pub provider: String,
    pub kind: String,
    pub label: String,
    pub secret_id: Option<Uuid>,
    pub created_at: OffsetDateTime,
    /// The account's place in its member's order for its harness; null sorts after every
    /// ordered account (section 13.4).
    pub routing_order: Option<i32>,
    /// For an API key: whether it may take over from a limited subscription.
    pub allow_as_fallback: bool,
}

/// Whether a member routes runs between the subscription accounts of one provider (D31).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoutingRuleRow {
    pub member_id: Uuid,
    pub harness: String,
    pub provider: String,
    pub same_provider_routing: bool,
    pub changed_at: OffsetDateTime,
}

/// The last observation of one limit window of one account (section 13.3).
#[derive(Clone, Debug, PartialEq)]
pub struct AccountLimitRow {
    pub account_id: Uuid,
    pub window: String,
    pub used_fraction: Option<f32>,
    pub resets_at: Option<OffsetDateTime>,
    pub limited_until: Option<OffsetDateTime>,
    pub observed_at: OffsetDateTime,
    pub source: String,
}

pub struct NewAccountLimit<'a> {
    pub account_id: Uuid,
    pub window: &'a str,
    pub used_fraction: Option<f32>,
    pub resets_at: Option<OffsetDateTime>,
    pub limited_until: Option<OffsetDateTime>,
    pub source: &'a str,
}

pub struct NewAccount<'a> {
    pub id: Uuid,
    pub member_id: Uuid,
    pub harness: &'a str,
    pub provider: &'a str,
    pub kind: &'a str,
    pub label: &'a str,
    pub secret_id: Option<Uuid>,
}

/// The owner's acceptance of one version of a provider notice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AcknowledgementRow {
    pub account_id: Uuid,
    pub member_id: Uuid,
    pub harness: String,
    pub provider: String,
    pub notice_kind: String,
    pub notice_version: i32,
    pub text_hash: Vec<u8>,
    pub acknowledged_at: OffsetDateTime,
}

pub struct NewAcknowledgement<'a> {
    pub account_id: Uuid,
    pub member_id: Uuid,
    pub harness: &'a str,
    pub provider: &'a str,
    pub notice_kind: &'a str,
    pub notice_version: i32,
    pub text_hash: &'a [u8],
}

/// What one worker last reported about one account home.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresenceRow {
    pub account_id: Uuid,
    pub worker_id: Uuid,
    pub state: String,
    pub verified_at: OffsetDateTime,
}

pub struct NewSignInTerminal<'a> {
    pub id: Uuid,
    pub account_id: Uuid,
    pub worker_id: Uuid,
    pub member_id: Uuid,
    pub ticket_hash: &'a [u8],
    pub expires_at: OffsetDateTime,
}

/// A sign-in terminal whose ticket was just used: what the gateway needs to open it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenedSignInTerminal {
    pub id: Uuid,
    pub account_id: Uuid,
    pub worker_id: Uuid,
    pub member_id: Uuid,
    pub harness: String,
    pub provider: String,
}

/// What signing in on a worker depends on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignInWorkerRow {
    pub owner_member_id: Option<Uuid>,
    pub status: String,
    pub revoked_at: Option<OffsetDateTime>,
}

impl Tenant {
    pub async fn sign_in_worker(
        &mut self,
        worker_id: Uuid,
    ) -> Result<Option<SignInWorkerRow>, Error> {
        sqlx::query_as!(
            SignInWorkerRow,
            r#"
            SELECT w.owner_member_id, w.status, k.revoked_at
            FROM worker w
            JOIN worker_key k ON k.worker_id = w.id
            WHERE w.id = $1
            "#,
            worker_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    pub async fn insert_account(&mut self, account: &NewAccount<'_>) -> Result<AccountRow, Error> {
        let org = self.org_id;
        sqlx::query_as!(
            AccountRow,
            r#"
            INSERT INTO harness_account (id, org_id, member_id, harness, provider, kind, label, secret_id)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            RETURNING id, member_id, harness, provider, kind, label, secret_id, created_at,
                routing_order, allow_as_fallback
            "#,
            account.id,
            org,
            account.member_id,
            account.harness,
            account.provider,
            account.kind,
            account.label,
            account.secret_id,
        )
        .fetch_one(self.conn())
        .await
    }

    /// One member's accounts in the member's order: ordered accounts first, then
    /// subscriptions before API keys, then oldest first.
    pub async fn member_accounts(&mut self, member_id: Uuid) -> Result<Vec<AccountRow>, Error> {
        sqlx::query_as!(
            AccountRow,
            r#"
            SELECT id, member_id, harness, provider, kind, label, secret_id, created_at,
                routing_order, allow_as_fallback
            FROM harness_account
            WHERE member_id = $1
            ORDER BY routing_order NULLS LAST, kind <> 'subscription', created_at, id
            "#,
            member_id,
        )
        .fetch_all(self.conn())
        .await
    }

    pub async fn account(&mut self, id: Uuid) -> Result<Option<AccountRow>, Error> {
        sqlx::query_as!(
            AccountRow,
            r#"
            SELECT id, member_id, harness, provider, kind, label, secret_id, created_at,
                routing_order, allow_as_fallback
            FROM harness_account
            WHERE id = $1
            "#,
            id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Deletes an account with its presence, acknowledgements, and sign-in terminals, and
    /// then the secret that held its key, if any.
    pub async fn delete_account(&mut self, id: Uuid) -> Result<Option<AccountRow>, Error> {
        let row = sqlx::query_as!(
            AccountRow,
            r#"
            DELETE FROM harness_account
            WHERE id = $1
            RETURNING id, member_id, harness, provider, kind, label, secret_id, created_at,
                routing_order, allow_as_fallback
            "#,
            id,
        )
        .fetch_optional(self.conn())
        .await?;
        if let Some(secret_id) = row.as_ref().and_then(|row| row.secret_id) {
            sqlx::query!("DELETE FROM secret WHERE id = $1", secret_id)
                .execute(self.conn())
                .await?;
        }
        Ok(row)
    }

    /// Changes an account's place in its member's order and whether an API key may take over
    /// from a limited subscription; a value left out stays as it is.
    pub async fn set_account_routing(
        &mut self,
        id: Uuid,
        routing_order: Option<i32>,
        allow_as_fallback: Option<bool>,
    ) -> Result<Option<AccountRow>, Error> {
        sqlx::query_as!(
            AccountRow,
            r#"
            UPDATE harness_account
            SET routing_order = COALESCE($2, routing_order),
                allow_as_fallback = COALESCE($3, allow_as_fallback)
            WHERE id = $1
            RETURNING id, member_id, harness, provider, kind, label, secret_id, created_at,
                routing_order, allow_as_fallback
            "#,
            id,
            routing_order,
            allow_as_fallback,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// One member's same-provider routing rules.
    pub async fn routing_rules(&mut self, member_id: Uuid) -> Result<Vec<RoutingRuleRow>, Error> {
        sqlx::query_as!(
            RoutingRuleRow,
            r#"
            SELECT member_id, harness, provider, same_provider_routing, changed_at
            FROM account_routing_rule
            WHERE member_id = $1
            ORDER BY harness, provider
            "#,
            member_id,
        )
        .fetch_all(self.conn())
        .await
    }

    pub async fn set_routing_rule(
        &mut self,
        member_id: Uuid,
        harness: &str,
        provider: &str,
        same_provider_routing: bool,
    ) -> Result<RoutingRuleRow, Error> {
        let org = self.org_id;
        sqlx::query_as!(
            RoutingRuleRow,
            r#"
            INSERT INTO account_routing_rule (org_id, member_id, harness, provider, same_provider_routing)
            VALUES ($1, $2, $3, $4, $5)
            ON CONFLICT (member_id, harness, provider)
            DO UPDATE SET same_provider_routing = EXCLUDED.same_provider_routing, changed_at = now()
            RETURNING member_id, harness, provider, same_provider_routing, changed_at
            "#,
            org,
            member_id,
            harness,
            provider,
            same_provider_routing,
        )
        .fetch_one(self.conn())
        .await
    }

    /// The limit windows observed on these accounts.
    pub async fn account_limits(
        &mut self,
        account_ids: &[Uuid],
    ) -> Result<Vec<AccountLimitRow>, Error> {
        sqlx::query_as!(
            AccountLimitRow,
            r#"
            SELECT account_id, "window", used_fraction, resets_at, limited_until, observed_at, source
            FROM account_limit
            WHERE account_id = ANY($1)
            ORDER BY account_id, "window"
            "#,
            account_ids,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Records the latest observation of one window, replacing the one before.
    pub async fn record_account_limit(
        &mut self,
        limit: &NewAccountLimit<'_>,
    ) -> Result<AccountLimitRow, Error> {
        let org = self.org_id;
        sqlx::query_as!(
            AccountLimitRow,
            r#"
            INSERT INTO account_limit
                (org_id, account_id, "window", used_fraction, resets_at, limited_until, source)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            ON CONFLICT (account_id, "window") DO UPDATE SET
                used_fraction = EXCLUDED.used_fraction,
                resets_at = EXCLUDED.resets_at,
                limited_until = EXCLUDED.limited_until,
                observed_at = now(),
                source = EXCLUDED.source
            RETURNING account_id, "window", used_fraction, resets_at, limited_until, observed_at, source
            "#,
            org,
            limit.account_id,
            limit.window,
            limit.used_fraction,
            limit.resets_at,
            limit.limited_until,
            limit.source,
        )
        .fetch_one(self.conn())
        .await
    }

    /// Every acknowledgement of these accounts, newest notice version first.
    pub async fn account_acknowledgements(
        &mut self,
        account_ids: &[Uuid],
    ) -> Result<Vec<AcknowledgementRow>, Error> {
        sqlx::query_as!(
            AcknowledgementRow,
            r#"
            SELECT account_id, member_id, harness, provider, notice_kind, notice_version,
                text_hash, acknowledged_at
            FROM account_acknowledgement
            WHERE account_id = ANY($1)
            ORDER BY account_id, notice_version DESC
            "#,
            account_ids,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Records an acknowledgement. Returns the stored row: the earlier one when this
    /// version was already acknowledged.
    pub async fn insert_acknowledgement(
        &mut self,
        ack: &NewAcknowledgement<'_>,
    ) -> Result<AcknowledgementRow, Error> {
        let org = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO account_acknowledgement
                (org_id, account_id, member_id, harness, provider, notice_kind, notice_version, text_hash)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            ON CONFLICT (account_id, notice_version) DO NOTHING
            "#,
            org,
            ack.account_id,
            ack.member_id,
            ack.harness,
            ack.provider,
            ack.notice_kind,
            ack.notice_version,
            ack.text_hash,
        )
        .execute(self.conn())
        .await?;
        sqlx::query_as!(
            AcknowledgementRow,
            r#"
            SELECT account_id, member_id, harness, provider, notice_kind, notice_version,
                text_hash, acknowledged_at
            FROM account_acknowledgement
            WHERE account_id = $1 AND notice_version = $2
            "#,
            ack.account_id,
            ack.notice_version,
        )
        .fetch_one(self.conn())
        .await
    }

    /// What the workers last reported about these accounts, by account and worker.
    pub async fn account_presence(
        &mut self,
        account_ids: &[Uuid],
    ) -> Result<Vec<PresenceRow>, Error> {
        sqlx::query_as!(
            PresenceRow,
            r#"
            SELECT account_id, worker_id, state, verified_at
            FROM account_presence
            WHERE account_id = ANY($1)
            ORDER BY account_id, worker_id
            "#,
            account_ids,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Replaces what a worker reports about account homes. Homes of accounts that do not
    /// exist in this organization are ignored; a home that was signed in and now reports
    /// signed out becomes expired; accounts the worker no longer reports lose their row.
    pub async fn replace_account_presence(
        &mut self,
        worker_id: Uuid,
        account_ids: &[Uuid],
        states: &[String],
        at: OffsetDateTime,
    ) -> Result<(), Error> {
        let org = self.org_id;
        sqlx::query!(
            "DELETE FROM account_presence WHERE worker_id = $1 AND NOT (account_id = ANY($2))",
            worker_id,
            account_ids,
        )
        .execute(self.conn())
        .await?;
        sqlx::query!(
            r#"
            INSERT INTO account_presence (org_id, account_id, worker_id, state, verified_at)
            SELECT $1, a.id, $2, r.state, $5
            FROM unnest($3::uuid[], $4::text[]) AS r (account_id, state)
            JOIN harness_account a ON a.id = r.account_id
            ON CONFLICT (account_id, worker_id) DO UPDATE SET
                state = CASE
                    WHEN EXCLUDED.state = 'signed_out'
                        AND account_presence.state IN ('signed_in', 'expired') THEN 'expired'
                    ELSE EXCLUDED.state
                END,
                verified_at = EXCLUDED.verified_at
            "#,
            org,
            worker_id,
            account_ids,
            states,
            at,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    pub async fn insert_sign_in_terminal(
        &mut self,
        terminal: &NewSignInTerminal<'_>,
    ) -> Result<(), Error> {
        let org = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO sign_in_terminal (id, org_id, account_id, worker_id, member_id, ticket_hash, expires_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            "#,
            terminal.id,
            org,
            terminal.account_id,
            terminal.worker_id,
            terminal.member_id,
            terminal.ticket_hash,
            terminal.expires_at,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Uses a sign-in terminal's ticket: once, before it expires, and only with the ticket
    /// it was created with.
    pub async fn open_sign_in_terminal(
        &mut self,
        id: Uuid,
        ticket_hash: &[u8],
        now: OffsetDateTime,
    ) -> Result<Option<OpenedSignInTerminal>, Error> {
        sqlx::query_as!(
            OpenedSignInTerminal,
            r#"
            UPDATE sign_in_terminal t
            SET opened_at = $3
            FROM harness_account a
            WHERE t.id = $1 AND t.ticket_hash = $2 AND t.opened_at IS NULL AND t.expires_at > $3
                AND a.id = t.account_id
            RETURNING t.id, t.account_id, t.worker_id, t.member_id, a.harness, a.provider
            "#,
            id,
            ticket_hash,
            now,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// The organization's unofficial_client_logins setting, None when it was never set.
    pub async fn unofficial_client_logins(&mut self) -> Result<Option<String>, Error> {
        let org = self.org_id;
        sqlx::query_scalar!(
            "SELECT settings->>'unofficial_client_logins' FROM organization WHERE id = $1",
            org,
        )
        .fetch_one(self.conn())
        .await
    }

    pub async fn set_unofficial_client_logins(&mut self, value: &str) -> Result<(), Error> {
        let org = self.org_id;
        sqlx::query!(
            r#"
            UPDATE organization
            SET settings = jsonb_set(settings, '{unofficial_client_logins}', to_jsonb($2::text))
            WHERE id = $1
            "#,
            org,
            value,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }
}
