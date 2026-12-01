use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Error, System, Tenant};

/// One version of an organization's data key, wrapped under the master key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrganizationKeyRow {
    pub version: i32,
    pub wrapped_key: Vec<u8>,
    pub nonce: Vec<u8>,
    pub master_key_id: Vec<u8>,
}

pub struct NewOrganizationKey<'a> {
    pub version: i32,
    pub wrapped_key: &'a [u8],
    pub nonce: &'a [u8],
    pub master_key_id: &'a [u8],
}

/// Where a secret applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecretScope {
    Organization,
    Project(Uuid),
    Member(Uuid),
    Issue(Uuid),
}

impl SecretScope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Organization => "organization",
            Self::Project(_) => "project",
            Self::Member(_) => "member",
            Self::Issue(_) => "issue",
        }
    }

    /// The project, member, and issue columns.
    fn columns(self) -> (Option<Uuid>, Option<Uuid>, Option<Uuid>) {
        match self {
            Self::Organization => (None, None, None),
            Self::Project(id) => (Some(id), None, None),
            Self::Member(id) => (None, Some(id), None),
            Self::Issue(id) => (None, None, Some(id)),
        }
    }
}

/// A secret's name and metadata. Never its value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecretRow {
    pub id: Uuid,
    pub scope: String,
    pub project_id: Option<Uuid>,
    pub member_id: Option<Uuid>,
    pub issue_id: Option<Uuid>,
    pub name: String,
    pub key_version: i32,
    pub created_by_member_id: Option<Uuid>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    pub last_used_at: Option<OffsetDateTime>,
}

/// A secret with its sealed value, for the code that opens it.
#[derive(Clone, PartialEq, Eq)]
pub struct SealedSecretRow {
    pub id: Uuid,
    pub scope: String,
    pub project_id: Option<Uuid>,
    pub member_id: Option<Uuid>,
    pub issue_id: Option<Uuid>,
    pub name: String,
    pub ciphertext: Vec<u8>,
    pub nonce: Vec<u8>,
    pub key_version: i32,
}

impl std::fmt::Debug for SealedSecretRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SealedSecretRow")
            .field("id", &self.id)
            .field("scope", &self.scope)
            .field("name", &self.name)
            .field("key_version", &self.key_version)
            .finish_non_exhaustive()
    }
}

pub struct NewSecret<'a> {
    pub id: Uuid,
    pub scope: SecretScope,
    pub name: &'a str,
    pub ciphertext: &'a [u8],
    pub nonce: &'a [u8],
    pub key_version: i32,
    pub created_by_member_id: Option<Uuid>,
}

/// How the master key the server started with compares with the database's record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MasterKeyCheck {
    /// The database had no record; this key is now recorded.
    Recorded,
    Matches,
    Differs,
}

