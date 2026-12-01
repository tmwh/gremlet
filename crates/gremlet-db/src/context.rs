//! Context rules (architecture section 20.3): rules and memory entries with their immutable
//! versions, the candidates the compiler reads, and the compiled bundles runs record.
//!
//! Reads that hide rules take a [`RuleViewer`]: organization rules are visible to every
//! member, project and team rules follow the visibility of their project and team, and a
//! member's own rules are visible to that member only.

use serde_json::Value;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Error, Sight, Tenant};

/// A rule with one of its versions: the current one unless a read asked for another.
#[derive(Debug, Clone, PartialEq)]
pub struct RuleRow {
    pub id: Uuid,
    pub kind: String,
    pub owner_type: String,
    pub project_id: Option<Uuid>,
    pub team_id: Option<Uuid>,
    pub member_id: Option<Uuid>,
    pub key: String,
    pub source: String,
    pub current_version: i32,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    pub archived_at: Option<OffsetDateTime>,
    pub version: i32,
    pub description: String,
    pub selector: Value,
    pub load_mode: String,
    pub enabled: bool,
    pub body: String,
    pub restored_from_version: Option<i32>,
    pub author_member_id: Option<Uuid>,
    pub author_run_id: Option<Uuid>,
    /// A repository rule's repository and file (section 20.3); none for a platform rule.
    pub project_repository_id: Option<Uuid>,
    pub path: Option<String>,
    /// The default-branch commit a repository rule's version was read at.
    pub source_commit: Option<String>,
    pub version_created_at: OffsetDateTime,
}

/// Who reads: owners and admins see private projects and teams; a member sees their own rules.
#[derive(Debug, Clone)]
pub struct RuleViewer {
    pub member_id: Uuid,
    pub sight: Sight,
}

/// The owner a rule belongs to, as stored.
#[derive(Debug, Clone, Copy)]
pub struct RuleOwner<'a> {
    pub owner_type: &'a str,
    pub project_id: Option<Uuid>,
    pub team_id: Option<Uuid>,
    pub member_id: Option<Uuid>,
}

/// The content of a version.
#[derive(Debug, Clone)]
pub struct NewRuleVersion<'a> {
    pub description: &'a str,
    pub selector: &'a Value,
    pub load_mode: &'a str,
    pub enabled: bool,
    pub body: &'a str,
    pub restored_from_version: Option<i32>,
    /// The member who wrote it, or for a team's write the run's responsible member.
    pub author_member_id: Uuid,
    /// The run whose team wrote it; none for a person's write.
    pub author_run_id: Option<Uuid>,
}

/// Which rules a list returns, besides what the viewer may see.
#[derive(Debug, Clone, Default)]
pub struct RuleFilter {
    pub kind: Option<String>,
    pub owner_type: Option<String>,
    pub project_id: Option<Uuid>,
    pub team_id: Option<Uuid>,
    pub member_id: Option<Uuid>,
    pub include_archived: bool,
}

