//! Drives (architecture section 8.8, DRV-1): the Drive of each organization, project, team,
//! and member, its files, and their immutable versions.
//!
//! Every read takes a [`DriveReader`] and goes through the SQL function `drive_readable`, so
//! the read rule is the same for a person's call and a team's.

use time::OffsetDateTime;
use uuid::Uuid;

use gremlet_core::blob::BlobHash;

use crate::{Error, Tenant};

/// A Drive. It exists once something was written to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveRow {
    pub id: Uuid,
    pub scope_type: String,
    pub project_id: Option<Uuid>,
    pub team_id: Option<Uuid>,
    pub member_id: Option<Uuid>,
    pub created_at: OffsetDateTime,
}

/// The scope a Drive belongs to, as stored: exactly the column of its scope is set.
#[derive(Debug, Clone, Copy)]
pub struct DriveScope<'a> {
    pub scope_type: &'a str,
    pub project_id: Option<Uuid>,
    pub team_id: Option<Uuid>,
    pub member_id: Option<Uuid>,
}

/// Who reads: a person, with whether they see private projects and teams, or a team, which
/// reads its run's organization, project, and team Drives and no member's.
#[derive(Debug, Clone, Copy)]
pub struct DriveReader {
    pub member_id: Uuid,
    pub see_private: bool,
    pub team_id: Option<Uuid>,
}

/// A file with one of its versions: the current one unless a read asked for another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveFileRow {
    pub id: Uuid,
    pub drive_id: Uuid,
    pub path: String,
    pub current_version: i32,
    pub deleted_at: Option<OffsetDateTime>,
    pub deleted_by_member_id: Option<Uuid>,
    pub deleted_by_team_id: Option<Uuid>,
    pub deleted_by_agent: Option<String>,
    pub deleted_by_run_id: Option<Uuid>,
    pub updated_at: OffsetDateTime,
    pub version_id: Uuid,
    pub version: i32,
    pub blob_hash: Vec<u8>,
    pub size: i64,
    pub media_type: String,
    pub written_by_member_id: Uuid,
    pub written_by_team_id: Option<Uuid>,
    pub written_by_agent: Option<String>,
    pub written_by_run_id: Option<Uuid>,
    pub content_team_id: Option<Uuid>,
    pub restored_from_version: Option<i32>,
    pub replaced_version: Option<i32>,
    pub started_from_version: Option<i32>,
    pub version_created_at: OffsetDateTime,
}

/// The content and author of a new version.
#[derive(Debug, Clone)]
pub struct NewDriveVersion<'a> {
    pub id: Uuid,
    pub blob_hash: BlobHash,
    pub size: i64,
    pub media_type: &'a str,
    /// The member who wrote it, or for a team's write the run's responsible member.
    pub written_by_member_id: Uuid,
    /// The team, agent, and run of a team's write; none for a person's.
    pub written_by_team_id: Option<Uuid>,
    pub written_by_agent: Option<&'a str>,
    pub written_by_run_id: Option<Uuid>,
    /// The team whose agent wrote the content, for its provenance: the writer's team, or for a
    /// restore the restored version's. None for a member's content.
    pub content_team_id: Option<Uuid>,
    pub restored_from_version: Option<i32>,
    pub replaced_version: Option<i32>,
    /// For a run's write-back: the version the run started from, 0 for a file it made.
    pub started_from_version: Option<i32>,
}

/// Who deletes a file: a person, or a team's agent in a run acting for its member.
#[derive(Debug, Clone, Copy)]
pub struct DriveDeleter<'a> {
    pub member_id: Uuid,
    pub team_id: Option<Uuid>,
    pub agent: Option<&'a str>,
    pub run_id: Option<Uuid>,
}