impl Tenant {
    /// Every version of the organization's data key, oldest first.
    pub async fn organization_keys(&mut self) -> Result<Vec<OrganizationKeyRow>, Error> {
        let org = self.org_id;
        sqlx::query_as!(
            OrganizationKeyRow,
            "SELECT version, wrapped_key, nonce, master_key_id FROM organization_key WHERE org_id = $1 ORDER BY version",
            org,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Stores a data key version unless that version exists. Returns whether it was stored.
    pub async fn insert_organization_key(
        &mut self,
        key: &NewOrganizationKey<'_>,
    ) -> Result<bool, Error> {
        let org = self.org_id;
        let inserted = sqlx::query!(
            r#"
            INSERT INTO organization_key (org_id, version, wrapped_key, nonce, master_key_id)
            VALUES ($1, $2, $3, $4, $5)
            ON CONFLICT (org_id, version) DO NOTHING
            "#,
            org,
            key.version,
            key.wrapped_key,
            key.nonce,
            key.master_key_id,
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        Ok(inserted > 0)
    }

    /// The secret with this name in this scope, locked for the rest of the transaction.
    pub async fn lock_secret(
        &mut self,
        scope: SecretScope,
        name: &str,
    ) -> Result<Option<SecretRow>, Error> {
        let org = self.org_id;
        let (project_id, member_id, issue_id) = scope.columns();
        sqlx::query_as!(
            SecretRow,
            r#"
            SELECT id, scope, project_id, member_id, issue_id, name, key_version,
                created_by_member_id, created_at, updated_at, last_used_at
            FROM secret
            WHERE org_id = $1 AND scope = $2 AND name = $3
              AND project_id IS NOT DISTINCT FROM $4
              AND member_id IS NOT DISTINCT FROM $5
              AND issue_id IS NOT DISTINCT FROM $6
            FOR UPDATE
            "#,
            org,
            scope.as_str(),
            name,
            project_id,
            member_id,
            issue_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    pub async fn insert_secret(&mut self, secret: &NewSecret<'_>) -> Result<SecretRow, Error> {
        let org = self.org_id;
        let (project_id, member_id, issue_id) = secret.scope.columns();
        sqlx::query_as!(
            SecretRow,
            r#"
            INSERT INTO secret (id, org_id, scope, project_id, member_id, issue_id, name,
                ciphertext, nonce, key_version, created_by_member_id)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
            RETURNING id, scope, project_id, member_id, issue_id, name, key_version,
                created_by_member_id, created_at, updated_at, last_used_at
            "#,
            secret.id,
            org,
            secret.scope.as_str(),
            project_id,
            member_id,
            issue_id,
            secret.name,
            secret.ciphertext,
            secret.nonce,
            secret.key_version,
            secret.created_by_member_id,
        )
        .fetch_one(self.conn())
        .await
    }

    /// Replaces a secret's sealed value. `changed` says whether a person changed it,
    /// which moves updated_at; a re-encryption under a new key version does not.
    pub async fn update_secret_value(
        &mut self,
        id: Uuid,
        ciphertext: &[u8],
        nonce: &[u8],
        key_version: i32,
        changed: bool,
    ) -> Result<Option<SecretRow>, Error> {
        let org = self.org_id;
        sqlx::query_as!(
            SecretRow,
            r#"
            UPDATE secret
            SET ciphertext = $3, nonce = $4, key_version = $5,
                updated_at = CASE WHEN $6 THEN now() ELSE updated_at END
            WHERE org_id = $1 AND id = $2
            RETURNING id, scope, project_id, member_id, issue_id, name, key_version,
                created_by_member_id, created_at, updated_at, last_used_at
            "#,
            org,
            id,
            ciphertext,
            nonce,
            key_version,
            changed,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// The secrets of one scope, by name.
    pub async fn list_secrets(&mut self, scope: SecretScope) -> Result<Vec<SecretRow>, Error> {
        let org = self.org_id;
        let (project_id, member_id, issue_id) = scope.columns();
        sqlx::query_as!(
            SecretRow,
            r#"
            SELECT id, scope, project_id, member_id, issue_id, name, key_version,
                created_by_member_id, created_at, updated_at, last_used_at
            FROM secret
            WHERE org_id = $1 AND scope = $2
              AND project_id IS NOT DISTINCT FROM $3
              AND member_id IS NOT DISTINCT FROM $4
              AND issue_id IS NOT DISTINCT FROM $5
              AND NOT EXISTS (SELECT 1 FROM organization_harness_key k WHERE k.secret_id = secret.id)
            ORDER BY name
            "#,
            org,
            scope.as_str(),
            project_id,
            member_id,
            issue_id,
        )
        .fetch_all(self.conn())
        .await
    }

    pub async fn delete_secret(
        &mut self,
        scope: SecretScope,
        name: &str,
    ) -> Result<Option<SecretRow>, Error> {
        let org = self.org_id;
        let (project_id, member_id, issue_id) = scope.columns();
        sqlx::query_as!(
            SecretRow,
            r#"
            DELETE FROM secret
            WHERE org_id = $1 AND scope = $2 AND name = $3
              AND project_id IS NOT DISTINCT FROM $4
              AND member_id IS NOT DISTINCT FROM $5
              AND issue_id IS NOT DISTINCT FROM $6
              AND NOT EXISTS (SELECT 1 FROM organization_harness_key k WHERE k.secret_id = secret.id)
            RETURNING id, scope, project_id, member_id, issue_id, name, key_version,
                created_by_member_id, created_at, updated_at, last_used_at
            "#,
            org,
            scope.as_str(),
            name,
            project_id,
            member_id,
            issue_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// The sealed secrets an attempt may receive: the organization's, the project's, the
    /// responsible member's, and the issue's. Marks them used. The organization's key for a
    /// harness is not among them: it reaches a run only as its credential.
    pub async fn secrets_in_scope(
        &mut self,
        project_id: Uuid,
        member_id: Uuid,
        issue_id: Uuid,
    ) -> Result<Vec<SealedSecretRow>, Error> {
        let org = self.org_id;
        sqlx::query_as!(
            SealedSecretRow,
            r#"
            UPDATE secret SET last_used_at = now()
            WHERE org_id = $1 AND (
                scope = 'organization'
                OR (scope = 'project' AND project_id = $2)
                OR (scope = 'member' AND member_id = $3)
                OR (scope = 'issue' AND issue_id = $4)
            )
            AND NOT EXISTS (SELECT 1 FROM organization_harness_key k WHERE k.secret_id = secret.id)
            RETURNING id, scope, project_id, member_id, issue_id, name, ciphertext, nonce,
                key_version
            "#,
            org,
            project_id,
            member_id,
            issue_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The project and responsible member of an issue, which decide the secrets its runs see.
    pub async fn secret_scope_of_issue(
        &mut self,
        issue_id: Uuid,
    ) -> Result<Option<(Uuid, Uuid)>, Error> {
        let org = self.org_id;
        Ok(sqlx::query!(
            "SELECT project_id, responsible_member_id FROM issue WHERE org_id = $1 AND id = $2",
            org,
            issue_id,
        )
        .fetch_optional(self.conn())
        .await?
        .map(|row| (row.project_id, row.responsible_member_id)))
    }

    /// The sealed API key of one of the organization's harness keys, marked used (D67).
    pub async fn sealed_harness_key(
        &mut self,
        key_id: Uuid,
    ) -> Result<Option<SealedSecretRow>, Error> {
        let org = self.org_id;
        sqlx::query_as!(
            SealedSecretRow,
            r#"
            UPDATE secret SET last_used_at = now()
            FROM organization_harness_key k
            WHERE secret.org_id = $1 AND k.id = $2 AND k.secret_id = secret.id
            RETURNING secret.id, secret.scope, secret.project_id, secret.member_id,
                secret.issue_id, secret.name, secret.ciphertext, secret.nonce, secret.key_version
            "#,
            org,
            key_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Every sealed secret of the organization, locked, for re-encryption.
    pub async fn lock_all_secrets(&mut self) -> Result<Vec<SealedSecretRow>, Error> {
        let org = self.org_id;
        sqlx::query_as!(
            SealedSecretRow,
            r#"
            SELECT id, scope, project_id, member_id, issue_id, name, ciphertext, nonce,
                key_version
            FROM secret WHERE org_id = $1 ORDER BY id FOR UPDATE
            "#,
            org,
        )
        .fetch_all(self.conn())
        .await
    }
}

impl System<'_> {
    /// Records the master key's id if the database has none, and compares it otherwise.
    pub async fn check_master_key(&self, key_id: &[u8]) -> Result<MasterKeyCheck, Error> {
        let recorded = sqlx::query!(
            "INSERT INTO master_key_check (key_id) VALUES ($1) ON CONFLICT (singleton) DO NOTHING",
            key_id,
        )
        .execute(self.pool)
        .await?
        .rows_affected();
        if recorded > 0 {
            return Ok(MasterKeyCheck::Recorded);
        }
        let stored = sqlx::query_scalar!("SELECT key_id FROM master_key_check")
            .fetch_one(self.pool)
            .await?;
        Ok(if stored == key_id {
            MasterKeyCheck::Matches
        } else {
            MasterKeyCheck::Differs
        })
    }
}
