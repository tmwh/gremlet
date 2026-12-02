//! Personal access tokens (architecture section 10.1): created, listed, and revoked by their
//! member, and looked up by hash inside the organization the token names.

use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Error, Tenant};

/// A personal access token as its member sees it. The token itself is never stored; only its
/// SHA-256 and its last four characters are.
#[derive(Debug, Clone, PartialEq)]
pub struct ApiTokenRow {
    pub id: Uuid,
    pub member_id: Uuid,
    pub name: String,
    pub last4: String,
    pub audiences: Vec<String>,
    pub scopes: Vec<String>,
    pub created_at: OffsetDateTime,
    pub expires_at: OffsetDateTime,
    pub last_used_at: Option<OffsetDateTime>,
    pub revoked_at: Option<OffsetDateTime>,
    pub revoked_by_member_id: Option<Uuid>,
}

/// A personal access token to create.
#[derive(Debug, Clone)]
pub struct NewApiToken<'a> {
    pub id: Uuid,
    pub member_id: Uuid,
    pub token_hash: &'a [u8],
    pub name: &'a str,
    pub last4: &'a str,
    pub audiences: &'a [String],
    pub scopes: &'a [String],
    pub expires_at: OffsetDateTime,
}

/// A token that is neither expired nor revoked, of a member whose person is not disabled, with
/// what authentication needs: the member's role as it is now.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveApiTokenRow {
    pub id: Uuid,
    pub member_id: Uuid,
    pub user_id: Uuid,
    pub email: String,
    pub name: String,
    pub is_instance_admin: bool,
    pub role: String,
    pub audiences: Vec<String>,
    pub scopes: Vec<String>,
    pub expires_at: OffsetDateTime,
}

impl Tenant {
    /// Store a new personal access token in this organization.
    pub async fn create_api_token(
        &mut self,
        token: &NewApiToken<'_>,
    ) -> Result<ApiTokenRow, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            ApiTokenRow,
            r#"
            INSERT INTO api_token (
                id, org_id, member_id, token_hash, name, last4, audiences, scopes, expires_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
            RETURNING
                id, member_id, name, last4, audiences, scopes, created_at, expires_at,
                last_used_at, revoked_at, revoked_by_member_id
            "#,
            token.id,
            org_id,
            token.member_id,
            token.token_hash,
            token.name,
            token.last4,
            token.audiences,
            token.scopes,
            token.expires_at,
        )
        .fetch_one(self.conn())
        .await
    }

    /// A member's tokens, newest first, after a keyset cursor on the id.
    pub async fn list_api_tokens(
        &mut self,
        member_id: Uuid,
        before_id: Option<Uuid>,
        limit: i64,
    ) -> Result<Vec<ApiTokenRow>, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            ApiTokenRow,
            r#"
            SELECT
                id, member_id, name, last4, audiences, scopes, created_at, expires_at,
                last_used_at, revoked_at, revoked_by_member_id
            FROM api_token
            WHERE org_id = $1 AND member_id = $2
              AND ($3::uuid IS NULL OR id < $3)
            ORDER BY id DESC
            LIMIT $4
            "#,
            org_id,
            member_id,
            before_id,
            limit,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Revoke one of a member's tokens. Revoking a revoked token keeps its first revocation.
    /// None when the member has no such token.
    pub async fn revoke_api_token(
        &mut self,
        member_id: Uuid,
        id: Uuid,
        by_member_id: Uuid,
    ) -> Result<Option<ApiTokenRow>, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            ApiTokenRow,
            r#"
            UPDATE api_token SET
                revoked_at = coalesce(revoked_at, now()),
                revoked_by_member_id = coalesce(revoked_by_member_id, $4)
            WHERE org_id = $1 AND member_id = $2 AND id = $3
            RETURNING
                id, member_id, name, last4, audiences, scopes, created_at, expires_at,
                last_used_at, revoked_at, revoked_by_member_id
            "#,
            org_id,
            member_id,
            id,
            by_member_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Revoke every token of a member that is not revoked yet, and return them.
    pub async fn revoke_member_api_tokens(
        &mut self,
        member_id: Uuid,
        by_member_id: Uuid,
    ) -> Result<Vec<ApiTokenRow>, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            ApiTokenRow,
            r#"
            UPDATE api_token SET revoked_at = now(), revoked_by_member_id = $3
            WHERE org_id = $1 AND member_id = $2 AND revoked_at IS NULL
            RETURNING
                id, member_id, name, last4, audiences, scopes, created_at, expires_at,
                last_used_at, revoked_at, revoked_by_member_id
            "#,
            org_id,
            member_id,
            by_member_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The live token with this hash in this organization, with its member's current role.
    pub async fn live_api_token(&mut self, hash: &[u8]) -> Result<Option<LiveApiTokenRow>, Error> {
        let org_id = self.org_id;
        sqlx::query_as!(
            LiveApiTokenRow,
            r#"
            SELECT
                t.id, t.member_id, m.user_id, u.email, u.name, u.is_instance_admin, m.role,
                t.audiences, t.scopes, t.expires_at
            FROM api_token t
            JOIN member m ON m.org_id = t.org_id AND m.id = t.member_id
            JOIN app_user u ON u.id = m.user_id
            WHERE t.org_id = $1 AND t.token_hash = $2
              AND t.revoked_at IS NULL AND t.expires_at > now() AND u.disabled_at IS NULL
              AND m.deactivated_at IS NULL
            "#,
            org_id,
            hash,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Record that a token was used, at most once a minute.
    pub async fn touch_api_token(&mut self, id: Uuid) -> Result<(), Error> {
        let org_id = self.org_id;
        sqlx::query!(
            "UPDATE api_token SET last_used_at = now()
             WHERE org_id = $1 AND id = $2
               AND (last_used_at IS NULL OR last_used_at < now() - interval '1 minute')",
            org_id,
            id,
        )
        .execute(self.conn())
        .await
        .map(drop)
    }
}
