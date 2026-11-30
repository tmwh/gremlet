//! Work that is not a request: creating users, sessions, organizations, and
//! members. Sign-up and onboarding operations will call these; today the tests do.

use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::Error;

pub struct System<'a> {
    pub(crate) pool: &'a PgPool,
}

impl System<'_> {
    pub async fn create_user(&self, id: Uuid, email: &str, name: &str) -> Result<(), Error> {
        sqlx::query!(
            "INSERT INTO app_user (id, email, name) VALUES ($1, $2, $3)",
            id,
            email,
            name,
        )
        .execute(self.pool)
        .await
        .map(drop)
    }

    pub async fn create_session(
        &self,
        id: Uuid,
        user_id: Uuid,
        token_hash: &[u8],
        kind: &str,
        expires_at: OffsetDateTime,
    ) -> Result<(), Error> {
        sqlx::query!(
            r#"
            INSERT INTO client_session (id, user_id, token_hash, kind, expires_at)
            VALUES ($1, $2, $3, $4, $5)
            "#,
            id,
            user_id,
            token_hash,
            kind,
            expires_at,
        )
        .execute(self.pool)
        .await
        .map(drop)
    }

    pub async fn revoke_session(&self, id: Uuid) -> Result<(), Error> {
        sqlx::query!(
            "UPDATE client_session SET revoked_at = now() WHERE id = $1",
            id
        )
        .execute(self.pool)
        .await
        .map(drop)
    }

    pub async fn create_organization(
        &self,
        id: Uuid,
        slug: &str,
        name: &str,
        issue_prefix: &str,
    ) -> Result<(), Error> {
        let mut tx = self.confined(id).await?;
        sqlx::query!(
            "INSERT INTO organization (id, slug, name, issue_prefix) VALUES ($1, $2, $3, $4)",
            id,
            slug,
            name,
            issue_prefix,
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await
    }

    pub async fn add_member(
        &self,
        id: Uuid,
        org_id: Uuid,
        user_id: Uuid,
        role: &str,
    ) -> Result<(), Error> {
        let mut tx = self.confined(org_id).await?;
        sqlx::query!(
            "INSERT INTO member (id, org_id, user_id, role) VALUES ($1, $2, $3, $4)",
            id,
            org_id,
            user_id,
            role,
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await
    }

    async fn confined(
        &self,
        org_id: Uuid,
    ) -> Result<sqlx::Transaction<'static, sqlx::Postgres>, Error> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT set_config('gremlet.org_id', $1, true)")
            .bind(org_id.to_string())
            .execute(&mut *tx)
            .await?;
        Ok(tx)
    }
}
