//! The instance's GitHub App, its installations, and the installation tokens minted for run
//! attempts (GIT-1; architecture sections 10.5 and 14.2).
//!
//! The App and its sealed secrets are instance data, read through [`System`]. An installation
//! belongs to the one organization that connected it and is tenant data. A minted token is
//! recorded without the token.

use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Error, System, Tenant};

/// An instance secret as stored: sealed under the master key it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceSecretRow {
    pub ciphertext: Vec<u8>,
    pub nonce: Vec<u8>,
    pub master_key_id: Vec<u8>,
}

/// The instance's GitHub App. Nothing in it is secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitHubAppRow {
    pub app_id: i64,
    pub slug: String,
    pub name: String,
    pub client_id: String,
    pub html_url: String,
    pub owner_login: String,
    pub created_at: OffsetDateTime,
}

/// A GitHub App to record, with its secrets sealed by the caller.
#[derive(Debug, Clone)]
pub struct NewGitHubApp<'a> {
    pub app_id: i64,
    pub slug: &'a str,
    pub name: &'a str,
    pub client_id: &'a str,
    pub html_url: &'a str,
    pub owner_login: &'a str,
    pub created_by_user_id: Uuid,
    /// By name: the sealed value.
    pub secrets: Vec<(&'a str, InstanceSecretRow)>,
}

/// A single-use state of the manifest or installation flow, as it was issued.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupStateRow {
    pub purpose: String,
    pub org_id: Uuid,
    pub member_id: Uuid,
    pub user_id: Uuid,
    pub expires_at: OffsetDateTime,
}

/// An installation of the App, connected by one organization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitHubInstallationRow {
    pub id: Uuid,
    pub installation_id: i64,
    pub account_login: String,
    pub account_type: String,
    pub repository_selection: String,
    pub connected_by_member_id: Option<Uuid>,
    pub suspended_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
}

/// An installation to connect.
#[derive(Debug, Clone)]
pub struct NewGitHubInstallation<'a> {
    pub id: Uuid,
    pub installation_id: i64,
    pub account_login: &'a str,
    pub account_type: &'a str,
    pub repository_selection: &'a str,
    pub connected_by_member_id: Uuid,
    pub suspended: bool,
}

/// What connecting an installation did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallationClaim {
    /// The organization connected it now, or had connected it before.
    Connected(GitHubInstallationRow),
    /// Another organization of the instance connected it.
    OtherOrganization,
}

/// An installation token minted for a run attempt. Never the token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitCredentialGrantRow {
    pub run_id: Uuid,
    pub attempt: i32,
    pub repository_id: Uuid,
    pub installation_id: Uuid,
    pub permission: String,
    pub expires_at: OffsetDateTime,
    pub created_at: OffsetDateTime,
}

/// A minted token to record.
#[derive(Debug, Clone)]
pub struct NewGitCredentialGrant<'a> {
    pub run_id: Uuid,
    pub attempt: i32,
    pub repository_id: Uuid,
    pub installation_id: Uuid,
    pub permission: &'a str,
    pub expires_at: OffsetDateTime,
}

