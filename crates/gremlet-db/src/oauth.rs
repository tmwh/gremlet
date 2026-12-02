//! Device sign-in for the CLI and the OAuth tokens it gives (architecture section 10.1).
//!
//! A device request is instance data: the CLI creates it and polls it before any organization
//! is chosen, and a signed-in person approves it in the organization they pick. The OAuth tokens
//! are tenant data and name their organization in clear, so they are looked up inside it.

use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Db, Error, Tenant};

/// A device request to create.
#[derive(Debug, Clone)]
pub struct NewDeviceRequest<'a> {
    pub id: Uuid,
    pub device_code_hash: &'a [u8],
    pub user_code_hash: &'a [u8],
    pub client_id: &'a str,
    pub scopes: &'a [String],
    pub requested_from: &'a str,
    pub interval_s: i32,
    pub expires_at: OffsetDateTime,
}

/// How a poll with a device code went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DevicePoll {
    /// No request has this device code.
    Unknown,
    /// The request expired before its token was given, approved or not.
    Expired,
    /// A person denied it.
    Denied,
    /// Its token was already given.
    Consumed,
    /// Polled sooner than its interval allows; the interval grew by five seconds.
    SlowDown,
    /// Nobody decided yet.
    Pending,
    /// Approved in this organization: its token can be given there.
    Approved { org_id: Uuid },
}

/// A pending device request, as the person who typed its code sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceRequestRow {
    pub id: Uuid,
    pub client_id: String,
    pub scopes: Vec<String>,
    pub requested_from: String,
    pub created_at: OffsetDateTime,
    pub expires_at: OffsetDateTime,
}

/// What an approved device request gives its token.
#[derive(Debug, Clone, PartialEq)]
pub struct ApprovedDeviceRow {
    pub member_id: Uuid,
    pub client_id: String,
    pub scopes: Vec<String>,
}

/// An OAuth access token and its refresh token to store.
#[derive(Debug, Clone)]
pub struct NewOAuthToken<'a> {
    pub id: Uuid,
    pub member_id: Uuid,
    pub client_id: &'a str,
    pub family_id: Uuid,
    pub access_hash: &'a [u8],
    pub refresh_hash: &'a [u8],
    pub audiences: &'a [String],
    pub scopes: &'a [String],
    pub signed_in_at: OffsetDateTime,
    pub access_expires_at: OffsetDateTime,
    pub refresh_expires_at: OffsetDateTime,
    pub family_expires_at: OffsetDateTime,
}

/// How many times a revoke repeats its update before giving up: each pass catches rows another
/// transaction committed since the previous one, and a writer that inserts faster than ten passes
/// is not a sign-in but a loop.
const REVOKE_PASSES: usize = 10;

/// A live OAuth access token, with its member's role as it is now.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveOAuthTokenRow {
    pub id: Uuid,
    pub family_id: Uuid,
    pub member_id: Uuid,
    pub user_id: Uuid,
    pub email: String,
    pub name: String,
    pub is_instance_admin: bool,
    pub role: String,
    pub client_id: String,
    pub audiences: Vec<String>,
    pub scopes: Vec<String>,
    pub access_expires_at: OffsetDateTime,
}

/// How presenting a refresh token went.
#[derive(Debug, Clone, PartialEq)]
pub enum Refresh {
    /// No token has this refresh hash, or it was revoked, it expired, its family ended, or its
    /// member is gone or disabled.
    Invalid,
    /// It was already used once: the whole family is revoked now.
    Reused,
    /// It is rotated: give its family a new pair with these.
    Rotated(RefreshedRow),
}

/// The token a refresh rotates out, for its replacement.
#[derive(Debug, Clone, PartialEq)]
pub struct RefreshedRow {
    pub member_id: Uuid,
    pub client_id: String,
    pub family_id: Uuid,
    pub audiences: Vec<String>,
    pub scopes: Vec<String>,
    pub signed_in_at: OffsetDateTime,
    pub family_expires_at: OffsetDateTime,
}

