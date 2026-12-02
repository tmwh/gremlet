//! The remote MCP server's OAuth clients and authorization requests (architecture sections 9.4
//! and 10.1).
//!
//! A client is instance data: one registered dynamically, or one named by the https address of
//! its Client ID Metadata Document, kept for a day. An authorization request is instance data
//! until a person approves it in an organization; then only that organization sees it, besides
//! the token endpoint, which finds it by its code outside any organization.

use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Db, Error, Tenant};

/// An OAuth client the instance knows: registered, or read from its metadata document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OAuthClientRow {
    pub client_id: String,
    pub kind: String,
    pub name: String,
    pub redirect_uris: Vec<String>,
    pub fetched_at: Option<OffsetDateTime>,
}

/// A client registered dynamically (RFC 7591).
#[derive(Debug, Clone)]
pub struct NewRegisteredClient<'a> {
    pub id: Uuid,
    pub client_id: &'a str,
    pub name: &'a str,
    pub redirect_uris: &'a [String],
    pub registered_from: &'a str,
}

/// An authorization request to store.
#[derive(Debug, Clone)]
pub struct NewAuthorizationRequest<'a> {
    pub id: Uuid,
    pub client_id: &'a str,
    pub redirect_uri: &'a str,
    pub code_challenge: &'a str,
    pub client_state: Option<&'a str>,
    pub resource: &'a str,
    pub scopes: &'a [String],
    pub requested_from: &'a str,
    pub expires_at: OffsetDateTime,
}

/// A pending authorization request, as the consent page shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorizationRequestRow {
    pub id: Uuid,
    pub client_id: String,
    pub redirect_uri: String,
    pub client_state: Option<String>,
    pub resource: String,
    pub scopes: Vec<String>,
    pub requested_from: String,
    pub created_at: OffsetDateTime,
    pub expires_at: OffsetDateTime,
}

/// An authorization code as the token endpoint finds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorizationCodeRow {
    pub id: Uuid,
    pub state: String,
    pub org_id: Option<Uuid>,
    pub client_id: String,
    pub redirect_uri: String,
    pub code_challenge: String,
    pub resource: String,
    pub family_id: Option<Uuid>,
    pub expired: bool,
}

/// What an approved authorization request gives its tokens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovedAuthorizationRow {
    pub member_id: Uuid,
    pub scopes: Vec<String>,
}

impl Db {
    /// The client with this id, if the instance knows it.
    pub async fn oauth_client(&self, client_id: &str) -> Result<Option<OAuthClientRow>, Error> {
        let mut tx = self.instance_tx().await?;
        let row = sqlx::query_as!(
            OAuthClientRow,
            r#"
            SELECT client_id, kind, name, redirect_uris, fetched_at
            FROM oauth_client WHERE client_id = $1
            "#,
            client_id,
        )
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(row)
    }