impl System<'_> {
    /// One instance secret, sealed.
    pub async fn instance_secret(&self, name: &str) -> Result<Option<InstanceSecretRow>, Error> {
        sqlx::query_as!(
            InstanceSecretRow,
            "SELECT ciphertext, nonce, master_key_id FROM instance_secret WHERE name = $1",
            name,
        )
        .fetch_optional(self.pool)
        .await
    }

    /// The instance's GitHub App, if one was created.
    pub async fn github_app(&self) -> Result<Option<GitHubAppRow>, Error> {
        sqlx::query_as!(
            GitHubAppRow,
            r#"
            SELECT app_id, slug, name, client_id, html_url, owner_login, created_at
            FROM github_app
            "#,
        )
        .fetch_optional(self.pool)
        .await
    }

    /// Records the instance's GitHub App and its sealed secrets in one transaction. False when
    /// the instance already has an App: nothing is changed then.
    pub async fn create_github_app(&self, app: &NewGitHubApp<'_>) -> Result<bool, Error> {
        let mut tx = self.pool.begin().await?;
        let created = sqlx::query!(
            r#"
            INSERT INTO github_app (app_id, slug, name, client_id, html_url, owner_login,
                created_by_user_id)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            ON CONFLICT (singleton) DO NOTHING
            "#,
            app.app_id,
            app.slug,
            app.name,
            app.client_id,
            app.html_url,
            app.owner_login,
            app.created_by_user_id,
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if created == 0 {
            let _ = tx.rollback().await;
            return Ok(false);
        }
        for (name, sealed) in &app.secrets {
            sqlx::query!(
                r#"
                INSERT INTO instance_secret (name, ciphertext, nonce, master_key_id)
                VALUES ($1, $2, $3, $4)
                ON CONFLICT (name) DO UPDATE SET ciphertext = EXCLUDED.ciphertext,
                    nonce = EXCLUDED.nonce, master_key_id = EXCLUDED.master_key_id,
                    updated_at = now()
                "#,
                name,
                sealed.ciphertext,
                sealed.nonce,
                sealed.master_key_id,
            )
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(true)
    }

    /// Stores the hash of a new single-use state, and drops expired ones.
    pub async fn insert_github_setup_state(
        &self,
        state_hash: &[u8],
        state: &SetupStateRow,
    ) -> Result<(), Error> {
        sqlx::query!("DELETE FROM github_setup_state WHERE expires_at < now()")
            .execute(self.pool)
            .await?;
        sqlx::query!(
            r#"
            INSERT INTO github_setup_state (state_hash, purpose, org_id, member_id, user_id,
                expires_at)
            VALUES ($1, $2, $3, $4, $5, $6)
            "#,
            state_hash,
            state.purpose,
            state.org_id,
            state.member_id,
            state.user_id,
            state.expires_at,
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Takes a state for one purpose: it can be taken once, and only before it expires.
    pub async fn take_github_setup_state(
        &self,
        state_hash: &[u8],
        purpose: &str,
    ) -> Result<Option<SetupStateRow>, Error> {
        sqlx::query_as!(
            SetupStateRow,
            r#"
            DELETE FROM github_setup_state
            WHERE state_hash = $1 AND purpose = $2 AND expires_at > now()
            RETURNING purpose, org_id, member_id, user_id, expires_at
            "#,
            state_hash,
            purpose,
        )
        .fetch_optional(self.pool)
        .await
    }
}

impl Tenant {
    /// The instance's GitHub App, as any organization sees it.
    pub async fn github_app(&mut self) -> Result<Option<GitHubAppRow>, Error> {
        sqlx::query_as!(
            GitHubAppRow,
            r#"
            SELECT app_id, slug, name, client_id, html_url, owner_login, created_at
            FROM github_app
            "#,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Whether the person administers the instance.
    pub async fn is_instance_admin(&mut self, user_id: Uuid) -> Result<bool, Error> {
        Ok(sqlx::query_scalar!(
            "SELECT is_instance_admin FROM app_user WHERE id = $1",
            user_id,
        )
        .fetch_optional(self.conn())
        .await?
        .unwrap_or(false))
    }

    /// Connects an installation to this organization, or refreshes what it records when this
    /// organization connected it before. An installation another organization connected stays
    /// theirs.
    pub async fn claim_github_installation(
        &mut self,
        installation: &NewGitHubInstallation<'_>,
    ) -> Result<InstallationClaim, Error> {
        let org_id = self.org_id;
        let suspended_at = installation.suspended.then(OffsetDateTime::now_utc);
        let inserted = sqlx::query!(
            r#"
            INSERT INTO github_installation (id, org_id, installation_id, account_login,
                account_type, repository_selection, connected_by_member_id, suspended_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            ON CONFLICT (installation_id) DO NOTHING
            "#,
            installation.id,
            org_id,
            installation.installation_id,
            installation.account_login,
            installation.account_type,
            installation.repository_selection,
            installation.connected_by_member_id,
            suspended_at,
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        if inserted == 0 {
            let updated = sqlx::query!(
                r#"
                UPDATE github_installation
                SET account_login = $2, account_type = $3, repository_selection = $4,
                    suspended_at = $5, updated_at = now()
                WHERE installation_id = $1
                "#,
                installation.installation_id,
                installation.account_login,
                installation.account_type,
                installation.repository_selection,
                suspended_at,
            )
            .execute(self.conn())
            .await?
            .rows_affected();
            if updated == 0 {
                return Ok(InstallationClaim::OtherOrganization);
            }
        }
        let row = self
            .github_installation_by_number(installation.installation_id)
            .await?
            .ok_or(Error::RowNotFound)?;
        Ok(InstallationClaim::Connected(row))
    }

    /// The organization's installations, oldest first.
    pub async fn github_installations(&mut self) -> Result<Vec<GitHubInstallationRow>, Error> {
        sqlx::query_as!(
            GitHubInstallationRow,
            r#"
            SELECT id, installation_id, account_login, account_type, repository_selection,
                connected_by_member_id, suspended_at, created_at
            FROM github_installation ORDER BY created_at, id
            "#,
        )
        .fetch_all(self.conn())
        .await
    }

    /// One installation of the organization, by its id in Gremlet.
    pub async fn github_installation(
        &mut self,
        id: Uuid,
    ) -> Result<Option<GitHubInstallationRow>, Error> {
        sqlx::query_as!(
            GitHubInstallationRow,
            r#"
            SELECT id, installation_id, account_login, account_type, repository_selection,
                connected_by_member_id, suspended_at, created_at
            FROM github_installation WHERE id = $1
            "#,
            id,
        )
        .fetch_optional(self.conn())
        .await
    }

    async fn github_installation_by_number(
        &mut self,
        installation_id: i64,
    ) -> Result<Option<GitHubInstallationRow>, Error> {
        sqlx::query_as!(
            GitHubInstallationRow,
            r#"
            SELECT id, installation_id, account_login, account_type, repository_selection,
                connected_by_member_id, suspended_at, created_at
            FROM github_installation WHERE installation_id = $1
            "#,
            installation_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// The organization's installation on a GitHub account, by the account's login in any case.
    pub async fn github_installation_for_account(
        &mut self,
        account_login: &str,
    ) -> Result<Option<GitHubInstallationRow>, Error> {
        sqlx::query_as!(
            GitHubInstallationRow,
            r#"
            SELECT id, installation_id, account_login, account_type, repository_selection,
                connected_by_member_id, suspended_at, created_at
            FROM github_installation WHERE lower(account_login) = lower($1)
            "#,
            account_login,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// A member's name and email address, as their commits name them (section 14.3).
    pub async fn member_identity(
        &mut self,
        member_id: Uuid,
    ) -> Result<Option<(String, String)>, Error> {
        Ok(sqlx::query!(
            r#"
            SELECT u.name, u.email FROM member m JOIN app_user u ON u.id = m.user_id
            WHERE m.id = $1
            "#,
            member_id,
        )
        .fetch_optional(self.conn())
        .await?
        .map(|row| (row.name, row.email)))
    }

    /// Records a minted installation token, without the token.
    pub async fn insert_git_credential_grant(
        &mut self,
        grant: &NewGitCredentialGrant<'_>,
    ) -> Result<(), Error> {
        let org_id = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO git_credential_grant (id, org_id, run_id, attempt, repository_id,
                installation_id, permission, expires_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            "#,
            Uuid::now_v7(),
            org_id,
            grant.run_id,
            grant.attempt,
            grant.repository_id,
            grant.installation_id,
            grant.permission,
            grant.expires_at,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// The tokens minted for one run, oldest first.
    pub async fn git_credential_grants(
        &mut self,
        run_id: Uuid,
    ) -> Result<Vec<GitCredentialGrantRow>, Error> {
        sqlx::query_as!(
            GitCredentialGrantRow,
            r#"
            SELECT run_id, attempt, repository_id, installation_id, permission, expires_at,
                created_at
            FROM git_credential_grant WHERE run_id = $1 ORDER BY created_at, id
            "#,
            run_id,
        )
        .fetch_all(self.conn())
        .await
    }
}