impl Tenant {
    /// A rule the viewer may see, with its current version or the one asked for.
    pub async fn get_rule(
        &mut self,
        id: Uuid,
        version: Option<i32>,
        viewer: &RuleViewer,
    ) -> Result<Option<RuleRow>, Error> {
        sqlx::query_as!(
            RuleRow,
            r#"
            SELECT i.id, i.kind, i.owner_type, i.project_id, i.team_id, i.member_id, i.key,
                i.source, i.current_version, i.created_at, i.updated_at, i.archived_at,
                v.version, v.description, v.selector, v.load_mode, v.enabled, v.body,
                v.restored_from_version, v.author_member_id, v.author_run_id,
                i.project_repository_id, i.path, v.source_commit,
                v.created_at AS version_created_at
            FROM context_item i
            JOIN context_item_version v ON v.item_id = i.id AND v.version = coalesce($2, i.current_version)
            WHERE i.id = $1
              AND (i.owner_type = 'organization'
                OR (i.owner_type = 'project' AND ($3 OR i.project_id = ANY($5) OR EXISTS (
                    SELECT 1 FROM project p WHERE p.id = i.project_id AND p.visibility = 'organization')))
                OR (i.owner_type = 'team' AND ($3 OR EXISTS (
                    SELECT 1 FROM team t JOIN project p ON p.id = t.project_id
                    WHERE t.id = i.team_id
                      AND (t.visibility = 'organization' OR t.id = ANY($6))
                      AND (p.visibility = 'organization' OR p.id = ANY($5)))))
                OR (i.owner_type = 'member' AND i.member_id = $4))
            "#,
            id,
            version,
            viewer.sight.all,
            viewer.member_id,
            &viewer.sight.projects,
            &viewer.sight.teams,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Rules the viewer may see with their current versions, by id, after a keyset cursor.
    pub async fn list_rules(
        &mut self,
        filter: &RuleFilter,
        viewer: &RuleViewer,
        before: Option<Uuid>,
        limit: i64,
    ) -> Result<Vec<RuleRow>, Error> {
        sqlx::query_as!(
            RuleRow,
            r#"
            SELECT i.id, i.kind, i.owner_type, i.project_id, i.team_id, i.member_id, i.key,
                i.source, i.current_version, i.created_at, i.updated_at, i.archived_at,
                v.version, v.description, v.selector, v.load_mode, v.enabled, v.body,
                v.restored_from_version, v.author_member_id, v.author_run_id,
                i.project_repository_id, i.path, v.source_commit,
                v.created_at AS version_created_at
            FROM context_item i
            JOIN context_item_version v ON v.item_id = i.id AND v.version = i.current_version
            WHERE (i.owner_type = 'organization'
                OR (i.owner_type = 'project' AND ($1 OR i.project_id = ANY($11) OR EXISTS (
                    SELECT 1 FROM project p WHERE p.id = i.project_id AND p.visibility = 'organization')))
                OR (i.owner_type = 'team' AND ($1 OR EXISTS (
                    SELECT 1 FROM team t JOIN project p ON p.id = t.project_id
                    WHERE t.id = i.team_id
                      AND (t.visibility = 'organization' OR t.id = ANY($12))
                      AND (p.visibility = 'organization' OR p.id = ANY($11)))))
                OR (i.owner_type = 'member' AND i.member_id = $2))
              AND ($3::text IS NULL OR i.kind = $3)
              AND ($4::text IS NULL OR i.owner_type = $4)
              AND ($5::uuid IS NULL OR i.project_id = $5)
              AND ($6::uuid IS NULL OR i.team_id = $6)
              AND ($7::uuid IS NULL OR i.member_id = $7)
              AND ($8 OR i.archived_at IS NULL)
              AND ($9::uuid IS NULL OR i.id < $9)
            ORDER BY i.id DESC
            LIMIT $10
            "#,
            viewer.sight.all,
            viewer.member_id,
            filter.kind,
            filter.owner_type,
            filter.project_id,
            filter.team_id,
            filter.member_id,
            filter.include_archived,
            before,
            limit,
            &viewer.sight.projects,
            &viewer.sight.teams,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The item of a key at an owner, locked for a new version, archived or not.
    pub async fn lock_rule_by_key(
        &mut self,
        owner: RuleOwner<'_>,
        kind: &str,
        key: &str,
    ) -> Result<Option<RuleRow>, Error> {
        sqlx::query_as!(
            RuleRow,
            r#"
            SELECT i.id, i.kind, i.owner_type, i.project_id, i.team_id, i.member_id, i.key,
                i.source, i.current_version, i.created_at, i.updated_at, i.archived_at,
                v.version, v.description, v.selector, v.load_mode, v.enabled, v.body,
                v.restored_from_version, v.author_member_id, v.author_run_id,
                i.project_repository_id, i.path, v.source_commit,
                v.created_at AS version_created_at
            FROM context_item i
            JOIN context_item_version v ON v.item_id = i.id AND v.version = i.current_version
            WHERE i.owner_type = $1
              AND i.project_id IS NOT DISTINCT FROM $2
              AND i.team_id IS NOT DISTINCT FROM $3
              AND i.member_id IS NOT DISTINCT FROM $4
              AND i.kind = $5 AND i.key = $6 AND i.source = 'platform'
            FOR UPDATE OF i
            "#,
            owner.owner_type,
            owner.project_id,
            owner.team_id,
            owner.member_id,
            kind,
            key,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// The item of a key at an owner, archived or not, without a lock.
    pub async fn rule_id_by_key(
        &mut self,
        owner: RuleOwner<'_>,
        kind: &str,
        key: &str,
    ) -> Result<Option<Uuid>, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT id FROM context_item
            WHERE owner_type = $1
              AND project_id IS NOT DISTINCT FROM $2
              AND team_id IS NOT DISTINCT FROM $3
              AND member_id IS NOT DISTINCT FROM $4
              AND kind = $5 AND key = $6 AND source = 'platform'
            "#,
            owner.owner_type,
            owner.project_id,
            owner.team_id,
            owner.member_id,
            kind,
            key,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// A rule with its current version, locked for a new version, whoever may see it.
    pub async fn lock_rule(&mut self, id: Uuid) -> Result<Option<RuleRow>, Error> {
        sqlx::query_as!(
            RuleRow,
            r#"
            SELECT i.id, i.kind, i.owner_type, i.project_id, i.team_id, i.member_id, i.key,
                i.source, i.current_version, i.created_at, i.updated_at, i.archived_at,
                v.version, v.description, v.selector, v.load_mode, v.enabled, v.body,
                v.restored_from_version, v.author_member_id, v.author_run_id,
                i.project_repository_id, i.path, v.source_commit,
                v.created_at AS version_created_at
            FROM context_item i
            JOIN context_item_version v ON v.item_id = i.id AND v.version = i.current_version
            WHERE i.id = $1
            FOR UPDATE OF i
            "#,
            id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Stores a new item with its first version.
    pub async fn insert_rule(
        &mut self,
        id: Uuid,
        kind: &str,
        owner: RuleOwner<'_>,
        key: &str,
        version: &NewRuleVersion<'_>,
    ) -> Result<(), Error> {
        let org_id = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO context_item (id, org_id, kind, owner_type, project_id, team_id, member_id, key)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            "#,
            id,
            org_id,
            kind,
            owner.owner_type,
            owner.project_id,
            owner.team_id,
            owner.member_id,
            key,
        )
        .execute(self.conn())
        .await?;
        self.insert_rule_version(id, 1, version).await
    }

    /// Adds the next version of an item, makes it current, and restores an archived item.
    pub async fn add_rule_version(
        &mut self,
        id: Uuid,
        version: &NewRuleVersion<'_>,
    ) -> Result<(), Error> {
        let next = sqlx::query_scalar!(
            r#"
            UPDATE context_item
            SET current_version = current_version + 1, archived_at = NULL, updated_at = now()
            WHERE id = $1
            RETURNING current_version
            "#,
            id,
        )
        .fetch_one(self.conn())
        .await?;
        self.insert_rule_version(id, next, version).await
    }

    async fn insert_rule_version(
        &mut self,
        id: Uuid,
        number: i32,
        version: &NewRuleVersion<'_>,
    ) -> Result<(), Error> {
        let org_id = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO context_item_version (org_id, item_id, version, description, selector,
                load_mode, enabled, body, restored_from_version, author_member_id, author_run_id)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
            "#,
            org_id,
            id,
            number,
            version.description,
            version.selector,
            version.load_mode,
            version.enabled,
            version.body,
            version.restored_from_version,
            version.author_member_id,
            version.author_run_id,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Locks a team against concurrent memory writes and counts its active memory entries,
    /// for the limit on entries per team (section 20.9).
    pub async fn lock_team_memory(&mut self, team_id: Uuid) -> Result<i64, Error> {
        sqlx::query!(
            "SELECT id FROM team WHERE id = $1 FOR NO KEY UPDATE",
            team_id
        )
        .fetch_optional(self.conn())
        .await?;
        sqlx::query_scalar!(
            r#"
            SELECT count(*) AS "count!" FROM context_item
            WHERE team_id = $1 AND kind = 'memory' AND archived_at IS NULL
            "#,
            team_id,
        )
        .fetch_one(self.conn())
        .await
    }

    /// Archives an item; its versions stay. Archiving an archived item changes nothing.
    pub async fn archive_rule(&mut self, id: Uuid) -> Result<(), Error> {
        sqlx::query!(
            r#"
            UPDATE context_item SET archived_at = now(), updated_at = now()
            WHERE id = $1 AND archived_at IS NULL
            "#,
            id,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// The current versions of the active items owned by the organization, the project, the
    /// team, and the member: everything the compiler considers for one team in one run.
    pub async fn context_candidates(
        &mut self,
        project_id: Uuid,
        team_id: Uuid,
        member_id: Uuid,
    ) -> Result<Vec<RuleRow>, Error> {
        sqlx::query_as!(
            RuleRow,
            r#"
            SELECT i.id, i.kind, i.owner_type, i.project_id, i.team_id, i.member_id, i.key,
                i.source, i.current_version, i.created_at, i.updated_at, i.archived_at,
                v.version, v.description, v.selector, v.load_mode, v.enabled, v.body,
                v.restored_from_version, v.author_member_id, v.author_run_id,
                i.project_repository_id, i.path, v.source_commit,
                v.created_at AS version_created_at
            FROM context_item i
            JOIN context_item_version v ON v.item_id = i.id AND v.version = i.current_version
            WHERE i.archived_at IS NULL
              AND (i.owner_type = 'organization'
                OR i.project_id = $1
                OR i.team_id = $2
                OR i.member_id = $3)
            ORDER BY i.id
            "#,
            project_id,
            team_id,
            member_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Stores a compiled bundle by its hash; storing the same bundle again changes nothing.
    pub async fn put_context_bundle(
        &mut self,
        hash: &[u8],
        team_id: Uuid,
        content: &Value,
        size_bytes: i32,
    ) -> Result<(), Error> {
        let org_id = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO context_bundle (org_id, hash, team_id, content, size_bytes)
            VALUES ($1, $2, $3, $4, $5)
            ON CONFLICT (org_id, hash) DO NOTHING
            "#,
            org_id,
            hash,
            team_id,
            content,
            size_bytes,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// A stored bundle's content.
    pub async fn get_context_bundle(&mut self, hash: &[u8]) -> Result<Option<Value>, Error> {
        sqlx::query_scalar!("SELECT content FROM context_bundle WHERE hash = $1", hash)
            .fetch_optional(self.conn())
            .await
    }

    /// Names the bundle an attempt runs with. False when the attempt does not exist.
    pub async fn set_attempt_context(
        &mut self,
        run_id: Uuid,
        attempt: i32,
        hash: &[u8],
    ) -> Result<bool, Error> {
        let result = sqlx::query!(
            "UPDATE run_attempt SET context_bundle_hash = $3 WHERE run_id = $1 AND attempt = $2",
            run_id,
            attempt,
            hash,
        )
        .execute(self.conn())
        .await?;
        Ok(result.rows_affected() == 1)
    }

    /// The bundle hash an attempt ran with, if one was recorded.
    pub async fn attempt_context(
        &mut self,
        run_id: Uuid,
        attempt: i32,
    ) -> Result<Option<Vec<u8>>, Error> {
        Ok(sqlx::query_scalar!(
            "SELECT context_bundle_hash FROM run_attempt WHERE run_id = $1 AND attempt = $2",
            run_id,
            attempt,
        )
        .fetch_optional(self.conn())
        .await?
        .flatten())
    }
}

/// A rule file of a repository as the sync stores it: its key, path, and content.
#[derive(Debug, Clone)]
pub struct RepositoryRuleVersion<'a> {
    pub description: &'a str,
    pub selector: &'a Value,
    pub load_mode: &'a str,
    pub enabled: bool,
    pub body: &'a str,
    /// The default-branch commit the file was read at.
    pub commit: &'a str,
}

/// The last sync of a repository's rules (section 20.3).
#[derive(Debug, Clone, PartialEq)]
pub struct RepositoryRuleSyncRow {
    pub project_repository_id: Uuid,
    /// The default branch the rules were read from.
    pub branch: Option<String>,
    /// Its head when they were read; none when there was nothing to read.
    pub commit: Option<String>,
    /// Why nothing was read, when commit is none.
    pub note: Option<String>,
    /// When the head was read.
    pub synced_at: OffsetDateTime,
    /// The files that were rejected: `{path, reason}` each.
    pub rejected: Value,
}

impl Tenant {
    /// The last sync of a repository's rules, locked against a concurrent sync.
    pub async fn lock_repository_rule_sync(
        &mut self,
        project_repository_id: Uuid,
    ) -> Result<Option<RepositoryRuleSyncRow>, Error> {
        sqlx::query_as!(
            RepositoryRuleSyncRow,
            r#"
            SELECT project_repository_id, branch, commit, note, synced_at, rejected
            FROM repository_rule_sync
            WHERE project_repository_id = $1
            FOR UPDATE
            "#,
            project_repository_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// The last syncs of the rules of a project's repositories.
    pub async fn repository_rule_syncs(
        &mut self,
        project_id: Uuid,
    ) -> Result<Vec<RepositoryRuleSyncRow>, Error> {
        sqlx::query_as!(
            RepositoryRuleSyncRow,
            r#"
            SELECT s.project_repository_id, s.branch, s.commit, s.note, s.synced_at, s.rejected
            FROM repository_rule_sync s
            JOIN project_repository r ON r.id = s.project_repository_id
            WHERE r.project_id = $1
            ORDER BY r.created_at, r.id
            "#,
            project_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Records a sync of a repository's rules: the branch and the commit they come from, or
    /// why nothing was read, the files that were rejected, and when the head was read.
    pub async fn record_repository_rule_sync(
        &mut self,
        sync: &RepositoryRuleSyncRow,
    ) -> Result<(), Error> {
        let org_id = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO repository_rule_sync
                (org_id, project_repository_id, branch, commit, note, synced_at, rejected)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            ON CONFLICT (org_id, project_repository_id)
            DO UPDATE SET branch = $3, commit = $4, note = $5, synced_at = $6, rejected = $7
            "#,
            org_id,
            sync.project_repository_id,
            sync.branch,
            sync.commit,
            sync.note,
            sync.synced_at,
            sync.rejected,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// The keys of the organization's rules that apply (section 20.3): a rule from a
    /// repository with one of them is rejected.
    pub async fn organization_rule_keys(&mut self) -> Result<Vec<String>, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT key FROM context_item
            WHERE owner_type = 'organization' AND kind = 'rule' AND archived_at IS NULL
            ORDER BY key
            "#
        )
        .fetch_all(self.conn())
        .await
    }

    /// A repository's rules with their current versions, archived ones included.
    pub async fn repository_rules(
        &mut self,
        project_repository_id: Uuid,
    ) -> Result<Vec<RuleRow>, Error> {
        sqlx::query_as!(
            RuleRow,
            r#"
            SELECT i.id, i.kind, i.owner_type, i.project_id, i.team_id, i.member_id, i.key,
                i.source, i.current_version, i.created_at, i.updated_at, i.archived_at,
                v.version, v.description, v.selector, v.load_mode, v.enabled, v.body,
                v.restored_from_version, v.author_member_id, v.author_run_id,
                i.project_repository_id, i.path, v.source_commit,
                v.created_at AS version_created_at
            FROM context_item i
            JOIN context_item_version v ON v.item_id = i.id AND v.version = i.current_version
            WHERE i.project_repository_id = $1 AND i.source = 'repository'
            ORDER BY i.key
            "#,
            project_repository_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Stores a repository's rule file as a new rule of the project, with its first version.
    pub async fn insert_repository_rule(
        &mut self,
        id: Uuid,
        project_id: Uuid,
        project_repository_id: Uuid,
        key: &str,
        path: &str,
        version: &RepositoryRuleVersion<'_>,
    ) -> Result<(), Error> {
        let org_id = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO context_item (id, org_id, kind, owner_type, project_id, key, source,
                project_repository_id, path)
            VALUES ($1, $2, 'rule', 'project', $3, $4, 'repository', $5, $6)
            "#,
            id,
            org_id,
            project_id,
            key,
            project_repository_id,
            path,
        )
        .execute(self.conn())
        .await?;
        self.insert_repository_rule_version(id, 1, version).await
    }

    /// Adds the next version of a repository's rule, read at a new commit, and restores it when
    /// it was archived.
    pub async fn add_repository_rule_version(
        &mut self,
        id: Uuid,
        path: &str,
        version: &RepositoryRuleVersion<'_>,
    ) -> Result<(), Error> {
        let next = sqlx::query_scalar!(
            r#"
            UPDATE context_item
            SET current_version = current_version + 1, archived_at = NULL, updated_at = now(),
                path = $2
            WHERE id = $1
            RETURNING current_version
            "#,
            id,
            path,
        )
        .fetch_one(self.conn())
        .await?;
        self.insert_repository_rule_version(id, next, version).await
    }

    async fn insert_repository_rule_version(
        &mut self,
        id: Uuid,
        number: i32,
        version: &RepositoryRuleVersion<'_>,
    ) -> Result<(), Error> {
        let org_id = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO context_item_version (org_id, item_id, version, description, selector,
                load_mode, enabled, body, source_commit)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
            "#,
            org_id,
            id,
            number,
            version.description,
            version.selector,
            version.load_mode,
            version.enabled,
            version.body,
            version.commit,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }
}