impl Tenant {
    /// The Drive of this scope, when anything was ever written to it.
    pub async fn find_drive(&mut self, scope: DriveScope<'_>) -> Result<Option<DriveRow>, Error> {
        sqlx::query_as!(
            DriveRow,
            r#"
            SELECT id, scope_type, project_id, team_id, member_id, created_at
            FROM drive
            WHERE scope_type = $1 AND project_id IS NOT DISTINCT FROM $2
              AND team_id IS NOT DISTINCT FROM $3 AND member_id IS NOT DISTINCT FROM $4
            "#,
            scope.scope_type,
            scope.project_id,
            scope.team_id,
            scope.member_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// The Drive of this scope, made with `id` when it does not exist yet.
    pub async fn ensure_drive(
        &mut self,
        id: Uuid,
        scope: DriveScope<'_>,
    ) -> Result<DriveRow, Error> {
        let org = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO drive (id, org_id, scope_type, project_id, team_id, member_id)
            VALUES ($1, $2, $3, $4, $5, $6)
            ON CONFLICT (org_id, scope_type, (coalesce(project_id, team_id, member_id, org_id)))
            DO NOTHING
            "#,
            id,
            org,
            scope.scope_type,
            scope.project_id,
            scope.team_id,
            scope.member_id,
        )
        .execute(self.conn())
        .await?;
        self.find_drive(scope).await?.ok_or(Error::RowNotFound)
    }

    /// Whether the reader may see this Drive.
    pub async fn drive_readable(
        &mut self,
        drive_id: Uuid,
        reader: DriveReader,
    ) -> Result<bool, Error> {
        sqlx::query_scalar!(
            r#"SELECT drive_readable($1, $2, $3, $4) AS "readable!""#,
            drive_id,
            reader.member_id,
            reader.see_private,
            reader.team_id,
        )
        .fetch_one(self.conn())
        .await
    }

    /// The files of a Drive the reader may see, with their current versions, by path.
    pub async fn list_drive_files(
        &mut self,
        drive_id: Uuid,
        reader: DriveReader,
        prefix: Option<&str>,
        include_deleted: bool,
        limit: i64,
    ) -> Result<Vec<DriveFileRow>, Error> {
        sqlx::query_as!(
            DriveFileRow,
            r#"
            SELECT f.id, f.drive_id, f.path, f.current_version, f.deleted_at,
                f.deleted_by_member_id, f.deleted_by_team_id, f.deleted_by_agent,
                f.deleted_by_run_id, f.updated_at,
                v.id AS version_id, v.version, v.blob_hash, v.size, v.media_type,
                v.written_by_member_id, v.written_by_team_id, v.written_by_agent,
                v.written_by_run_id, v.content_team_id, v.restored_from_version, v.replaced_version,
                v.started_from_version, v.created_at AS version_created_at
            FROM drive_file f
            JOIN drive_file_version v ON v.file_id = f.id AND v.version = f.current_version
            WHERE f.drive_id = $1 AND drive_readable($1, $2, $3, $4)
              AND ($5::text IS NULL OR starts_with(f.path, $5))
              AND ($6 OR f.deleted_at IS NULL)
            ORDER BY f.path
            LIMIT $7
            "#,
            drive_id,
            reader.member_id,
            reader.see_private,
            reader.team_id,
            prefix,
            include_deleted,
            limit,
        )
        .fetch_all(self.conn())
        .await
    }

    /// A file of a Drive the reader may see, at its current version or the one asked for.
    pub async fn get_drive_file(
        &mut self,
        drive_id: Uuid,
        path: &str,
        version: Option<i32>,
        reader: DriveReader,
    ) -> Result<Option<DriveFileRow>, Error> {
        sqlx::query_as!(
            DriveFileRow,
            r#"
            SELECT f.id, f.drive_id, f.path, f.current_version, f.deleted_at,
                f.deleted_by_member_id, f.deleted_by_team_id, f.deleted_by_agent,
                f.deleted_by_run_id, f.updated_at,
                v.id AS version_id, v.version, v.blob_hash, v.size, v.media_type,
                v.written_by_member_id, v.written_by_team_id, v.written_by_agent,
                v.written_by_run_id, v.content_team_id, v.restored_from_version, v.replaced_version,
                v.started_from_version, v.created_at AS version_created_at
            FROM drive_file f
            JOIN drive_file_version v
                ON v.file_id = f.id AND v.version = coalesce($3, f.current_version)
            WHERE f.drive_id = $1 AND f.path = $2 AND drive_readable($1, $4, $5, $6)
            "#,
            drive_id,
            path,
            version,
            reader.member_id,
            reader.see_private,
            reader.team_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// The versions of a file the reader may see, newest first, older than `before` when given.
    pub async fn drive_file_versions(
        &mut self,
        file_id: Uuid,
        reader: DriveReader,
        before: Option<i32>,
        limit: i64,
    ) -> Result<Vec<DriveFileRow>, Error> {
        sqlx::query_as!(
            DriveFileRow,
            r#"
            SELECT f.id, f.drive_id, f.path, f.current_version, f.deleted_at,
                f.deleted_by_member_id, f.deleted_by_team_id, f.deleted_by_agent,
                f.deleted_by_run_id, f.updated_at,
                v.id AS version_id, v.version, v.blob_hash, v.size, v.media_type,
                v.written_by_member_id, v.written_by_team_id, v.written_by_agent,
                v.written_by_run_id, v.content_team_id, v.restored_from_version, v.replaced_version,
                v.started_from_version, v.created_at AS version_created_at
            FROM drive_file f
            JOIN drive_file_version v ON v.file_id = f.id
            WHERE f.id = $1 AND drive_readable(f.drive_id, $2, $3, $4)
              AND ($5::integer IS NULL OR v.version < $5)
            ORDER BY v.version DESC
            LIMIT $6
            "#,
            file_id,
            reader.member_id,
            reader.see_private,
            reader.team_id,
            before,
            limit,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The file at this path with its current version, locked for a new version.
    pub async fn lock_drive_file(
        &mut self,
        drive_id: Uuid,
        path: &str,
    ) -> Result<Option<DriveFileRow>, Error> {
        sqlx::query_as!(
            DriveFileRow,
            r#"
            SELECT f.id, f.drive_id, f.path, f.current_version, f.deleted_at,
                f.deleted_by_member_id, f.deleted_by_team_id, f.deleted_by_agent,
                f.deleted_by_run_id, f.updated_at,
                v.id AS version_id, v.version, v.blob_hash, v.size, v.media_type,
                v.written_by_member_id, v.written_by_team_id, v.written_by_agent,
                v.written_by_run_id, v.content_team_id, v.restored_from_version, v.replaced_version,
                v.started_from_version, v.created_at AS version_created_at
            FROM drive_file f
            JOIN drive_file_version v ON v.file_id = f.id AND v.version = f.current_version
            WHERE f.drive_id = $1 AND f.path = $2
            FOR UPDATE OF f
            "#,
            drive_id,
            path,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Makes a file with its first version. False when the path was taken meanwhile: lock that
    /// file and add a version to it instead.
    pub async fn create_drive_file(
        &mut self,
        file_id: Uuid,
        drive_id: Uuid,
        path: &str,
        first: &NewDriveVersion<'_>,
    ) -> Result<bool, Error> {
        let org = self.org_id;
        let created = sqlx::query!(
            r#"
            WITH file AS (
                INSERT INTO drive_file (id, org_id, drive_id, path)
                VALUES ($1, $2, $3, $4)
                ON CONFLICT (drive_id, path) DO NOTHING
                RETURNING id
            )
            INSERT INTO drive_file_version (id, org_id, file_id, version, blob_hash, size,
                media_type, written_by_member_id, written_by_team_id, written_by_agent,
                written_by_run_id, content_team_id, restored_from_version, replaced_version,
                started_from_version)
            SELECT $5, $2, file.id, 1, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16 FROM file
            "#,
            file_id,
            org,
            drive_id,
            path,
            first.id,
            first.blob_hash.as_bytes().as_slice(),
            first.size,
            first.media_type,
            first.written_by_member_id,
            first.written_by_team_id,
            first.written_by_agent,
            first.written_by_run_id,
            first.content_team_id,
            first.restored_from_version,
            first.replaced_version,
            first.started_from_version,
        )
        .execute(self.conn())
        .await?;
        Ok(created.rows_affected() == 1)
    }

    /// Adds the version after `current` to a locked file and makes it current; a deleted file
    /// comes back.
    pub async fn add_drive_file_version(
        &mut self,
        file_id: Uuid,
        current: i32,
        next: &NewDriveVersion<'_>,
    ) -> Result<(), Error> {
        let org = self.org_id;
        sqlx::query!(
            r#"
            WITH added AS (
                INSERT INTO drive_file_version (id, org_id, file_id, version, blob_hash, size,
                    media_type, written_by_member_id, written_by_team_id, written_by_agent,
                    written_by_run_id, content_team_id, restored_from_version, replaced_version,
                    started_from_version)
                VALUES ($1, $2, $3, $4 + 1, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)
                RETURNING version
            )
            UPDATE drive_file
            SET current_version = (SELECT version FROM added), deleted_at = NULL,
                deleted_by_member_id = NULL, deleted_by_team_id = NULL, deleted_by_agent = NULL,
                deleted_by_run_id = NULL, updated_at = now()
            WHERE id = $3
            "#,
            next.id,
            org,
            file_id,
            current,
            next.blob_hash.as_bytes().as_slice(),
            next.size,
            next.media_type,
            next.written_by_member_id,
            next.written_by_team_id,
            next.written_by_agent,
            next.written_by_run_id,
            next.content_team_id,
            next.restored_from_version,
            next.replaced_version,
            next.started_from_version,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Marks a locked file deleted by this deleter. Its versions stay.
    pub async fn delete_drive_file(
        &mut self,
        file_id: Uuid,
        by: DriveDeleter<'_>,
    ) -> Result<(), Error> {
        sqlx::query!(
            r#"
            UPDATE drive_file
            SET deleted_at = now(), deleted_by_member_id = $2, deleted_by_team_id = $3,
                deleted_by_agent = $4, deleted_by_run_id = $5, updated_at = now()
            WHERE id = $1 AND deleted_at IS NULL
            "#,
            file_id,
            by.member_id,
            by.team_id,
            by.agent,
            by.run_id,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// The bytes of the content the organization's Drives keep, each content counted once per
    /// Drive however many versions in it hold it, and whether drive already holds content with
    /// this hash. Counted under a lock that one writer of the organization holds at a time
    /// until its transaction ends.
    pub async fn lock_drive_usage(
        &mut self,
        drive: Uuid,
        hash: BlobHash,
    ) -> Result<(i64, bool), Error> {
        let org = self.org_id;
        sqlx::query!(
            "SELECT pg_advisory_xact_lock(hashtextextended('gremlet.drive_usage:' || $1::uuid::text, 0))",
            org,
        )
        .execute(self.conn())
        .await?;
        let row = sqlx::query!(
            r#"
            SELECT coalesce(sum(size), 0)::bigint AS "bytes!",
                coalesce(bool_or(drive_id = $1 AND blob_hash = $2), false) AS "held!"
            FROM (
                SELECT DISTINCT f.drive_id, v.blob_hash, v.size
                FROM drive_file_version v JOIN drive_file f ON f.id = v.file_id
            ) content
            "#,
            drive,
            hash.as_bytes().to_vec(),
        )
        .fetch_one(self.conn())
        .await?;
        Ok((row.bytes, row.held))
    }

    /// The bytes of the content one Drive keeps, or with no Drive every Drive of the
    /// organization, each content counted once per Drive.
    pub async fn drive_usage(&mut self, drive: Option<Uuid>) -> Result<i64, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT coalesce(sum(size), 0)::bigint AS "bytes!"
            FROM (
                SELECT DISTINCT f.drive_id, v.blob_hash, v.size
                FROM drive_file_version v JOIN drive_file f ON f.id = v.file_id
                WHERE $1::uuid IS NULL OR f.drive_id = $1
            ) content
            "#,
            drive,
        )
        .fetch_one(self.conn())
        .await
    }

    /// The paths of a Drive's files that are not deleted, under a lock that one creator or
    /// restorer of a file in the Drive holds at a time until its transaction ends.
    pub async fn lock_drive_paths(&mut self, drive: Uuid) -> Result<Vec<String>, Error> {
        sqlx::query!(
            "SELECT pg_advisory_xact_lock(hashtextextended('gremlet.drive_paths:' || $1::uuid::text, 0))",
            drive,
        )
        .execute(self.conn())
        .await?;
        sqlx::query_scalar!(
            "SELECT path FROM drive_file WHERE drive_id = $1 AND deleted_at IS NULL",
            drive
        )
        .fetch_all(self.conn())
        .await
    }

    /// The number of contents a run's attempt uploaded for its write-back, and their bytes.
    pub async fn drive_uploads(&mut self, run_id: Uuid, attempt: i32) -> Result<(i64, i64), Error> {
        let row = sqlx::query!(
            r#"
            SELECT count(*) AS "files!", coalesce(sum(b.size), 0)::bigint AS "bytes!"
            FROM drive_upload u JOIN blob b ON b.org_id = u.org_id AND b.hash = u.hash
            WHERE u.run_id = $1 AND u.attempt = $2
            "#,
            run_id,
            attempt,
        )
        .fetch_one(self.conn())
        .await?;
        Ok((row.files, row.bytes))
    }

    /// Records that a run's attempt uploaded this content for its write-back.
    pub async fn record_drive_upload(
        &mut self,
        run_id: Uuid,
        attempt: i32,
        hash: BlobHash,
    ) -> Result<(), Error> {
        let org = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO drive_upload (org_id, run_id, attempt, hash)
            VALUES ($1, $2, $3, $4)
            ON CONFLICT DO NOTHING
            "#,
            org,
            run_id,
            attempt,
            hash.as_bytes().as_slice(),
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Whether the run's attempt uploaded this content for its write-back.
    pub async fn drive_uploaded(
        &mut self,
        run_id: Uuid,
        attempt: i32,
        hash: BlobHash,
    ) -> Result<bool, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT EXISTS (
                SELECT 1 FROM drive_upload WHERE run_id = $1 AND attempt = $2 AND hash = $3
            ) AS "uploaded!"
            "#,
            run_id,
            attempt,
            hash.as_bytes().as_slice(),
        )
        .fetch_one(self.conn())
        .await
    }

    /// The team other than `team_id` whose content this is, when a version in the project's or
    /// that team's Drive holds it with that team as its source.
    pub async fn other_team_content(
        &mut self,
        project_id: Uuid,
        team_id: Uuid,
        hash: BlobHash,
    ) -> Result<Option<Uuid>, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT v.content_team_id AS "team!" FROM drive d
            JOIN drive_file f ON f.drive_id = d.id
            JOIN drive_file_version v ON v.file_id = f.id
            WHERE ((d.scope_type = 'project' AND d.project_id = $1)
                   OR (d.scope_type = 'team' AND d.team_id = $2))
              AND v.blob_hash = $3 AND v.content_team_id IS NOT NULL
              AND v.content_team_id <> $2
            ORDER BY v.created_at DESC
            LIMIT 1
            "#,
            project_id,
            team_id,
            hash.as_bytes().as_slice(),
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Whether the attempt's Drive changes were already written back: its `drive.synced` event
    /// exists.
    pub async fn drive_synced(
        &mut self,
        issue_id: Uuid,
        run_id: Uuid,
        attempt: i32,
    ) -> Result<bool, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT EXISTS (
                SELECT 1 FROM transcript_event
                WHERE issue_id = $1 AND run_id = $2 AND kind = 'drive.synced'
                  AND (payload->>'attempt')::int = $3
            ) AS "synced!"
            "#,
            issue_id,
            run_id,
            attempt,
        )
        .fetch_one(self.conn())
        .await
    }
}
