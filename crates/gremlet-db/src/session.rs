//! Sessions, their manifests, workspaces, and workspace checkpoints (architecture sections 6.2
//! to 6.5), and the retention that removes them (section 11.7).

use time::OffsetDateTime;
use uuid::Uuid;

use gremlet_core::blob::BlobHash;

use crate::{Error, Sight, System, Tenant};

/// A run as seen by the session layer: which worker holds its current attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunHolder {
    pub issue_id: Uuid,
    pub team_id: Uuid,
    pub state: String,
    pub current_attempt: i32,
    pub worker_id: Option<Uuid>,
}

impl RunHolder {
    /// Whether `worker` holds attempt `attempt` of a run that a worker is running.
    pub fn held_by(&self, worker: Uuid, attempt: i32) -> bool {
        matches!(self.state.as_str(), "starting" | "running" | "ending")
            && self.current_attempt == attempt
            && self.worker_id == Some(worker)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessSessionRow {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub team_id: Uuid,
    pub harness: String,
    pub harness_session_id: Option<String>,
    pub state: String,
    pub home_worker_id: Option<Uuid>,
    pub recorded_root: String,
    pub manifest_version: i64,
    pub divergent_worker_id: Option<Uuid>,
    pub divergent_version: Option<i64>,
    pub bundle_deleted_at: Option<OffsetDateTime>,
}

/// The stored copies an assignment refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AssignedCopies {
    /// The session's current manifest version; 0 when none was stored.
    pub manifest_version: i64,
    /// Whether the assigned worker holds the session: it is the session's home, and it stored
    /// that copy itself when there is one.
    pub stored_here: bool,
    /// Whether the session last ran on another worker: the newest of its attempts that stored
    /// an event was not the assigned worker's. False for a session no attempt of which stored
    /// one.
    pub ran_elsewhere: bool,
    /// The latest checkpoint of the issue's workspace.
    pub checkpoint_id: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestRow {
    pub version: i64,
    pub run_id: Uuid,
    pub attempt: i32,
    pub worker_id: Option<Uuid>,
    pub manifest: Vec<u8>,
    pub created_at: OffsetDateTime,
}

/// A manifest the platform accepted.
#[derive(Debug, Clone)]
pub struct NewManifest<'a> {
    pub session_id: Uuid,
    pub version: i64,
    pub run_id: Uuid,
    pub attempt: i32,
    pub worker_id: Uuid,
    pub harness_version: &'a str,
    pub harness_session_id: &'a str,
    pub recorded_root: &'a str,
    pub manifest: &'a [u8],
    pub chunks: &'a [BlobHash],
    pub size: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceRow {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub worker_id: Option<Uuid>,
    pub last_checkpoint_id: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckpointRow {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub seq: i64,
    pub kind: String,
    pub run_id: Option<Uuid>,
    pub attempt: Option<i32>,
    pub base_ref: String,
    pub tree_id: String,
    pub bundle_hash: Vec<u8>,
    pub chunks: Vec<Vec<u8>>,
    pub size: i64,
    pub skipped: Vec<String>,
    pub base_id: Option<Uuid>,
    pub git_operation: Option<String>,
    pub created_at: OffsetDateTime,
}

/// A leftover checkpoint: what a worker still held of an attempt that was fenced, or of an issue
/// that moved away from it, kept beside the workspace's checkpoints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftoverRow {
    pub id: Uuid,
    pub worker_id: Option<Uuid>,
    pub run_id: Option<Uuid>,
    pub attempt: Option<i32>,
    pub size: i64,
    pub created_at: OffsetDateTime,
    /// A checkpoint that is not a leftover was stored after it.
    pub superseded: bool,
}

/// One issue that has leftovers nobody has taken or discarded yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftoverIssueRow {
    pub issue_id: Uuid,
    pub key: String,
    pub title: String,
    /// How many wait on it.
    pub count: i64,
}

#[derive(Debug, Clone)]
pub struct NewCheckpoint<'a> {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub kind: &'a str,
    pub worker_id: Uuid,
    pub run_id: Option<Uuid>,
    pub attempt: Option<i32>,
    pub base_ref: &'a str,
    pub tree_id: &'a str,
    pub bundle_hash: BlobHash,
    pub chunks: &'a [BlobHash],
    pub size: i64,
    pub skipped: &'a [String],
    /// The earlier checkpoint of the same workspace this one builds on.
    pub base_id: Option<Uuid>,
    /// The git operation a checkout was in the middle of.
    pub git_operation: Option<&'a str>,
}