/// A connected app or CLI sign-in: the live head of one token family.
#[derive(Debug, Clone, PartialEq)]
pub struct OAuthAuthorizationRow {
    pub family_id: Uuid,
    pub client_id: String,
    pub audiences: Vec<String>,
    pub scopes: Vec<String>,
    pub signed_in_at: OffsetDateTime,
    pub last_used_at: Option<OffsetDateTime>,
    pub family_expires_at: OffsetDateTime,
    /// How the instance knows its client, when it keeps a row for it: metadata_document or
    /// registered. Null for the CLI, which is built in, and for a client dropped since.
    pub client_kind: Option<String>,
    pub client_name: Option<String>,
    pub client_redirect_uri: Option<String>,
}

/// How many credentials a member holds that still work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CredentialCountRow {
    pub member_id: Uuid,
    pub tokens: i64,
    pub authorizations: i64,
}

impl Db {
    /// Store a device request, unless its address already has `max_pending` pending ones.
    /// Requests that expired a day ago are deleted first. False when the address has too many.
    pub async fn create_device_request(
        &self,
        request: &NewDeviceRequest<'_>,
        max_pending: i64,
    ) -> Result<bool, Error> {
        let mut tx = self.instance_tx().await?;
        sqlx::query!("DELETE FROM device_request WHERE expires_at < now() - interval '1 day'")
            .execute(&mut *tx)
            .await?;
        let pending = sqlx::query_scalar!(
            r#"
            SELECT count(*) AS "count!" FROM device_request
            WHERE requested_from = $1 AND state = 'pending' AND expires_at > now()
            "#,
            request.requested_from,
        )
        .fetch_one(&mut *tx)
        .await?;
        if pending >= max_pending {
            return Ok(false);
        }
        sqlx::query!(
            r#"
            INSERT INTO device_request (
                id, device_code_hash, user_code_hash, client_id, scopes, requested_from,
                interval_s, expires_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            "#,
            request.id,
            request.device_code_hash,
            request.user_code_hash,
            request.client_id,
            request.scopes,
            request.requested_from,
            request.interval_s,
            request.expires_at,
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(true)
    }

    /// Record a poll with a device code and say where its request stands. A poll sooner than
    /// the request's interval makes the interval five seconds longer, unless the request is
    /// approved; the time of the last poll is in the row, so this holds across replicas.
    pub async fn poll_device_request(&self, device_code_hash: &[u8]) -> Result<DevicePoll, Error> {
        let mut tx = self.instance_tx().await?;
        let Some(row) = sqlx::query!(
            r#"
            SELECT
                id, state, org_id, expires_at <= now() AS "expired!",
                coalesce(last_polled_at + make_interval(secs => interval_s) > now(), false)
                    AS "early!"
            FROM device_request
            WHERE device_code_hash = $1
            FOR UPDATE
            "#,
            device_code_hash,
        )
        .fetch_optional(&mut *tx)
        .await?
        else {
            return Ok(DevicePoll::Unknown);
        };
        let poll = match (row.state.as_str(), row.org_id) {
            ("consumed", _) => DevicePoll::Consumed,
            ("denied", _) => DevicePoll::Denied,
            _ if row.expired => DevicePoll::Expired,
            ("approved", Some(org_id)) => DevicePoll::Approved { org_id },
            _ if row.early => DevicePoll::SlowDown,
            _ => DevicePoll::Pending,
        };
        let slower = poll == DevicePoll::SlowDown;
        sqlx::query!(
            r#"
            UPDATE device_request SET
                last_polled_at = now(),
                interval_s = CASE WHEN $2 THEN least(interval_s + 5, 300) ELSE interval_s END
            WHERE id = $1
            "#,
            row.id,
            slower,
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(poll)
    }
}

impl Tenant {
    /// The pending, unexpired device request with this user code.
    pub async fn pending_device_request(
        &mut self,
        user_code_hash: &[u8],
    ) -> Result<Option<DeviceRequestRow>, Error> {
        sqlx::query_as!(
            DeviceRequestRow,
            r#"
            SELECT id, client_id, scopes, requested_from, created_at, expires_at
            FROM device_request
            WHERE user_code_hash = $1 AND state = 'pending' AND expires_at > now()
            "#,
            user_code_hash,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Approve a pending, unexpired device request in this organization for a member, with the
    /// scopes they chose. False when it is no longer pending or it expired.
    pub async fn approve_device_request(
        &mut self,
        id: Uuid,
        user_id: Uuid,
        member_id: Uuid,
        scopes: &[String],
    ) -> Result<bool, Error> {
        let org_id = self.org_id;
        let approved = sqlx::query!(
            r#"
            UPDATE device_request SET
                state = 'approved', decided_at = now(), user_id = $2, org_id = $3,
                member_id = $4, granted_scopes = $5
            WHERE id = $1 AND state = 'pending' AND expires_at > now()
            "#,
            id,
            user_id,
            org_id,
            member_id,
            scopes,
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        Ok(approved > 0)
    }

    /// Deny a pending, unexpired device request. A denial names no organization, so it records
    /// no person either. False when it is no longer pending or it expired.
    pub async fn deny_device_request(&mut self, id: Uuid) -> Result<bool, Error> {
        let denied = sqlx::query!(
            r#"
            UPDATE device_request SET state = 'denied', decided_at = now()
            WHERE id = $1 AND state = 'pending' AND expires_at > now()
            "#,
            id,
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        Ok(denied > 0)
    }

    /// Mark the request approved in this organization with this device code as consumed, and
    /// return what its token gets. None when it is not approved here, expired, or was consumed
    /// already.
    pub async fn consume_device_request(
        &mut self,
        device_code_hash: &[u8],
    ) -> Result<Option<ApprovedDeviceRow>, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            ApprovedDeviceRow,
            r#"
            UPDATE device_request SET state = 'consumed'
            WHERE device_code_hash = $1 AND org_id = $2 AND state = 'approved'
              AND expires_at > now()
            RETURNING member_id AS "member_id!", client_id, granted_scopes AS "scopes!"
            "#,
            device_code_hash,
            org_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Store an OAuth access token and its refresh token.
    pub async fn create_oauth_token(&mut self, token: &NewOAuthToken<'_>) -> Result<(), Error> {
        let org_id = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO oauth_token (
                id, org_id, member_id, client_id, family_id, access_hash, refresh_hash,
                audiences, scopes, signed_in_at, access_expires_at, refresh_expires_at,
                family_expires_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)
            "#,
            token.id,
            org_id,
            token.member_id,
            token.client_id,
            token.family_id,
            token.access_hash,
            token.refresh_hash,
            token.audiences,
            token.scopes,
            token.signed_in_at,
            token.access_expires_at,
            token.refresh_expires_at,
            token.family_expires_at,
        )
        .execute(self.conn())
        .await
        .map(drop)
    }

    /// The live access token with this hash: not expired, rotated, or revoked, of a member
    /// whose person is not disabled, with the member's current role. Marks it used, at most
    /// once a minute.
    pub async fn live_oauth_token(
        &mut self,
        access_hash: &[u8],
    ) -> Result<Option<LiveOAuthTokenRow>, Error> {
        let org_id = self.org_id;
        let live = sqlx::query_as!(
            LiveOAuthTokenRow,
            r#"
            SELECT
                t.id, t.family_id, t.member_id, m.user_id, u.email, u.name, u.is_instance_admin,
                m.role, t.client_id, t.audiences, t.scopes, t.access_expires_at
            FROM oauth_token t
            JOIN member m ON m.org_id = t.org_id AND m.id = t.member_id
            JOIN app_user u ON u.id = m.user_id
            WHERE t.org_id = $1 AND t.access_hash = $2
              AND t.revoked_at IS NULL AND t.rotated_at IS NULL
              AND t.access_expires_at > now() AND u.disabled_at IS NULL
              AND m.deactivated_at IS NULL
            "#,
            org_id,
            access_hash,
        )
        .fetch_optional(self.conn())
        .await?;
        if let Some(live) = &live {
            sqlx::query!(
                "UPDATE oauth_token SET last_used_at = now()
                 WHERE org_id = $1 AND id = $2
                   AND (last_used_at IS NULL OR last_used_at < now() - interval '1 minute')",
                org_id,
                live.id,
            )
            .execute(self.conn())
            .await?;
        }
        Ok(live)
    }

    /// Present a refresh token: rotate it out when it is live, or revoke its whole family when
    /// it was rotated out before, since then it was used twice.
    pub async fn refresh_oauth_token(&mut self, refresh_hash: &[u8]) -> Result<Refresh, Error> {
        let org_id = self.org_id;
        let Some(row) = sqlx::query!(
            r#"
            SELECT
                t.id, t.member_id, t.client_id, t.family_id, t.audiences, t.scopes,
                t.signed_in_at, t.family_expires_at, t.rotated_at, t.revoked_at,
                t.refresh_expires_at > now() AND t.family_expires_at > now() AS "open!",
                u.disabled_at IS NULL AND m.deactivated_at IS NULL AS "enabled!"
            FROM oauth_token t
            JOIN member m ON m.org_id = t.org_id AND m.id = t.member_id
            JOIN app_user u ON u.id = m.user_id
            WHERE t.org_id = $1 AND t.refresh_hash = $2
            FOR UPDATE OF t
            "#,
            org_id,
            refresh_hash,
        )
        .fetch_optional(self.conn())
        .await?
        else {
            return Ok(Refresh::Invalid);
        };
        if row.revoked_at.is_some() {
            return Ok(Refresh::Invalid);
        }
        if row.rotated_at.is_some() {
            self.revoke_oauth_family(row.family_id, None).await?;
            return Ok(Refresh::Reused);
        }
        if !row.open || !row.enabled {
            return Ok(Refresh::Invalid);
        }
        sqlx::query!(
            "UPDATE oauth_token SET rotated_at = now() WHERE org_id = $1 AND id = $2",
            org_id,
            row.id,
        )
        .execute(self.conn())
        .await?;
        Ok(Refresh::Rotated(RefreshedRow {
            member_id: row.member_id,
            client_id: row.client_id,
            family_id: row.family_id,
            audiences: row.audiences,
            scopes: row.scopes,
            signed_in_at: row.signed_in_at,
            family_expires_at: row.family_expires_at,
        }))
    }

    /// Revoke every token of a family that is not revoked yet. True when one was.
    ///
    /// A refresh rotates its token and stores the pair it rotates in, in its own transaction, so
    /// one pass can leave that new row live: the pass's snapshot was taken before the insert
    /// committed. The update is repeated until a pass revokes nothing, which is what makes a
    /// revoke win a race with a refresh already in flight.
    pub async fn revoke_oauth_family(
        &mut self,
        family_id: Uuid,
        by_member_id: Option<Uuid>,
    ) -> Result<bool, Error> {
        let org_id = self.org_id;
        let mut revoked = false;
        for _ in 0..REVOKE_PASSES {
            let changed = sqlx::query!(
                r#"
                UPDATE oauth_token SET revoked_at = now(), revoked_by_member_id = $3
                WHERE org_id = $1 AND family_id = $2 AND revoked_at IS NULL
                "#,
                org_id,
                family_id,
                by_member_id,
            )
            .execute(self.conn())
            .await?
            .rows_affected();
            if changed == 0 {
                break;
            }
            revoked = true;
        }
        Ok(revoked)
    }

    /// The family of the token with this access or refresh hash, whoever it belongs to.
    pub async fn oauth_family_by_hash(&mut self, hash: &[u8]) -> Result<Option<Uuid>, Error> {
        let org_id = self.org_id;
        sqlx::query_scalar!(
            "SELECT family_id FROM oauth_token
             WHERE org_id = $1 AND (access_hash = $2 OR refresh_hash = $2)",
            org_id,
            hash,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// A member's connected apps and CLI sign-ins that still work, one per token family, newest
    /// first, after a keyset cursor on the family.
    pub async fn list_oauth_authorizations(
        &mut self,
        member_id: Uuid,
        before_family: Option<Uuid>,
        limit: i64,
    ) -> Result<Vec<OAuthAuthorizationRow>, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            OAuthAuthorizationRow,
            r#"
            SELECT
                t.family_id, t.client_id, t.audiences, t.scopes, t.signed_in_at,
                (SELECT max(u.last_used_at) FROM oauth_token u
                 WHERE u.org_id = t.org_id AND u.family_id = t.family_id) AS last_used_at,
                t.family_expires_at, c.kind AS "client_kind?", c.name AS "client_name?",
                c.redirect_uris[1] AS "client_redirect_uri?"
            FROM oauth_token t
            LEFT JOIN oauth_client c ON c.client_id = t.client_id
            WHERE t.org_id = $1 AND t.member_id = $2
              AND t.rotated_at IS NULL AND t.revoked_at IS NULL
              AND t.refresh_expires_at > now() AND t.family_expires_at > now()
              AND ($3::uuid IS NULL OR t.family_id < $3)
            ORDER BY t.family_id DESC
            LIMIT $4
            "#,
            org_id,
            member_id,
            before_family,
            limit,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Whether this member holds this token family.
    pub async fn member_holds_oauth_family(
        &mut self,
        member_id: Uuid,
        family_id: Uuid,
    ) -> Result<bool, Error> {
        let org_id = self.org_id;
        sqlx::query_scalar!(
            r#"
            SELECT EXISTS (
                SELECT 1 FROM oauth_token
                WHERE org_id = $1 AND member_id = $2 AND family_id = $3
            ) AS "held!"
            "#,
            org_id,
            member_id,
            family_id,
        )
        .fetch_one(self.conn())
        .await
    }

    /// Revoke every OAuth token of a member that is not revoked yet; returns how many families
    /// that ended. As with a family, the update is repeated until a pass revokes nothing, so a
    /// refresh in flight at the same time cannot leave its rotated pair live.
    pub async fn revoke_member_oauth_tokens(
        &mut self,
        member_id: Uuid,
        by_member_id: Uuid,
    ) -> Result<i64, Error> {
        let org_id = self.org_id;
        let mut families = 0;
        for _ in 0..REVOKE_PASSES {
            let counts = sqlx::query!(
                r#"
                WITH revoked AS (
                    UPDATE oauth_token SET revoked_at = now(), revoked_by_member_id = $3
                    WHERE org_id = $1 AND member_id = $2 AND revoked_at IS NULL
                    RETURNING family_id, rotated_at
                )
                SELECT count(*) AS "rows!", count(*) FILTER (WHERE rotated_at IS NULL) AS "families!"
                FROM revoked
                "#,
                org_id,
                member_id,
                by_member_id,
            )
            .fetch_one(self.conn())
            .await?;
            if counts.rows == 0 {
                break;
            }
            families += counts.families;
        }
        Ok(families)
    }

    /// For each member, how many personal access tokens and token families still work.
    pub async fn credential_counts(&mut self) -> Result<Vec<CredentialCountRow>, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            CredentialCountRow,
            r#"
            SELECT
                m.id AS member_id,
                (SELECT count(*) FROM api_token t
                 WHERE t.org_id = m.org_id AND t.member_id = m.id
                   AND t.revoked_at IS NULL AND t.expires_at > now()) AS "tokens!",
                (SELECT count(*) FROM oauth_token o
                 WHERE o.org_id = m.org_id AND o.member_id = m.id
                   AND o.rotated_at IS NULL AND o.revoked_at IS NULL
                   AND o.refresh_expires_at > now() AND o.family_expires_at > now())
                    AS "authorizations!"
            FROM member m
            WHERE m.org_id = $1
            "#,
            org_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Delete the personal access tokens and OAuth tokens that expired or were revoked more
    /// than seven days ago. Returns how many rows went.
    pub async fn sweep_credentials(&mut self) -> Result<u64, Error> {
        let org_id = self.org_id;
        let tokens = sqlx::query!(
            r#"
            DELETE FROM api_token
            WHERE org_id = $1
              AND least(expires_at, coalesce(revoked_at, 'infinity')) < now() - interval '7 days'
            "#,
            org_id,
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        let oauth = sqlx::query!(
            r#"
            DELETE FROM oauth_token
            WHERE org_id = $1
              AND least(
                  greatest(refresh_expires_at, access_expires_at),
                  family_expires_at,
                  coalesce(revoked_at, 'infinity')
              ) < now() - interval '7 days'
            "#,
            org_id,
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        Ok(tokens + oauth)
    }
}
