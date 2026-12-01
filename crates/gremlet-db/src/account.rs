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
            RETURNING id, member_id, harness, provider, kind, label, secret_id, created_at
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

    /// One member's accounts, oldest first.
    pub async fn member_accounts(&mut self, member_id: Uuid) -> Result<Vec<AccountRow>, Error> {
        sqlx::query_as!(
            AccountRow,
            r#"
            SELECT id, member_id, harness, provider, kind, label, secret_id, created_at
            FROM harness_account
            WHERE member_id = $1
            ORDER BY created_at, id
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
            SELECT id, member_id, harness, provider, kind, label, secret_id, created_at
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
            RETURNING id, member_id, harness, provider, kind, label, secret_id, created_at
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

    /// The accounts a worker last reported a home of.
    pub async fn accounts_present_on_worker(
        &mut self,
        worker_id: Uuid,
    ) -> Result<Vec<Uuid>, Error> {
        sqlx::query_scalar!(
            "SELECT account_id FROM account_presence WHERE worker_id = $1 ORDER BY account_id",
            worker_id,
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