    /// Store, or replace, the client a metadata document describes, fetched now.
    pub async fn keep_metadata_client(
        &self,
        client_id: &str,
        name: &str,
        redirect_uris: &[String],
    ) -> Result<(), Error> {
        let mut tx = self.instance_tx().await?;
        sqlx::query!(
            r#"
            INSERT INTO oauth_client (id, client_id, kind, name, redirect_uris, fetched_at)
            VALUES ($1, $2, 'metadata_document', $3, $4, now())
            ON CONFLICT (client_id) DO UPDATE SET
                name = EXCLUDED.name, redirect_uris = EXCLUDED.redirect_uris,
                fetched_at = EXCLUDED.fetched_at
            WHERE oauth_client.kind = 'metadata_document'
            "#,
            Uuid::now_v7(),
            client_id,
            name,
            redirect_uris,
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Register a client, unless its address registered `max_per_hour` in the past hour.
    /// Registered clients unused for thirty days, and metadata documents not fetched for as
    /// long, are deleted first. False when the address has registered too many.
    pub async fn register_client(
        &self,
        client: &NewRegisteredClient<'_>,
        max_per_hour: i64,
    ) -> Result<bool, Error> {
        let mut tx = self.instance_tx().await?;
        sqlx::query!(
            r#"
            DELETE FROM oauth_client
            WHERE coalesce(last_used_at, fetched_at, created_at) < now() - interval '30 days'
            "#
        )
        .execute(&mut *tx)
        .await?;
        let recent = sqlx::query_scalar!(
            r#"
            SELECT count(*) AS "count!" FROM oauth_client
            WHERE kind = 'registered' AND registered_from = $1
              AND created_at > now() - interval '1 hour'
            "#,
            client.registered_from,
        )
        .fetch_one(&mut *tx)
        .await?;
        if recent >= max_per_hour {
            return Ok(false);
        }
        sqlx::query!(
            r#"
            INSERT INTO oauth_client (id, client_id, kind, name, redirect_uris, registered_from)
            VALUES ($1, $2, 'registered', $3, $4, $5)
            "#,
            client.id,
            client.client_id,
            client.name,
            client.redirect_uris,
            client.registered_from,
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(true)
    }

    /// Store an authorization request, unless its address already has `max_pending` waiting.
    /// Requests that ended a day ago are deleted first. False when the address has too many.
    pub async fn create_authorization_request(
        &self,
        request: &NewAuthorizationRequest<'_>,
        max_pending: i64,
    ) -> Result<bool, Error> {
        let mut tx = self.instance_tx().await?;
        sqlx::query!(
            "DELETE FROM authorization_request WHERE expires_at < now() - interval '1 day'"
        )
        .execute(&mut *tx)
        .await?;
        let pending = sqlx::query_scalar!(
            r#"
            SELECT count(*) AS "count!" FROM authorization_request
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
            INSERT INTO authorization_request (
                id, client_id, redirect_uri, code_challenge, client_state, resource, scopes,
                requested_from, expires_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
            "#,
            request.id,
            request.client_id,
            request.redirect_uri,
            request.code_challenge,
            request.client_state,
            request.resource,
            request.scopes,
            request.requested_from,
            request.expires_at,
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(true)
    }

    /// The authorization request with this code, outside any organization: where it stands and
    /// what the code's exchange must match.
    pub async fn authorization_code(
        &self,
        code_hash: &[u8],
    ) -> Result<Option<AuthorizationCodeRow>, Error> {
        let mut tx = self.instance_tx().await?;
        let row = sqlx::query_as!(
            AuthorizationCodeRow,
            r#"
            SELECT id, state, org_id, client_id, redirect_uri, code_challenge, resource,
                family_id, expires_at <= now() AS "expired!"
            FROM authorization_request WHERE code_hash = $1
            "#,
            code_hash,
        )
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(row)
    }

    /// Note that a client was used, at most once an hour, so an unused one can be dropped.
    pub async fn oauth_client_used(&self, client_id: &str) -> Result<(), Error> {
        let mut tx = self.instance_tx().await?;
        sqlx::query!(
            r#"
            UPDATE oauth_client SET last_used_at = now()
            WHERE client_id = $1
              AND (last_used_at IS NULL OR last_used_at < now() - interval '1 hour')
            "#,
            client_id,
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }
}

impl Tenant {
    /// The client with this id, if the instance knows it; clients are instance data, so every
    /// organization reads them.
    pub async fn oauth_client(&mut self, client_id: &str) -> Result<Option<OAuthClientRow>, Error> {
        sqlx::query_as!(
            OAuthClientRow,
            r#"
            SELECT client_id, kind, name, redirect_uris, fetched_at
            FROM oauth_client WHERE client_id = $1
            "#,
            client_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// The pending, unexpired authorization request with this id.
    pub async fn pending_authorization_request(
        &mut self,
        id: Uuid,
    ) -> Result<Option<AuthorizationRequestRow>, Error> {
        sqlx::query_as!(
            AuthorizationRequestRow,
            r#"
            SELECT id, client_id, redirect_uri, client_state, resource, scopes, requested_from,
                created_at, expires_at
            FROM authorization_request
            WHERE id = $1 AND state = 'pending' AND expires_at > now()
            "#,
            id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Approve a pending, unexpired authorization request in this organization for a member,
    /// with the scopes they chose and the hash of its code, which works until
    /// `code_expires_at`. False when it is no longer pending or it expired.
    pub async fn approve_authorization_request(
        &mut self,
        id: Uuid,
        member_id: Uuid,
        scopes: &[String],
        code_hash: &[u8],
        code_expires_at: OffsetDateTime,
    ) -> Result<bool, Error> {
        let org_id = self.org_id;
        let approved = sqlx::query!(
            r#"
            UPDATE authorization_request SET
                state = 'approved', decided_at = now(), org_id = $2, member_id = $3,
                granted_scopes = $4, code_hash = $5, expires_at = $6
            WHERE id = $1 AND state = 'pending' AND expires_at > now()
            "#,
            id,
            org_id,
            member_id,
            scopes,
            code_hash,
            code_expires_at,
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        Ok(approved > 0)
    }

    /// Deny a pending, unexpired authorization request. It records no person. False when it is
    /// no longer pending or it expired.
    pub async fn deny_authorization_request(&mut self, id: Uuid) -> Result<bool, Error> {
        let denied = sqlx::query!(
            r#"
            UPDATE authorization_request SET state = 'denied', decided_at = now()
            WHERE id = $1 AND state = 'pending' AND expires_at > now()
            "#,
            id,
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        Ok(denied > 0)
    }

    /// Mark the approved, unexpired request in this organization as exchanged for the sign-in
    /// `family_id`, and return what its tokens get. None when it is not approved here, its
    /// code expired, or it was exchanged already.
    pub async fn consume_authorization_code(
        &mut self,
        id: Uuid,
        family_id: Uuid,
    ) -> Result<Option<ApprovedAuthorizationRow>, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            ApprovedAuthorizationRow,
            r#"
            UPDATE authorization_request SET state = 'consumed', family_id = $3
            WHERE id = $1 AND org_id = $2 AND state = 'approved' AND expires_at > now()
            RETURNING member_id AS "member_id!", granted_scopes AS "scopes!"
            "#,
            id,
            org_id,
            family_id,
        )
        .fetch_optional(self.conn())
        .await
    }
}