fn hash_bytes(hashes: &[BlobHash]) -> Vec<Vec<u8>> {
    hashes.iter().map(|h| h.as_bytes().to_vec()).collect()
}

impl Tenant {
    /// The run's issue, team, state, current attempt, and the worker that attempt was sent to:
    /// the one lookup of "the worker that holds the attempt", from the run's current attempt row.
    pub async fn run_holder(&mut self, run_id: Uuid) -> Result<Option<RunHolder>, Error> {
        let Some(run) = sqlx::query!(
            "SELECT issue_id, team_id, state, current_attempt FROM run WHERE id = $1",
            run_id,
        )
        .fetch_optional(self.conn())
        .await?
        else {
            return Ok(None);
        };
        let attempt = self.current_attempt(run_id).await?;
        Ok(Some(RunHolder {
            issue_id: run.issue_id,
            team_id: run.team_id,
            state: run.state,
            current_attempt: run.current_attempt,
            worker_id: attempt.map(|a| a.worker_id),
        }))
    }

    /// A session, locked until the transaction ends.
    pub async fn lock_session(&mut self, id: Uuid) -> Result<Option<HarnessSessionRow>, Error> {
        sqlx::query_as!(
            HarnessSessionRow,
            r#"
            SELECT id, issue_id, team_id, harness, harness_session_id, state, home_worker_id,
                recorded_root, manifest_version, divergent_worker_id, divergent_version,
                bundle_deleted_at
            FROM session WHERE id = $1 FOR UPDATE
            "#,
            id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Of `hashes`, those the worker may not list yet: neither indexed in this organization
    /// with an upload receipt of this worker, nor already referenced by the copies of the same
    /// session or workspace. Listing a chunk the worker never had would otherwise grant it.
    pub async fn chunks_not_held(
        &mut self,
        hashes: &[BlobHash],
        worker_id: Uuid,
        session_id: Option<Uuid>,
        workspace_id: Option<Uuid>,
    ) -> Result<Vec<Vec<u8>>, Error> {
        let org = self.org_id;
        sqlx::query_scalar!(
            r#"
            SELECT DISTINCT h AS "hash!" FROM unnest($1::bytea[]) AS h
            WHERE NOT EXISTS (SELECT 1 FROM blob b WHERE b.org_id = $2 AND b.hash = h)
               OR (
                   NOT EXISTS (
                       SELECT 1 FROM blob_upload u
                       WHERE u.org_id = $2 AND u.hash = h AND u.worker_id = $3
                   )
                   AND NOT EXISTS (
                       SELECT 1 FROM session_manifest m
                       WHERE m.session_id = $4 AND m.chunks @> ARRAY[h]
                   )
                   AND NOT EXISTS (
                       SELECT 1 FROM workspace_checkpoint c
                       WHERE c.workspace_id = $5 AND c.chunks @> ARRAY[h]
                   )
               )
            "#,
            &hash_bytes(hashes),
            org,
            worker_id,
            session_id,
            workspace_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Store a manifest as the session's current copy, and the uploading worker as its home.
    pub async fn insert_manifest(&mut self, new: &NewManifest<'_>) -> Result<(), Error> {
        let org = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO session_manifest
                (org_id, session_id, version, run_id, attempt, worker_id, harness_version,
                 manifest, chunks, size)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
            "#,
            org,
            new.session_id,
            new.version,
            new.run_id,
            new.attempt,
            new.worker_id,
            new.harness_version,
            new.manifest,
            &hash_bytes(new.chunks),
            new.size,
        )
        .execute(self.conn())
        .await?;
        sqlx::query!(
            r#"
            UPDATE session SET manifest_version = $2, home_worker_id = $3,
                harness_session_id = CASE WHEN $4 = '' THEN harness_session_id ELSE $4 END,
                recorded_root = CASE WHEN $5 = '' THEN recorded_root ELSE $5 END,
                bundle_deleted_at = NULL,
                state = CASE WHEN state = 'archived' THEN 'active' ELSE state END,
                updated_at = now()
            WHERE id = $1
            "#,
            new.session_id,
            new.version,
            new.worker_id,
            new.harness_session_id,
            new.recorded_root,
        )
        .execute(self.conn())
        .await?;
        self.touch_blobs(new.chunks).await
    }

    async fn touch_blobs(&mut self, hashes: &[BlobHash]) -> Result<(), Error> {
        let org = self.org_id;
        sqlx::query!(
            "UPDATE blob SET last_referenced_at = now() WHERE org_id = $1 AND hash = ANY($2::bytea[])",
            org,
            &hash_bytes(hashes),
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    pub async fn manifest(
        &mut self,
        session_id: Uuid,
        version: i64,
    ) -> Result<Option<ManifestRow>, Error> {
        sqlx::query_as!(
            ManifestRow,
            r#"
            SELECT version, run_id, attempt, worker_id, manifest, created_at
            FROM session_manifest WHERE session_id = $1 AND version = $2
            "#,
            session_id,
            version,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Record that a worker set aside files the platform never acknowledged (section 6.3).
    pub async fn record_divergence(
        &mut self,
        session_id: Uuid,
        worker_id: Uuid,
        version: i64,
    ) -> Result<(), Error> {
        sqlx::query!(
            r#"
            UPDATE session SET divergent_worker_id = $2, divergent_version = $3,
                divergent_at = now(), updated_at = now()
            WHERE id = $1
            "#,
            session_id,
            worker_id,
            version,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Whether `worker_id` may download the chunk: it is in the current manifest of a session
    /// whose run attempt this worker holds, in a checkpoint of a workspace it holds, or the
    /// current version of a Drive file outside the reserved folders that a run whose attempt it
    /// holds may read. A member's Drive never counts.
    pub async fn worker_may_read(
        &mut self,
        worker_id: Uuid,
        hash: BlobHash,
    ) -> Result<bool, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT (
                EXISTS (
                    SELECT 1 FROM attempt_holder r
                    JOIN session s ON s.issue_id = r.issue_id AND s.team_id = r.team_id
                    JOIN session_manifest m ON m.session_id = s.id AND m.version = s.manifest_version
                    WHERE r.worker_id = $1 AND r.state IN ('starting', 'running', 'ending')
                      AND m.chunks @> ARRAY[$2::bytea]
                )
                OR EXISTS (
                    SELECT 1 FROM workspace w
                    JOIN workspace_checkpoint c ON c.workspace_id = w.id
                    WHERE w.worker_id = $1 AND c.chunks @> ARRAY[$2::bytea]
                )
                OR EXISTS (
                    SELECT 1 FROM attempt_holder r
                    JOIN run x ON x.id = r.run_id
                    JOIN drive d ON drive_readable(d.id, x.responsible_member_id, false, r.team_id)
                    JOIN drive_file f ON f.drive_id = d.id AND f.deleted_at IS NULL
                    JOIN drive_file_version v
                        ON v.file_id = f.id AND v.version = f.current_version
                    WHERE r.worker_id = $1 AND r.state IN ('starting', 'running', 'ending')
                      AND v.blob_hash = $2
                      AND split_part(f.path, '/', 1) NOT IN ('rules', 'skills', 'memory')
                      AND d.scope_type <> 'member'
                )
            ) AS "allowed!"
            "#,
            worker_id,
            hash.as_bytes().as_slice(),
        )
        .fetch_one(self.conn())
        .await
    }

    /// What an assignment says about the stored copies (sections 6.2 and 6.5): the session's
    /// current manifest version, whether `worker_id` stored that copy itself, and the latest
    /// checkpoint of the issue's workspace, which is now held by `worker_id`.
    ///
    /// Who stored the copy is read from the copy's own manifest row, and the session's home has
    /// to agree: the home is the worker that last stored the copy or ended an attempt of the
    /// session, so the worker that stored the copy is not where the session is once another
    /// worker has run it since. Where there is no manifest, because none was ever stored or
    /// retention removed it, the home alone answers. A session with neither a copy nor a home
    /// is told by its attempts: the newest that stored an event names the worker it ran on.
    pub async fn assign_copies(
        &mut self,
        session_id: Uuid,
        issue_id: Uuid,
        worker_id: Uuid,
    ) -> Result<AssignedCopies, Error> {
        let session = sqlx::query!(
            r#"
            SELECT s.manifest_version,
                COALESCE(
                    s.home_worker_id = $2 AND (m.session_id IS NULL OR m.worker_id = $2), false
                ) AS "stored_here!",
                COALESCE((
                    SELECT a.worker_id <> $2 FROM run r
                    JOIN run_attempt a ON a.run_id = r.id
                    WHERE r.issue_id = $3 AND a.session_id = s.id AND a.acked_seq > 0
                    ORDER BY a.created_at DESC, a.run_id DESC, a.attempt DESC
                    LIMIT 1
                ), false) AS "ran_elsewhere!"
            FROM session s
            LEFT JOIN session_manifest m
                ON m.session_id = s.id AND m.version = s.manifest_version
            WHERE s.id = $1
            "#,
            session_id,
            worker_id,
            issue_id,
        )
        .fetch_one(self.conn())
        .await?;
        let workspace = self.hold_workspace(issue_id, worker_id).await?;
        Ok(AssignedCopies {
            manifest_version: session.manifest_version,
            stored_here: session.stored_here,
            ran_elsewhere: session.ran_elsewhere,
            checkpoint_id: workspace.last_checkpoint_id,
        })
    }

    /// The newest messages an agent of a session wrote on an issue, newest first.
    pub async fn last_messages(
        &mut self,
        issue_id: Uuid,
        session_agent_id: Uuid,
        limit: i64,
    ) -> Result<Vec<String>, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT COALESCE(payload->>'text', '') AS "text!" FROM transcript_event
            WHERE issue_id = $1 AND session_agent_id = $2 AND kind = 'message'
            ORDER BY seq DESC
            LIMIT $3
            "#,
            issue_id,
            session_agent_id,
            limit,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The issue's workspace, created on first use with the issue's id, now held by
    /// `worker_id`.
    pub async fn hold_workspace(
        &mut self,
        issue_id: Uuid,
        worker_id: Uuid,
    ) -> Result<WorkspaceRow, Error> {
        let org = self.org_id;
        sqlx::query_as!(
            WorkspaceRow,
            r#"
            INSERT INTO workspace (id, org_id, issue_id, worker_id)
            VALUES ($1, $2, $3, $4)
            ON CONFLICT (issue_id) DO UPDATE SET worker_id = excluded.worker_id, updated_at = now()
            RETURNING id, issue_id, worker_id, last_checkpoint_id
            "#,
            issue_id,
            org,
            issue_id,
            worker_id,
        )
        .fetch_one(self.conn())
        .await
    }

    /// The issue's workspace is no longer held by a worker. Returns the worker that held it.
    pub async fn release_workspace(&mut self, issue_id: Uuid) -> Result<Option<Uuid>, Error> {
        let held = sqlx::query_scalar!(
            r#"
            WITH held AS (
                SELECT id, worker_id FROM workspace
                WHERE issue_id = $1 AND worker_id IS NOT NULL
                FOR UPDATE
            )
            UPDATE workspace w SET worker_id = NULL, updated_at = now()
            FROM held WHERE w.id = held.id
            RETURNING held.worker_id AS "worker_id!"
            "#,
            issue_id,
        )
        .fetch_optional(self.conn())
        .await?;
        Ok(held)
    }

    /// A workspace, locked until the transaction ends.
    pub async fn lock_workspace(&mut self, id: Uuid) -> Result<Option<WorkspaceRow>, Error> {
        sqlx::query_as!(
            WorkspaceRow,
            "SELECT id, issue_id, worker_id, last_checkpoint_id FROM workspace WHERE id = $1 FOR UPDATE",
            id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Store a checkpoint as the workspace's latest, or beside it when it is a leftover. Returns
    /// its sequence number.
    pub async fn insert_checkpoint(&mut self, new: &NewCheckpoint<'_>) -> Result<i64, Error> {
        let org = self.org_id;
        let seq = sqlx::query_scalar!(
            r#"
            INSERT INTO workspace_checkpoint
                (id, org_id, workspace_id, seq, kind, worker_id, run_id, attempt, base_ref,
                 tree_id, bundle_hash, chunks, size, skipped, base_id, git_operation)
            VALUES ($1, $2, $3,
                (SELECT coalesce(max(seq), 0) + 1 FROM workspace_checkpoint WHERE workspace_id = $3),
                $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)
            RETURNING seq
            "#,
            new.id,
            org,
            new.workspace_id,
            new.kind,
            new.worker_id,
            new.run_id,
            new.attempt,
            new.base_ref,
            new.tree_id,
            new.bundle_hash.as_bytes().as_slice(),
            &hash_bytes(new.chunks),
            new.size,
            new.skipped,
            new.base_id,
            new.git_operation,
        )
        .fetch_one(self.conn())
        .await?;
        if new.kind != "leftover" {
            sqlx::query!(
                "UPDATE workspace SET last_checkpoint_id = $2, updated_at = now() WHERE id = $1",
                new.workspace_id,
                new.id,
            )
            .execute(self.conn())
            .await?;
        }
        self.touch_blobs(new.chunks).await?;
        Ok(seq)
    }

    pub async fn checkpoint(&mut self, id: Uuid) -> Result<Option<CheckpointRow>, Error> {
        sqlx::query_as!(
            CheckpointRow,
            r#"
            SELECT id, workspace_id, seq, kind, run_id, attempt, base_ref, tree_id, bundle_hash,
                chunks, size, skipped, base_id, git_operation, created_at
            FROM workspace_checkpoint WHERE id = $1
            "#,
            id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// The leftover checkpoints of an issue's workspace a person has not taken or discarded yet,
    /// oldest first, each with whether a checkpoint was stored after it.
    pub async fn leftovers_of_issue(&mut self, issue_id: Uuid) -> Result<Vec<LeftoverRow>, Error> {
        sqlx::query_as!(
            LeftoverRow,
            r#"
            SELECT c.id, c.worker_id, c.run_id, c.attempt, c.size, c.created_at,
                EXISTS (
                    SELECT 1 FROM workspace_checkpoint n
                    WHERE n.workspace_id = c.workspace_id AND n.seq > c.seq AND n.kind <> 'leftover'
                ) AS "superseded!"
            FROM workspace_checkpoint c JOIN workspace w ON w.id = c.workspace_id
            WHERE w.issue_id = $1 AND c.kind = 'leftover' AND c.decided_at IS NULL
            ORDER BY c.seq
            "#,
            issue_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The issues in sight that have leftovers nobody has taken or discarded yet, oldest first,
    /// each with how many wait.
    pub async fn leftover_issues(&mut self, sight: &Sight) -> Result<Vec<LeftoverIssueRow>, Error> {
        sqlx::query_as!(
            LeftoverIssueRow,
            r#"
            SELECT w.issue_id, p.key || '-' || i.number AS "key!", i.title, count(*) AS "count!"
            FROM workspace_checkpoint c
            JOIN workspace w ON w.id = c.workspace_id
            JOIN issue i ON i.id = w.issue_id
            JOIN project p ON p.id = i.project_id
            WHERE c.kind = 'leftover' AND c.decided_at IS NULL
                AND ($1 OR p.visibility = 'organization' OR p.id = ANY($2))
            GROUP BY w.issue_id, p.key, i.number, i.title
            ORDER BY min(c.created_at)
            "#,
            sight.all,
            &sight.projects,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Makes a leftover checkpoint of `workspace_id` the workspace's latest: it is stored again
    /// as `taken`, a person's checkpoint with the same contents, run and attempt, the leftover is
    /// marked decided, and the next restore starts from it. False when the workspace has no such
    /// leftover left to decide.
    pub async fn take_leftover(
        &mut self,
        workspace_id: Uuid,
        id: Uuid,
        taken: Uuid,
    ) -> Result<bool, Error> {
        let stored = sqlx::query!(
            r#"
            INSERT INTO workspace_checkpoint
                (id, org_id, workspace_id, seq, kind, worker_id, run_id, attempt, base_ref,
                 tree_id, bundle_hash, chunks, size, skipped, base_id, git_operation)
            SELECT $3, org_id, workspace_id,
                (SELECT max(seq) + 1 FROM workspace_checkpoint WHERE workspace_id = $1),
                'manual', worker_id, run_id, attempt, base_ref, tree_id, bundle_hash, chunks, size,
                skipped, base_id, git_operation
            FROM workspace_checkpoint
            WHERE workspace_id = $1 AND id = $2 AND kind = 'leftover' AND decided_at IS NULL
            "#,
            workspace_id,
            id,
            taken,
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        if stored == 0 {
            return Ok(false);
        }
        sqlx::query!(
            "UPDATE workspace_checkpoint SET decided_at = now() WHERE id = $1",
            id
        )
        .execute(self.conn())
        .await?;
        sqlx::query!(
            "UPDATE workspace SET last_checkpoint_id = $2, updated_at = now() WHERE id = $1",
            workspace_id,
            taken,
        )
        .execute(self.conn())
        .await?;
        Ok(true)
    }

    /// Marks a leftover checkpoint of `workspace_id` decided without taking it; retention removes
    /// it, and frees the chunks only it held, once no checkpoint it keeps builds on it. False
    /// when the workspace has no such leftover left to decide.
    pub async fn discard_leftover(&mut self, workspace_id: Uuid, id: Uuid) -> Result<bool, Error> {
        let discarded = sqlx::query!(
            "UPDATE workspace_checkpoint SET decided_at = now()
            WHERE workspace_id = $1 AND id = $2 AND kind = 'leftover' AND decided_at IS NULL",
            workspace_id,
            id,
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        Ok(discarded > 0)
    }

    /// Retention: every manifest of a session except its newest `keep` versions. Returns the
    /// chunks the removed manifests listed.
    pub async fn prune_manifests(&mut self, keep: i64) -> Result<Vec<Vec<u8>>, Error> {
        let removed = sqlx::query_scalar!(
            r#"
            DELETE FROM session_manifest m
            USING session s
            WHERE m.session_id = s.id AND m.version <= s.manifest_version - $1
            RETURNING m.chunks
            "#,
            keep,
        )
        .fetch_all(self.conn())
        .await?;
        Ok(removed.into_iter().flatten().collect())
    }

    /// Retention: the bundles of sessions whose issue closed before `closed_before`. The
    /// session row stays, archived and without a bundle. Returns the freed chunks.
    pub async fn expire_session_bundles(
        &mut self,
        closed_before: OffsetDateTime,
    ) -> Result<Vec<Vec<u8>>, Error> {
        let expired = sqlx::query_scalar!(
            r#"
            UPDATE session s SET bundle_deleted_at = now(), state = 'archived', updated_at = now()
            FROM issue i
            WHERE i.id = s.issue_id AND i.closed_at < $1 AND s.bundle_deleted_at IS NULL
            RETURNING s.id
            "#,
            closed_before,
        )
        .fetch_all(self.conn())
        .await?;
        let removed = sqlx::query_scalar!(
            "DELETE FROM session_manifest WHERE session_id = ANY($1) RETURNING chunks",
            &expired,
        )
        .fetch_all(self.conn())
        .await?;
        Ok(removed.into_iter().flatten().collect())
    }

    /// Retention: every checkpoint except each workspace's latest, the run-end checkpoints and
    /// the leftovers no one has decided on taken after `run_end_after`, and every checkpoint those
    /// build on. Returns the freed chunks.
    pub async fn prune_checkpoints(
        &mut self,
        run_end_after: OffsetDateTime,
    ) -> Result<Vec<Vec<u8>>, Error> {
        let removed = sqlx::query_scalar!(
            r#"
            WITH RECURSIVE kept (id, base_id) AS (
                SELECT c.id, c.base_id
                FROM workspace_checkpoint c JOIN workspace w ON w.id = c.workspace_id
                WHERE c.id = w.last_checkpoint_id
                   OR ((c.kind = 'run_end' OR (c.kind = 'leftover' AND c.decided_at IS NULL))
                       AND c.created_at > $1)
                UNION
                SELECT b.id, b.base_id
                FROM workspace_checkpoint b JOIN kept k ON b.id = k.base_id
            )
            DELETE FROM workspace_checkpoint c
            WHERE NOT EXISTS (SELECT 1 FROM kept k WHERE k.id = c.id)
            RETURNING c.chunks
            "#,
            run_end_after,
        )
        .fetch_all(self.conn())
        .await?;
        Ok(removed.into_iter().flatten().collect())
    }

    /// Retention: index rows of `candidates` that nothing references any more and that were
    /// neither stored nor referenced after `idle_before`. Returns the removed hashes; the
    /// caller deletes their objects.
    pub async fn collect_blobs(
        &mut self,
        candidates: &[Vec<u8>],
        idle_before: OffsetDateTime,
    ) -> Result<Vec<Vec<u8>>, Error> {
        let org = self.org_id;
        sqlx::query_scalar!(
            r#"
            DELETE FROM blob b
            WHERE b.org_id = $1 AND b.hash = ANY($2::bytea[])
              AND coalesce(b.last_referenced_at, b.created_at) < $3
              AND NOT EXISTS (SELECT 1 FROM session_manifest m WHERE m.chunks @> ARRAY[b.hash])
              AND NOT EXISTS (SELECT 1 FROM workspace_checkpoint c WHERE c.chunks @> ARRAY[b.hash])
              AND NOT EXISTS (
                  SELECT 1 FROM attachment a WHERE a.org_id = b.org_id AND a.blob_hash = b.hash
              )
              AND NOT EXISTS (
                  SELECT 1 FROM drive_file_version v
                  WHERE v.org_id = b.org_id AND v.blob_hash = b.hash
              )
              AND NOT EXISTS (
                  SELECT 1 FROM drive_upload u WHERE u.org_id = b.org_id AND u.hash = b.hash
              )
            RETURNING b.hash
            "#,
            org,
            candidates,
            idle_before,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Retention: releases the uploads of attempts that ended and that no Drive version used, as
    /// the trigger does when an attempt ends, for the ones it never saw: attempts that ended
    /// before it existed.
    pub async fn release_ended_drive_uploads(&mut self) -> Result<(), Error> {
        sqlx::query!(
            r#"
            WITH gone AS (
                DELETE FROM drive_upload u
                USING run_attempt a
                WHERE a.run_id = u.run_id AND a.attempt = u.attempt AND a.ended_at IS NOT NULL
                  AND NOT EXISTS (
                      SELECT 1 FROM drive_file_version v
                      WHERE v.org_id = u.org_id AND v.blob_hash = u.hash
                  )
                RETURNING u.org_id, u.hash
            )
            INSERT INTO drive_upload_released (org_id, hash)
            SELECT DISTINCT org_id, hash FROM gone
            ON CONFLICT DO NOTHING
            "#
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Retention: the content that ended attempts uploaded for their Drive write-backs and no
    /// version used, which the pass collects once nothing references it.
    pub async fn released_drive_uploads(&mut self) -> Result<Vec<Vec<u8>>, Error> {
        sqlx::query_scalar!("SELECT hash FROM drive_upload_released ORDER BY hash")
            .fetch_all(self.conn())
            .await
    }

    /// Retention: forgets the released uploads a Drive version or an attachment has come to
    /// hold, which no pass will collect. Collected ones went with their blob.
    pub async fn settle_drive_upload_releases(&mut self) -> Result<(), Error> {
        sqlx::query!(
            r#"
            DELETE FROM drive_upload_released r
            WHERE EXISTS (
                SELECT 1 FROM drive_file_version v WHERE v.org_id = r.org_id AND v.blob_hash = r.hash
            ) OR EXISTS (
                SELECT 1 FROM attachment a WHERE a.org_id = r.org_id AND a.blob_hash = r.hash
            )
            "#
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }
}

impl System<'_> {
    /// Organizations that have ever had orchestration work, and so may hold sessions and
    /// checkpoints: the retention job visits each.
    pub async fn organizations_with_runs(&self) -> Result<Vec<Uuid>, Error> {
        sqlx::query_scalar!("SELECT org_id FROM orchestration_due")
            .fetch_all(self.pool)
            .await
    }
}
