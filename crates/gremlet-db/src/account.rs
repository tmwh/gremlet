use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Error, Tenant};

/// A worker's login for one harness and provider (D67). The login itself stays in the
/// harness's own store in one account home on that worker; the platform keeps what the worker
/// last reported about it. A worker's oh-my-pi holds a login per provider, of which Gremlet uses
/// the chosen one (D28 with D67); a Claude Code or Codex login is always the chosen one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoginRow {
    pub id: Uuid,
    pub worker_id: Uuid,
    pub harness: String,
    pub provider: String,
    pub state: String,
    pub verified_at: Option<OffsetDateTime>,
    pub created_by_member_id: Option<Uuid>,
    pub created_at: OffsetDateTime,
    pub chosen: bool,
}

pub struct NewLogin<'a> {
    pub id: Uuid,
    pub worker_id: Uuid,
    pub harness: &'a str,
    pub provider: &'a str,
    pub created_by_member_id: Uuid,
}

/// What a worker reports about its user's login to a harness and provider that Gremlet does not
/// use yet: no one has acknowledged its notice (D70).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoginStateRow {
    pub id: Uuid,
    pub worker_id: Uuid,
    pub harness: String,
    pub provider: String,
    pub state: String,
    pub verified_at: OffsetDateTime,
}

/// What a worker reports about its operating-system user's logins (D70): a state per harness
/// and provider, and, for a harness that lists its providers (oh-my-pi), the state of every
/// provider it does not list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReportedLogins {
    harnesses: Vec<String>,
    providers: Vec<String>,
    states: Vec<String>,
    other_harnesses: Vec<String>,
    other_states: Vec<String>,
}

impl ReportedLogins {
    /// The state of a harness's login for one provider.
    pub fn push(&mut self, harness: &str, provider: &str, state: &str) {
        self.harnesses.push(harness.to_owned());
        self.providers.push(provider.to_owned());
        self.states.push(state.to_owned());
    }

    /// The state of every provider of the harness the report does not name.
    pub fn otherwise(&mut self, harness: &str, state: &str) {
        self.other_harnesses.push(harness.to_owned());
        self.other_states.push(state.to_owned());
    }
}

/// One member's acceptance of one version of a login's provider notice.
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

/// The organization's API key for one harness, sealed in an organization secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HarnessKeyRow {
    pub id: Uuid,
    pub harness: String,
    pub provider: String,
    pub secret_id: Uuid,
    pub created_by_member_id: Option<Uuid>,
    pub created_at: OffsetDateTime,
    /// Until when the key is at its limit, when a limit error named it.
    pub limited_until: Option<OffsetDateTime>,
}

pub struct NewHarnessKey<'a> {
    pub id: Uuid,
    pub harness: &'a str,
    pub provider: &'a str,
    pub secret_id: Uuid,
    pub created_by_member_id: Uuid,
}

/// The last observation of one limit window of one login (section 13.3).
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

