//! Enrollment tokens (architecture section 4.2): created, listed, and revoked by
//! the organization's admins, used by the gateway's [`WorkerStore::enroll`].
//!
//! The table is tenant data; a token names its organization so that the
//! gateway can look it up inside that organization (see
//! [`gremlet_core::worker::enrollment_token_organization`]).
//!
//! [`WorkerStore::enroll`]: gremlet_core::worker::WorkerStore::enroll

use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Error, Tenant};

/// An enrollment token as its organization sees it. The token itself is never
/// stored; only its SHA-256 is.
#[derive(Debug, Clone, PartialEq)]
pub struct EnrollmentTokenRow {
    pub id: Uuid,
    pub description: String,
    pub pool: Option<String>,
    pub labels: serde_json::Value,
    pub max_uses: i32,
    pub uses: i32,
    pub expires_at: OffsetDateTime,
    pub created_by_member_id: Option<Uuid>,
    pub created_at: OffsetDateTime,
    pub revoked_at: Option<OffsetDateTime>,
}

/// An enrollment token to create.
#[derive(Debug, Clone)]
pub struct NewEnrollmentToken<'a> {
    pub id: Uuid,
    pub token_hash: &'a [u8],
    pub description: &'a str,
    pub pool: Option<&'a str>,
    pub labels: &'a serde_json::Value,
    pub max_uses: i32,
    pub expires_at: OffsetDateTime,
    pub created_by_member_id: Option<Uuid>,
}

impl Tenant {
    /// Store a new enrollment token in this organization.
    pub async fn create_enrollment_token(
        &mut self,
        token: &NewEnrollmentToken<'_>,
    ) -> Result<EnrollmentTokenRow, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            EnrollmentTokenRow,
            r#"
            INSERT INTO enrollment_token (
                id, org_id, token_hash, description, pool, labels, max_uses, expires_at,
                created_by_member_id
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
            RETURNING
                id, description, pool, labels, max_uses, uses, expires_at, created_by_member_id,
                created_at, revoked_at
            "#,
            token.id,
            org_id,
            token.token_hash,
            token.description,
            token.pool,
            token.labels,
            token.max_uses,
            token.expires_at,
            token.created_by_member_id,
        )
        .fetch_one(self.conn())
        .await
    }

    /// This organization's enrollment tokens, newest first, after a keyset
    /// cursor on the id.
    pub async fn list_enrollment_tokens(
        &mut self,
        before_id: Option<Uuid>,
        limit: i64,
    ) -> Result<Vec<EnrollmentTokenRow>, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            EnrollmentTokenRow,
            r#"
            SELECT
                id, description, pool, labels, max_uses, uses, expires_at, created_by_member_id,
                created_at, revoked_at
            FROM enrollment_token
            WHERE org_id = $1
              AND ($2::uuid IS NULL OR id < $2)
            ORDER BY id DESC
            LIMIT $3
            "#,
            org_id,
            before_id,
            limit,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Revoke one of this organization's enrollment tokens. Revoking a revoked
    /// token keeps its first revocation time. None when this organization has
    /// no such token.
    pub async fn revoke_enrollment_token(
        &mut self,
        id: Uuid,
    ) -> Result<Option<EnrollmentTokenRow>, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            EnrollmentTokenRow,
            r#"
            UPDATE enrollment_token SET revoked_at = coalesce(revoked_at, now())
            WHERE id = $1 AND org_id = $2
            RETURNING
                id, description, pool, labels, max_uses, uses, expires_at, created_by_member_id,
                created_at, revoked_at
            "#,
            id,
            org_id,
        )
        .fetch_optional(self.conn())
        .await
    }
}
