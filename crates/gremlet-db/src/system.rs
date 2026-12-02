//! Work that is not a request: creating users, sessions, organizations, and
//! members. Sign-up and onboarding operations will call these; today the tests do.

use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::Error;

/// The first administrator and their organization, created by first-run setup.
#[derive(Debug, Clone)]
pub struct FirstAdministrator<'a> {
    pub code_hash: &'a [u8],
    pub user_id: Uuid,
    pub email: &'a str,
    pub name: &'a str,
    pub password_hash: &'a str,
    pub org_id: Uuid,
    pub org_slug: &'a str,
    pub org_name: &'a str,
    pub issue_prefix: &'a str,
    pub member_id: Uuid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupOutcome {
    Done,
    AlreadyDone,
    WrongCode,
}

pub struct System<'a> {
    pub(crate) pool: &'a PgPool,
}

impl System<'_> {
    /// Whether the instance still waits for its first administrator.
    pub async fn setup_required(&self) -> Result<bool, Error> {
        sqlx::query_scalar!(r#"SELECT NOT EXISTS (SELECT 1 FROM app_user) AS "required!""#)
            .fetch_one(self.pool)
            .await
    }

    /// Stores the hash of a new setup code, replacing any earlier one, while no
    /// user exists. Returns whether it was stored.
    pub async fn store_setup_code(&self, code_hash: &[u8]) -> Result<bool, Error> {
        let mut tx = self.pool.begin().await?;
        sqlx::query!("SELECT pg_advisory_xact_lock(hashtextextended('gremlet.instance_setup', 0))")
            .execute(&mut *tx)
            .await?;
        let stored = sqlx::query!(
            r#"
            INSERT INTO instance_setup (code_hash)
            SELECT $1 WHERE NOT EXISTS (SELECT 1 FROM app_user)
            ON CONFLICT (singleton) DO UPDATE SET code_hash = excluded.code_hash, created_at = now()
            "#,
            code_hash,
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();
        tx.commit().await?;
        Ok(stored > 0)
    }

    /// Creates the first administrator, their organization, and their membership,
    /// in one transaction, if the code matches and no user exists yet. The code is
    /// used up.
    pub async fn complete_setup(
        &self,
        first: &FirstAdministrator<'_>,
    ) -> Result<SetupOutcome, Error> {
        let mut tx = self.pool.begin().await?;
        sqlx::query!("SELECT pg_advisory_xact_lock(hashtextextended('gremlet.instance_setup', 0))")
            .execute(&mut *tx)
            .await?;
        let users_exist =
            sqlx::query_scalar!(r#"SELECT EXISTS (SELECT 1 FROM app_user) AS "exists!""#)
                .fetch_one(&mut *tx)
                .await?;
        if users_exist {
            let _ = tx.rollback().await;
            return Ok(SetupOutcome::AlreadyDone);
        }
        let stored = sqlx::query_scalar!("SELECT code_hash FROM instance_setup")
            .fetch_optional(&mut *tx)
            .await?;
        if stored.as_deref() != Some(first.code_hash) {
            let _ = tx.rollback().await;
            return Ok(SetupOutcome::WrongCode);
        }
        sqlx::query!(
            r#"
            INSERT INTO app_user (id, email, name, password_hash, is_instance_admin)
            VALUES ($1, $2, $3, $4, true)
            "#,
            first.user_id,
            first.email,
            first.name,
            first.password_hash,
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query("SELECT set_config('gremlet.org_id', $1, true)")
            .bind(first.org_id.to_string())
            .execute(&mut *tx)
            .await?;
        sqlx::query!(
            "INSERT INTO organization (id, slug, name, issue_prefix) VALUES ($1, $2, $3, $4)",
            first.org_id,
            first.org_slug,
            first.org_name,
            first.issue_prefix,
        )
        .execute(&mut *tx)
        .await?;
        insert_default_project(&mut tx, first.org_id, first.org_name, first.issue_prefix).await?;
        sqlx::query!(
            "INSERT INTO member (id, org_id, user_id, role) VALUES ($1, $2, $3, 'owner')",
            first.member_id,
            first.org_id,
            first.user_id,
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!("DELETE FROM instance_setup")
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(SetupOutcome::Done)
    }

    pub async fn create_user(
        &self,
        id: Uuid,
        email: &str,
        name: &str,
        password_hash: Option<&str>,
    ) -> Result<(), Error> {
        sqlx::query!(
            "INSERT INTO app_user (id, email, name, password_hash) VALUES ($1, $2, $3, $4)",
            id,
            email,
            name,
            password_hash,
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
        insert_default_project(&mut tx, id, name, issue_prefix).await?;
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

/// The project every organization starts with: its issue prefix is the key, so a new
/// organization can file issues at once.
async fn insert_default_project(
    conn: &mut sqlx::PgConnection,
    org_id: Uuid,
    name: &str,
    key: &str,
) -> Result<(), Error> {
    let id = Uuid::now_v7();
    sqlx::query!(
        "INSERT INTO project (id, org_id, key, name) VALUES ($1, $2, $3, $4)",
        id,
        org_id,
        key,
        name,
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "INSERT INTO project_key (id, org_id, project_id, key) VALUES ($1, $2, $3, $4)",
        Uuid::now_v7(),
        org_id,
        id,
        key,
    )
    .execute(conn)
    .await
    .map(drop)
}