/// What managing a worker's logins depends on.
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

    /// The logins of one worker, or of every worker, by worker and harness.
    pub async fn worker_logins(&mut self, worker_id: Option<Uuid>) -> Result<Vec<LoginRow>, Error> {
        sqlx::query_as!(
            LoginRow,
            r#"
            SELECT a.id, a.worker_id, a.harness, a.provider,
                COALESCE(s.state, 'signed_out') AS "state!", s.verified_at AS "verified_at?",
                a.created_by_member_id, a.created_at, a.chosen
            FROM harness_account a
            LEFT JOIN worker_login_state s
                ON s.worker_id = a.worker_id AND s.harness = a.harness AND s.provider = a.provider
            WHERE $1::uuid IS NULL OR a.worker_id = $1
            ORDER BY a.worker_id, a.harness, a.provider
            "#,
            worker_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// What workers report about harness logins Gremlet does not use yet, by worker, harness,
    /// and provider: of one worker, or of every worker.
    pub async fn unused_login_states(
        &mut self,
        worker_id: Option<Uuid>,
    ) -> Result<Vec<LoginStateRow>, Error> {
        sqlx::query_as!(
            LoginStateRow,
            r#"
            SELECT s.id, s.worker_id, s.harness, s.provider, s.state, s.verified_at
            FROM worker_login_state s
            WHERE ($1::uuid IS NULL OR s.worker_id = $1)
                AND NOT EXISTS (
                    SELECT 1 FROM harness_account a
                    WHERE a.worker_id = s.worker_id AND a.harness = s.harness
                        AND a.provider = s.provider
                )
            ORDER BY s.worker_id, s.harness, s.provider
            "#,
            worker_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The logins for one harness on these workers, chosen or not.
    pub async fn harness_logins(
        &mut self,
        harness: &str,
        worker_ids: &[Uuid],
    ) -> Result<Vec<LoginRow>, Error> {
        sqlx::query_as!(
            LoginRow,
            r#"
            SELECT a.id, a.worker_id, a.harness, a.provider,
                COALESCE(s.state, 'signed_out') AS "state!", s.verified_at AS "verified_at?",
                a.created_by_member_id, a.created_at, a.chosen
            FROM harness_account a
            LEFT JOIN worker_login_state s
                ON s.worker_id = a.worker_id AND s.harness = a.harness AND s.provider = a.provider
            WHERE a.harness = $1 AND a.worker_id = ANY($2)
            ORDER BY a.worker_id, a.provider
            "#,
            harness,
            worker_ids,
        )
        .fetch_all(self.conn())
        .await
    }

    pub async fn login(&mut self, id: Uuid) -> Result<Option<LoginRow>, Error> {
        sqlx::query_as!(
            LoginRow,
            r#"
            SELECT a.id, a.worker_id, a.harness, a.provider,
                COALESCE(s.state, 'signed_out') AS "state!", s.verified_at AS "verified_at?",
                a.created_by_member_id, a.created_at, a.chosen
            FROM harness_account a
            LEFT JOIN worker_login_state s
                ON s.worker_id = a.worker_id AND s.harness = a.harness AND s.provider = a.provider
            WHERE a.id = $1
            "#,
            id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Adds a worker's login for a harness and provider, or returns the one it already has. A
    /// login the worker already reported keeps the id it was reported under. The worker's first
    /// login for the harness is its chosen one.
    pub async fn insert_login(&mut self, login: &NewLogin<'_>) -> Result<LoginRow, Error> {
        let org = self.org_id;
        self.lock_choice(login.worker_id, login.harness).await?;
        sqlx::query!(
            r#"
            INSERT INTO harness_account
                (id, org_id, worker_id, harness, provider, created_by_member_id, chosen)
            VALUES (
                COALESCE(
                    (SELECT id FROM worker_login_state
                     WHERE worker_id = $3 AND harness = $4 AND provider = $5),
                    $1
                ),
                $2, $3, $4, $5, $6,
                NOT EXISTS (
                    SELECT 1 FROM harness_account
                    WHERE worker_id = $3 AND harness = $4 AND chosen
                )
            )
            ON CONFLICT (worker_id, harness, provider) DO NOTHING
            "#,
            login.id,
            org,
            login.worker_id,
            login.harness,
            login.provider,
            login.created_by_member_id,
        )
        .execute(self.conn())
        .await?;
        sqlx::query_as!(
            LoginRow,
            r#"
            SELECT a.id, a.worker_id, a.harness, a.provider,
                COALESCE(s.state, 'signed_out') AS "state!", s.verified_at AS "verified_at?",
                a.created_by_member_id, a.created_at, a.chosen
            FROM harness_account a
            LEFT JOIN worker_login_state s
                ON s.worker_id = a.worker_id AND s.harness = a.harness AND s.provider = a.provider
            WHERE a.worker_id = $1 AND a.harness = $2 AND a.provider = $3
            "#,
            login.worker_id,
            login.harness,
            login.provider,
        )
        .fetch_one(self.conn())
        .await
    }

    /// Waits until no other transaction is choosing among, or adding to, a worker's logins for
    /// a harness, so that two choices at once end with one chosen login rather than a
    /// violation of the one-chosen index.
    async fn lock_choice(&mut self, worker_id: Uuid, harness: &str) -> Result<(), Error> {
        sqlx::query!(
            "SELECT pg_advisory_xact_lock(hashtextextended('gremlet.harness_account.chosen:' || $1::uuid::text || ':' || $2, 0))",
            worker_id,
            harness,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Makes a login the one Gremlet uses of its worker's logins for its harness. Returns
    /// whether it was not the chosen one before, or `None` when there is no such login, as
    /// when it was removed after the caller read it.
    pub async fn choose_login(&mut self, id: Uuid) -> Result<Option<bool>, Error> {
        let Some(login) = sqlx::query!(
            "SELECT worker_id, harness FROM harness_account WHERE id = $1",
            id,
        )
        .fetch_optional(self.conn())
        .await?
        else {
            return Ok(None);
        };
        self.lock_choice(login.worker_id, &login.harness).await?;
        let Some(already) =
            sqlx::query_scalar!("SELECT chosen FROM harness_account WHERE id = $1", id,)
                .fetch_optional(self.conn())
                .await?
        else {
            return Ok(None);
        };
        if already {
            return Ok(Some(false));
        }
        sqlx::query!(
            r#"
            UPDATE harness_account SET chosen = false
            WHERE worker_id = $1 AND harness = $2 AND chosen
            "#,
            login.worker_id,
            login.harness,
        )
        .execute(self.conn())
        .await?;
        sqlx::query!("UPDATE harness_account SET chosen = true WHERE id = $1", id)
            .execute(self.conn())
            .await?;
        Ok(Some(true))
    }

    /// Removes a login with its acknowledgements, limits, and sign-in terminals. What the
    /// worker reports about the harness stays: the login itself stays on the machine.
    pub async fn delete_login(&mut self, id: Uuid) -> Result<Option<LoginRow>, Error> {
        let row = self.login(id).await?;
        if row.is_some() {
            sqlx::query!("DELETE FROM harness_account WHERE id = $1", id)
                .execute(self.conn())
                .await?;
        }
        Ok(row)
    }

    /// Every acknowledgement of these logins, newest notice version first.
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
            ORDER BY account_id, notice_version DESC, acknowledged_at DESC
            "#,
            account_ids,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Records an acknowledgement. Returns the stored row: the earlier one when this member
    /// already acknowledged this version.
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
            ON CONFLICT (account_id, member_id, notice_version) DO NOTHING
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
            WHERE account_id = $1 AND member_id = $2 AND notice_version = $3
            "#,
            ack.account_id,
            ack.member_id,
            ack.notice_version,
        )
        .fetch_one(self.conn())
        .await
    }

    /// Records what a worker reports about its operating-system user's logins (D70), per
    /// harness and provider: the best state reported for one wins; one it reported before and
    /// no longer names takes the state the report gives the harness's other providers, else
    /// signed out; and a login that was signed in and now reports signed out becomes expired. A
    /// provider reported for the first time takes the id of the worker's login for it, or a new
    /// one.
    pub async fn replace_account_presence(
        &mut self,
        worker_id: Uuid,
        reported: &ReportedLogins,
        at: OffsetDateTime,
    ) -> Result<(), Error> {
        let org = self.org_id;
        let ids: Vec<Uuid> = reported.harnesses.iter().map(|_| Uuid::now_v7()).collect();
        sqlx::query!(
            r#"
            WITH reported AS (
                SELECT r.harness, r.provider,
                    (array_agg(r.state ORDER BY CASE r.state
                        WHEN 'signed_in' THEN 0 WHEN 'unknown' THEN 1 ELSE 2 END))[1] AS state,
                    (array_agg(r.id))[1] AS id
                FROM unnest($3::text[], $4::text[], $5::text[], $7::uuid[])
                    AS r (harness, provider, state, id)
                WHERE r.harness IN ('claude_code', 'codex', 'oh_my_pi')
                    AND r.provider ~ '^[a-z][a-z0-9-]{0,39}$'
                GROUP BY r.harness, r.provider
            ), others AS (
                SELECT o.harness,
                    (array_agg(o.state ORDER BY CASE o.state
                        WHEN 'unknown' THEN 0 ELSE 1 END))[1] AS state
                FROM unnest($8::text[], $9::text[]) AS o (harness, state)
                GROUP BY o.harness
            ), known AS (
                SELECT harness, provider FROM reported
                UNION
                SELECT harness, provider FROM worker_login_state WHERE worker_id = $2
            )
            INSERT INTO worker_login_state (id, org_id, worker_id, harness, provider, state, verified_at)
            SELECT
                COALESCE(
                    (SELECT a.id FROM harness_account a
                     WHERE a.worker_id = $2 AND a.harness = k.harness AND a.provider = k.provider),
                    (SELECT s.id FROM worker_login_state s
                     WHERE s.worker_id = $2 AND s.harness = k.harness AND s.provider = k.provider),
                    r.id
                ),
                $1, $2, k.harness, k.provider, COALESCE(r.state, o.state, 'signed_out'), $6
            FROM known k
            LEFT JOIN reported r USING (harness, provider)
            LEFT JOIN others o USING (harness)
            ON CONFLICT (worker_id, harness, provider) DO UPDATE SET
                state = CASE
                    WHEN EXCLUDED.state = 'signed_out'
                        AND worker_login_state.state IN ('signed_in', 'expired')
                        THEN 'expired'
                    ELSE EXCLUDED.state
                END,
                verified_at = EXCLUDED.verified_at
            "#,
            org,
            worker_id,
            &reported.harnesses,
            &reported.providers,
            &reported.states,
            at,
            &ids,
            &reported.other_harnesses,
            &reported.other_states,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// The organization's keys, by harness and provider.
    pub async fn harness_keys(&mut self) -> Result<Vec<HarnessKeyRow>, Error> {
        sqlx::query_as!(
            HarnessKeyRow,
            r#"
            SELECT id, harness, provider, secret_id, created_by_member_id, created_at,
                limited_until
            FROM organization_harness_key
            ORDER BY harness, provider
            "#,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The organization's keys for one harness, by provider.
    pub async fn harness_keys_for(&mut self, harness: &str) -> Result<Vec<HarnessKeyRow>, Error> {
        sqlx::query_as!(
            HarnessKeyRow,
            r#"
            SELECT id, harness, provider, secret_id, created_by_member_id, created_at,
                limited_until
            FROM organization_harness_key
            WHERE harness = $1
            ORDER BY provider
            "#,
            harness,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Records that the organization's key for `harness` is at its limit until `limited_until`,
    /// as a limit error that ended a turn paid for by that key does. Returns the lift.
    pub async fn record_harness_key_limit(
        &mut self,
        harness: &str,
        resets_at: Option<OffsetDateTime>,
        limited_until: OffsetDateTime,
        now: OffsetDateTime,
    ) -> Result<Option<OffsetDateTime>, Error> {
        sqlx::query!(
            r#"
            UPDATE organization_harness_key
            SET limited_until = $2, limit_resets_at = $3, limit_observed_at = $4,
                limit_source = 'limit_error'
            WHERE harness = $1
            RETURNING limited_until
            "#,
            harness,
            limited_until,
            resets_at,
            now,
        )
        .fetch_all(self.conn())
        .await?;
        Ok(Some(limited_until))
    }

    /// The models a team's agents name, the lead's included.
    pub async fn team_models(&mut self, team_id: Uuid) -> Result<Vec<String>, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT model AS "model!" FROM agent
            WHERE team_id = $1 AND archived_at IS NULL AND model IS NOT NULL
            ORDER BY model
            "#,
            team_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The model of each team's lead, for the teams given.
    pub async fn lead_models(
        &mut self,
        team_ids: &[Uuid],
    ) -> Result<Vec<(Uuid, Option<String>)>, Error> {
        Ok(sqlx::query!(
            r#"
            SELECT team_id, model FROM agent
            WHERE team_id = ANY($1) AND kind = 'lead' AND archived_at IS NULL
            "#,
            team_ids,
        )
        .fetch_all(self.conn())
        .await?
        .into_iter()
        .map(|row| (row.team_id, row.model))
        .collect())
    }

    pub async fn harness_key_by_id(&mut self, id: Uuid) -> Result<Option<HarnessKeyRow>, Error> {
        sqlx::query_as!(
            HarnessKeyRow,
            r#"
            SELECT id, harness, provider, secret_id, created_by_member_id, created_at,
                limited_until
            FROM organization_harness_key
            WHERE id = $1
            "#,
            id,
        )
        .fetch_optional(self.conn())
        .await
    }

    pub async fn insert_harness_key(
        &mut self,
        key: &NewHarnessKey<'_>,
    ) -> Result<HarnessKeyRow, Error> {
        let org = self.org_id;
        sqlx::query_as!(
            HarnessKeyRow,
            r#"
            INSERT INTO organization_harness_key
                (id, org_id, harness, provider, secret_id, created_by_member_id)
            VALUES ($1, $2, $3, $4, $5, $6)
            RETURNING id, harness, provider, secret_id, created_by_member_id, created_at,
                limited_until
            "#,
            key.id,
            org,
            key.harness,
            key.provider,
            key.secret_id,
            key.created_by_member_id,
        )
        .fetch_one(self.conn())
        .await
    }

    /// Deletes the organization's key for a harness and provider, and the secret that held it.
    pub async fn delete_harness_key(
        &mut self,
        harness: &str,
        provider: &str,
    ) -> Result<Option<HarnessKeyRow>, Error> {
        let row = sqlx::query_as!(
            HarnessKeyRow,
            r#"
            DELETE FROM organization_harness_key
            WHERE harness = $1 AND provider = $2
            RETURNING id, harness, provider, secret_id, created_by_member_id, created_at,
                limited_until
            "#,
            harness,
            provider,
        )
        .fetch_optional(self.conn())
        .await?;
        if let Some(row) = &row {
            sqlx::query!("DELETE FROM secret WHERE id = $1", row.secret_id)
                .execute(self.conn())
                .await?;
        }
        Ok(row)
    }

    /// The limit windows observed on these logins.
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

    pub async fn insert_sign_in_terminal(
        &mut self,
        terminal: &NewSignInTerminal<'_>,
    ) -> Result<(), Error> {
        let org = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO terminal (id, org_id, kind, account_id, worker_id, member_id, ticket_hash, expires_at)
            VALUES ($1, $2, 'sign_in', $3, $4, $5, $6, $7)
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
            UPDATE terminal t
            SET opened_at = $3
            FROM harness_account a
            WHERE t.id = $1 AND t.kind = 'sign_in' AND t.ticket_hash = $2 AND t.opened_at IS NULL
                AND t.expires_at > $3 AND a.id = t.account_id
            RETURNING t.id, t.account_id AS "account_id!", t.worker_id, t.member_id, a.harness, a.provider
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

    /// The organization's models setting (AGT-6): what it allows and denies. Null when it was
    /// never set.
    pub async fn model_policy(&mut self) -> Result<serde_json::Value, Error> {
        let org = self.org_id;
        let value = sqlx::query_scalar!(
            r#"SELECT settings -> 'models' AS "models: serde_json::Value" FROM organization WHERE id = $1"#,
            org,
        )
        .fetch_one(self.conn())
        .await?;
        Ok(value.unwrap_or(serde_json::Value::Null))
    }

    /// Replaces the `models` object of the organization's settings.
    pub async fn set_model_policy(&mut self, models: &serde_json::Value) -> Result<(), Error> {
        let org = self.org_id;
        sqlx::query!(
            "UPDATE organization SET settings = jsonb_set(settings, '{models}', $2) WHERE id = $1",
            org,
            models,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }
}
