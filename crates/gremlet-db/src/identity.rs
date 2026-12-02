//! Users and sessions, before an organization is known. These run as
//! `gremlet_app` like requests do; the identity tables hold no tenant data.

use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Db, Error};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credentials {
    pub user_id: Uuid,
    pub password_hash: Option<String>,
    pub disabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserRow {
    pub id: Uuid,
    pub email: String,
    pub name: String,
    pub is_instance_admin: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRow {
    pub id: Uuid,
    pub user_id: Uuid,
    pub kind: String,
    pub client_name: Option<String>,
    pub created_at: OffsetDateTime,
    pub expires_at: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MembershipRow {
    pub org_id: Uuid,
    pub slug: String,
    pub name: String,
    pub issue_prefix: String,
    pub member_id: Uuid,
    pub role: String,
}

#[derive(Debug, Clone)]
pub struct NewSession<'a> {
    pub id: Uuid,
    pub user_id: Uuid,
    pub token_hash: &'a [u8],
    pub kind: &'a str,
    pub client_name: Option<&'a str>,
    pub expires_at: OffsetDateTime,
}

impl Db {
    async fn begin_identity(
        &self,
        user_id: Option<Uuid>,
    ) -> Result<sqlx::Transaction<'static, sqlx::Postgres>, Error> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT set_config('role', 'gremlet_app', true), set_config('gremlet.user_id', $1, true)")
            .bind(user_id.map(|id| id.to_string()).unwrap_or_default())
            .execute(&mut *tx)
            .await?;
        Ok(tx)
    }

    pub async fn credentials(&self, email: &str) -> Result<Option<Credentials>, Error> {
        let mut tx = self.begin_identity(None).await?;
        let row = sqlx::query_as!(
            Credentials,
            r#"
            SELECT id AS user_id, password_hash, disabled_at IS NOT NULL AS "disabled!"
            FROM app_user
            WHERE lower(email) = lower($1)
            "#,
            email,
        )
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(row)
    }

    pub async fn create_session(&self, new: &NewSession<'_>) -> Result<SessionRow, Error> {
        let mut tx = self.begin_identity(None).await?;
        let row = sqlx::query_as!(
            SessionRow,
            r#"
            INSERT INTO client_session (id, user_id, token_hash, kind, client_name, expires_at)
            VALUES ($1, $2, $3, $4, $5, $6)
            RETURNING id, user_id, kind, client_name, created_at, expires_at
            "#,
            new.id,
            new.user_id,
            new.token_hash,
            new.kind,
            new.client_name,
            new.expires_at,
        )
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(row)
    }

    /// The live session a token belongs to, with its user.
    pub async fn live_session(
        &self,
        token_hash: &[u8],
    ) -> Result<Option<(SessionRow, UserRow)>, Error> {
        let mut tx = self.begin_identity(None).await?;
        let row = sqlx::query!(
            r#"
            SELECT
                s.id, s.user_id, s.kind, s.client_name, s.created_at, s.expires_at,
                u.email, u.name, u.is_instance_admin
            FROM client_session s
            JOIN app_user u ON u.id = s.user_id
            WHERE s.token_hash = $1
              AND s.revoked_at IS NULL
              AND s.expires_at > now()
              AND u.disabled_at IS NULL
            "#,
            token_hash,
        )
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(row.map(|row| {
            (
                SessionRow {
                    id: row.id,
                    user_id: row.user_id,
                    kind: row.kind,
                    client_name: row.client_name,
                    created_at: row.created_at,
                    expires_at: row.expires_at,
                },
                UserRow {
                    id: row.user_id,
                    email: row.email,
                    name: row.name,
                    is_instance_admin: row.is_instance_admin,
                },
            )
        }))
    }

    /// Revokes a live session. Returns whether there was one.
    pub async fn revoke_session(&self, token_hash: &[u8]) -> Result<bool, Error> {
        let mut tx = self.begin_identity(None).await?;
        let revoked = sqlx::query!(
            "UPDATE client_session SET revoked_at = now() WHERE token_hash = $1 AND revoked_at IS NULL",
            token_hash,
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();
        tx.commit().await?;
        Ok(revoked > 0)
    }

    /// The organizations a user belongs to, read without choosing one.
    pub async fn memberships(&self, user_id: Uuid) -> Result<Vec<MembershipRow>, Error> {
        let mut tx = self.begin_identity(Some(user_id)).await?;
        let rows = sqlx::query_as!(
            MembershipRow,
            r#"
            SELECT o.id AS org_id, o.slug, o.name, o.issue_prefix, m.id AS member_id, m.role
            FROM member m
            JOIN organization o ON o.id = m.org_id
            WHERE m.user_id = $1 AND m.deactivated_at IS NULL
            ORDER BY o.name, o.id
            "#,
            user_id,
        )
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(rows)
    }
}
