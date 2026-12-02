//! Sessions and workspace checkpoints on the platform (architecture sections 6.2 to 6.5 and
//! 11.7). The worker uploads a copy's chunks through the blob endpoints and then its manifest;
//! this module decides whether the manifest becomes the session's current copy, which worker may
//! download which chunks, and what retention removes.

use std::sync::Arc;

use async_trait::async_trait;
use gremlet_core::blob::BlobHash;
use gremlet_core::id::{CheckpointId, IssueId, OrganizationId, RunId, TeamSessionId, WorkerId};
use gremlet_core::session_shape::{self, SessionRoot};
use gremlet_core::worker::WorkerCredential;
use gremlet_core::{Error, Result};
use gremlet_db::{Db, NewCheckpoint, NewManifest, Tenant};
use time::{Duration, OffsetDateTime};

use crate::blobs::{BlobReadAuthorization, BlobService, BlobServiceError};
use crate::platform::{ended, internal};

/// The most chunks one manifest or checkpoint may list: 64 GiB in 1 MiB chunks.
pub const MAX_CHUNKS: usize = 65_536;
/// The largest encoded manifest the platform stores.
pub const MAX_MANIFEST_BYTES: usize = 4 * 1024 * 1024;

/// The git operation stored for a checkpoint from a worker whose current connection negotiated
/// protocol 1.0, or recorded no minor, which counts as 1.0: such a worker does not report one,
/// so whether a checkout was in the middle of one is unknown (section 6.6).
pub const UNKNOWN_GIT_OPERATION: &str = "unknown";

/// Why a worker's manifest or checkpoint was not stored, or a download was refused.
#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    /// No such session, workspace, or checkpoint for this worker. Also the answer when the
    /// object exists in another organization.
    #[error("not found")]
    NotFound,
    /// The worker does not hold the current attempt or workspace, or a newer copy is stored.
    #[error("a newer copy is current, or this worker does not hold the attempt")]
    Stale,
    /// The listed chunks are not stored for this worker yet: upload them and send again.
    #[error("chunks are missing")]
    Missing(Vec<BlobHash>),
    #[error("{0}")]
    Invalid(&'static str),
    /// A manifest lists a file outside its harness's session store; nothing was stored.
    #[error("{0}")]
    Refused(String),
    #[error(transparent)]
    Internal(#[from] Error),
}

impl From<gremlet_db::Error> for SyncError {
    fn from(error: gremlet_db::Error) -> Self {
        Self::Internal(internal(error))
    }
}

/// A session manifest as a worker sent it, with what the platform reads out of it.
#[derive(Debug, Clone)]
pub struct ManifestUpload {
    pub session_id: TeamSessionId,
    pub run_id: RunId,
    pub attempt: u32,
    pub version: u64,
    /// Every chunk the manifest lists, in any order.
    pub chunks: Vec<BlobHash>,
    /// The sum of the files' sizes.
    pub size: u64,
    /// The adapter that wrote it, as the manifest's origin names it.
    pub harness: String,
    pub harness_version: String,
    pub harness_session_id: String,
    pub recorded_root: String,
    /// Every file the manifest lists, by root and path.
    pub files: Vec<(SessionRoot, String)>,
    /// The manifest as encoded on the wire; stored and returned unchanged.
    pub encoded: Vec<u8>,
}

/// A stored manifest, for the worker restoring it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredManifest {
    pub version: u64,
    pub encoded: Vec<u8>,
}

/// What kind of checkpoint (section 6.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckpointKind {
    Auto,
    RunEnd,
    Move,
    Manual,
    /// What a worker still held of an attempt the platform fenced (RUN-17).
    Leftover,
}

impl CheckpointKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::RunEnd => "run_end",
            Self::Move => "move",
            Self::Manual => "manual",
            Self::Leftover => "leftover",
        }
    }

    fn parse(text: &str) -> Self {
        match text {
            "run_end" => Self::RunEnd,
            "move" => Self::Move,
            "manual" => Self::Manual,
            "leftover" => Self::Leftover,
            _ => Self::Auto,
        }
    }
}

/// A workspace checkpoint: its parts' bundles in chunks (section 6.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkpoint {
    pub workspace_id: IssueId,
    /// Set when the checkpoint was taken during a run, together with the attempt.
    pub run_id: Option<RunId>,
    pub attempt: u32,
    pub kind: CheckpointKind,
    pub base_ref: String,
    pub tree_id: String,
    pub bundle_hash: BlobHash,
    pub chunks: Vec<BlobHash>,
    pub size: u64,
    pub skipped: Vec<String>,
    /// The earlier checkpoint of the same workspace whose commits this one's bundles need.
    pub base: Option<CheckpointId>,
    /// The git operation a checkout was in the middle of: merge, rebase, cherry_pick, or
    /// revert.
    pub git_operation: Option<String>,
}

/// A stored checkpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredCheckpoint {
    pub id: CheckpointId,
    pub seq: u64,
    pub checkpoint: Checkpoint,
}

/// How long sessions and checkpoints are kept (section 11.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Retention {
    /// Manifest versions kept per session for rollback.
    pub manifests_kept: i64,
    /// How long a session's bundle outlives its issue's closing.
    pub after_close: Duration,
    /// How long run-end checkpoints are kept beside each workspace's latest.
    pub run_end_checkpoints: Duration,
    /// How long an unreferenced chunk stays, so that an upload in flight is never collected.
    pub grace: Duration,
    /// How many of an organization's objects one pass lists while looking for the ones no index
    /// row names; the next pass goes on from where it stopped.
    pub sweep_listed: usize,
}

impl Default for Retention {
    fn default() -> Self {
        Self {
            manifests_kept: 5,
            after_close: Duration::days(30),
            run_end_checkpoints: Duration::days(14),
            grace: Duration::days(1),
            sweep_listed: 10_000,
        }
    }
}

/// What one retention pass removed in one organization.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RetentionReport {
    pub chunks_freed: usize,
    pub objects_deleted: usize,
    /// Objects older than the grace that no index row named, deleted by the sweep.
    pub orphans_deleted: usize,
}

/// Session manifests, workspace checkpoints, and who may read their chunks.
#[derive(Clone)]
pub struct SessionService {
    db: Db,
    blobs: BlobService,
}

impl SessionService {
    /// Wires the read check into `blobs`: from now on a worker downloads exactly the chunks
    /// [`SessionService`] grants it.
    pub(crate) fn new(db: Db, blobs: BlobService) -> Self {
        let blobs = blobs.with_read_authorization(Arc::new(Grants { db: db.clone() }));
        Self { db, blobs }
    }

    /// The blob service whose downloads this service authorizes.
    pub fn blobs(&self) -> &BlobService {
        &self.blobs
    }

    async fn tenant(&self, org: OrganizationId) -> Result<Tenant, SyncError> {
        Ok(self.db.begin_tenant(org.uuid()).await?)
    }

    /// Store a manifest as the session's current copy. Accepted only from the worker that holds
    /// the run's current attempt, only as the version after the current one, and only when
    /// every chunk it lists is stored for this worker. Sending the current version again with
    /// the same bytes succeeds, so a worker that lost the answer can retry.
    pub async fn accept_manifest(
        &self,
        worker: &WorkerCredential,
        upload: &ManifestUpload,
    ) -> Result<u64, SyncError> {
        if upload.chunks.len() > MAX_CHUNKS || upload.encoded.len() > MAX_MANIFEST_BYTES {
            return Err(SyncError::Invalid("the manifest is too large"));
        }
        session_shape::check_manifest(
            &upload.harness,
            upload
                .files
                .iter()
                .map(|(root, path)| (*root, path.as_str())),
            &upload.harness_session_id,
        )
        .map_err(SyncError::Refused)?;
        let attempt = i32::try_from(upload.attempt).map_err(|_| SyncError::Invalid("attempt"))?;
        let version = i64::try_from(upload.version).map_err(|_| SyncError::Invalid("version"))?;
        let size = i64::try_from(upload.size).map_err(|_| SyncError::Invalid("size"))?;
        let mut tenant = self.tenant(worker.organization_id).await?;
        let Some(session) = tenant.lock_session(upload.session_id.uuid()).await? else {
            return rolled_back(tenant, Err(SyncError::NotFound)).await;
        };
        let Some(run) = tenant.run_holder(upload.run_id.uuid()).await? else {
            return rolled_back(tenant, Err(SyncError::NotFound)).await;
        };
        if run.issue_id != session.issue_id || run.team_id != session.team_id {
            return rolled_back(tenant, Err(SyncError::NotFound)).await;
        }
        if !run.held_by(worker.worker_id.uuid(), attempt) {
            return rolled_back(tenant, Err(SyncError::Stale)).await;
        }
        if version == session.manifest_version {
            let stored = tenant.manifest(session.id, version).await?;
            let answer = match stored {
                Some(row) if row.manifest == upload.encoded => Ok(upload.version),
                _ => Err(SyncError::Stale),
            };
            return rolled_back(tenant, answer).await;
        }
        if version != session.manifest_version + 1 {
            return rolled_back(tenant, Err(SyncError::Stale)).await;
        }
        let missing = tenant
            .chunks_not_held(
                &upload.chunks,
                worker.worker_id.uuid(),
                Some(session.id),
                None,
            )
            .await?;
        if !missing.is_empty() {
            return rolled_back(tenant, Err(SyncError::Missing(hashes(&missing)))).await;
        }
        tenant
            .insert_manifest(&NewManifest {
                session_id: session.id,
                version,
                run_id: upload.run_id.uuid(),
                attempt,
                worker_id: worker.worker_id.uuid(),
                harness_version: &upload.harness_version,
                harness_session_id: &upload.harness_session_id,
                recorded_root: &upload.recorded_root,
                manifest: &upload.encoded,
                chunks: &upload.chunks,
                size,
            })
            .await?;
        tenant.commit().await?;
        Ok(upload.version)
    }

    /// The session's current copy, for the worker that holds the run's current attempt.
    pub async fn current_manifest(
        &self,
        worker: &WorkerCredential,
        session_id: TeamSessionId,
        run_id: RunId,
        attempt: u32,
    ) -> Result<StoredManifest, SyncError> {
        let attempt = i32::try_from(attempt).map_err(|_| SyncError::NotFound)?;
        let mut tenant = self.tenant(worker.organization_id).await?;
        let session = tenant
            .lock_session(session_id.uuid())
            .await?
            .ok_or(SyncError::NotFound)?;
        let run = tenant
            .run_holder(run_id.uuid())
            .await?
            .ok_or(SyncError::NotFound)?;
        if run.issue_id != session.issue_id
            || run.team_id != session.team_id
            || !run.held_by(worker.worker_id.uuid(), attempt)
        {
            return rolled_back(tenant, Err(SyncError::NotFound)).await;
        }
        let row = tenant
            .manifest(session.id, session.manifest_version)
            .await?
            .ok_or(SyncError::NotFound)?;
        tenant.commit().await?;
        Ok(StoredManifest {
            version: u64::try_from(row.version).map_err(internal)?,
            encoded: row.manifest,
        })
    }

    /// A worker restored the platform's copy over files the platform never acknowledged and
    /// kept them aside (section 6.3): recorded so that a person may ask for them.
    pub async fn report_divergence(
        &self,
        worker: &WorkerCredential,
        session_id: TeamSessionId,
        run_id: RunId,
        attempt: u32,
        local_version: u64,
    ) -> Result<(), SyncError> {
        let attempt = i32::try_from(attempt).map_err(|_| SyncError::NotFound)?;
        let local_version =
            i64::try_from(local_version).map_err(|_| SyncError::Invalid("version"))?;
        let mut tenant = self.tenant(worker.organization_id).await?;
        let session = tenant
            .lock_session(session_id.uuid())
            .await?
            .ok_or(SyncError::NotFound)?;
        let run = tenant
            .run_holder(run_id.uuid())
            .await?
            .ok_or(SyncError::NotFound)?;
        if run.issue_id != session.issue_id
            || run.team_id != session.team_id
            || !run.held_by(worker.worker_id.uuid(), attempt)
        {
            return rolled_back(tenant, Err(SyncError::NotFound)).await;
        }
        tenant
            .record_divergence(session.id, worker.worker_id.uuid(), local_version)
            .await?;
        tenant.commit().await?;
        Ok(())
    }

    /// Store a checkpoint as the workspace's latest. Accepted only from the worker that holds
    /// the workspace and, during a run, the run's current attempt on the workspace's issue. A
    /// leftover is accepted instead from the worker an attempt of the workspace's issue was
    /// placed on and that the platform moved on without (fenced or lost), and is stored beside
    /// the workspace's checkpoints (section 5.6, RUN-17). A checkpoint between runs from the
    /// source of a move that took the issue with its last checkpoint, while that source keeps
    /// its copy, is stored the same way (section 6.6).
    pub async fn accept_checkpoint(
        &self,
        worker: &WorkerCredential,
        checkpoint: &Checkpoint,
    ) -> Result<StoredCheckpoint, SyncError> {
        if checkpoint.chunks.len() > MAX_CHUNKS || checkpoint.skipped.len() > 10_000 {
            return Err(SyncError::Invalid("the checkpoint is too large"));
        }
        if checkpoint.tree_id.is_empty() || checkpoint.tree_id.len() > 64 {
            return Err(SyncError::Invalid("tree_id"));
        }
        if checkpoint.base_ref.len() > 256 {
            return Err(SyncError::Invalid("base_ref"));
        }
        let size = i64::try_from(checkpoint.size).map_err(|_| SyncError::Invalid("size"))?;
        let attempt =
            i32::try_from(checkpoint.attempt).map_err(|_| SyncError::Invalid("attempt"))?;
        let worker_id = worker.worker_id.uuid();
        let mut tenant = self.tenant(worker.organization_id).await?;
        let workspace = tenant
            .lock_workspace(checkpoint.workspace_id.uuid())
            .await?
            .ok_or(SyncError::NotFound)?;
        let mut kind = checkpoint.kind;
        if checkpoint.kind == CheckpointKind::Leftover {
            let run_id = checkpoint
                .run_id
                .ok_or(SyncError::Invalid("a leftover names its run and attempt"))?;
            let run = tenant
                .run_holder(run_id.uuid())
                .await?
                .ok_or(SyncError::NotFound)?;
            if run.issue_id != workspace.issue_id
                || !tenant
                    .attempt_left_behind(run_id.uuid(), attempt, worker_id)
                    .await?
            {
                return rolled_back(tenant, Err(SyncError::Stale)).await;
            }
        } else if workspace.worker_id != Some(worker_id) {
            if checkpoint.run_id.is_some()
                || !tenant
                    .source_left_behind(workspace.issue_id, worker_id)
                    .await?
            {
                return rolled_back(tenant, Err(SyncError::Stale)).await;
            }
            kind = CheckpointKind::Leftover;
        } else if let Some(run_id) = checkpoint.run_id {
            let run = tenant
                .run_holder(run_id.uuid())
                .await?
                .ok_or(SyncError::NotFound)?;
            if run.issue_id != workspace.issue_id {
                return rolled_back(tenant, Err(SyncError::NotFound)).await;
            }
            if !run.held_by(worker_id, attempt) {
                return rolled_back(tenant, Err(SyncError::Stale)).await;
            }
        }
        let missing = tenant
            .chunks_not_held(&checkpoint.chunks, worker_id, None, Some(workspace.id))
            .await?;
        if !missing.is_empty() {
            return rolled_back(tenant, Err(SyncError::Missing(hashes(&missing)))).await;
        }
        if let Some(base) = checkpoint.base {
            tenant
                .checkpoint(base.uuid())
                .await?
                .filter(|row| row.workspace_id == workspace.id)
                .ok_or(SyncError::Invalid(
                    "the base checkpoint is not stored for this workspace",
                ))?;
        }
        // A checkpoint arrives over HTTP, on whichever gateway replica the request reaches, so the
        // minor comes from the worker row, where the gateway records it with the connection id,
        // and not from one replica's live connection; a missing minor counts as 1.0.
        let git_operation = match checkpoint.git_operation.as_deref() {
            None if tenant.worker_protocol_minor(worker_id).await?.unwrap_or(0) < 1 => {
                Some(UNKNOWN_GIT_OPERATION)
            }
            named => named,
        };
        let id = CheckpointId::new();
        let seq = tenant
            .insert_checkpoint(&NewCheckpoint {
                id: id.uuid(),
                workspace_id: workspace.id,
                kind: kind.as_str(),
                worker_id,
                run_id: checkpoint.run_id.map(RunId::uuid),
                attempt: checkpoint.run_id.map(|_| attempt),
                base_ref: &checkpoint.base_ref,
                tree_id: &checkpoint.tree_id,
                bundle_hash: checkpoint.bundle_hash,
                chunks: &checkpoint.chunks,
                size,
                skipped: &checkpoint.skipped,
                base_id: checkpoint.base.map(CheckpointId::uuid),
                git_operation,
            })
            .await?;
        tenant.commit().await?;
        Ok(StoredCheckpoint {
            id,
            seq: u64::try_from(seq).map_err(internal)?,
            checkpoint: Checkpoint {
                kind,
                git_operation: git_operation.map(str::to_owned),
                ..checkpoint.clone()
            },
        })
    }

    /// A checkpoint of a workspace, for the worker that holds the workspace.
    pub async fn checkpoint(
        &self,
        worker: &WorkerCredential,
        workspace_id: IssueId,
        checkpoint_id: CheckpointId,
    ) -> Result<StoredCheckpoint, SyncError> {
        let mut tenant = self.tenant(worker.organization_id).await?;
        let workspace = tenant
            .lock_workspace(workspace_id.uuid())
            .await?
            .ok_or(SyncError::NotFound)?;
        if workspace.worker_id != Some(worker.worker_id.uuid()) {
            return rolled_back(tenant, Err(SyncError::NotFound)).await;
        }
        let row = tenant
            .checkpoint(checkpoint_id.uuid())
            .await?
            .filter(|row| row.workspace_id == workspace.id)
            .ok_or(SyncError::NotFound)?;
        tenant.commit().await?;
        let bundle_hash = BlobHash::from_bytes(&row.bundle_hash)
            .ok_or_else(|| internal("a stored bundle hash is not 32 bytes"))?;
        Ok(StoredCheckpoint {
            id: CheckpointId::from_uuid(row.id),
            seq: u64::try_from(row.seq).map_err(internal)?,
            checkpoint: Checkpoint {
                workspace_id,
                run_id: row.run_id.map(RunId::from_uuid),
                attempt: row.attempt.map_or(Ok(0), u32::try_from).map_err(internal)?,
                kind: CheckpointKind::parse(&row.kind),
                base_ref: row.base_ref,
                tree_id: row.tree_id,
                bundle_hash,
                chunks: hashes(&row.chunks),
                size: u64::try_from(row.size).map_err(internal)?,
                skipped: row.skipped,
                base: row.base_id.map(CheckpointId::from_uuid),
                git_operation: row.git_operation,
            },
        })
    }

    /// The issue's workspace, held by `worker` (a placement without a run, such as a restore
    /// command). Returns its id and latest checkpoint.
    pub async fn hold_workspace(
        &self,
        org: OrganizationId,
        issue_id: IssueId,
        worker: WorkerId,
    ) -> Result<(IssueId, Option<CheckpointId>)> {
        let mut tenant = self.db.begin_tenant(org.uuid()).await.map_err(internal)?;
        let row = tenant
            .hold_workspace(issue_id.uuid(), worker.uuid())
            .await
            .map_err(internal)?;
        tenant.commit().await.map_err(internal)?;
        Ok((
            IssueId::from_uuid(row.id),
            row.last_checkpoint_id.map(CheckpointId::from_uuid),
        ))
    }

    /// One retention pass over an organization (section 11.7): manifests beyond the kept
    /// versions, the bundles of sessions whose issue closed long enough ago, checkpoints other
    /// than each workspace's latest and recent run-end ones, and then the chunks none of the
    /// remaining copies, nor an attachment, references, with the content ended attempts
    /// uploaded for their Drive write-backs and no version used; then it sweeps the objects
    /// older than the grace that no index row names.
    pub async fn apply_retention(
        &self,
        org: OrganizationId,
        now: OffsetDateTime,
        policy: &Retention,
    ) -> Result<RetentionReport> {
        let mut tenant = self.db.begin_tenant(org.uuid()).await.map_err(internal)?;
        let pass = async {
            let mut freed = tenant
                .prune_manifests(policy.manifests_kept)
                .await
                .map_err(internal)?;
            freed.extend(
                tenant
                    .expire_session_bundles(now - policy.after_close)
                    .await
                    .map_err(internal)?,
            );
            freed.extend(
                tenant
                    .prune_checkpoints(now - policy.run_end_checkpoints)
                    .await
                    .map_err(internal)?,
            );
            tenant
                .release_ended_drive_uploads()
                .await
                .map_err(internal)?;
            let mut candidates = freed.clone();
            candidates.extend(tenant.released_drive_uploads().await.map_err(internal)?);
            candidates.sort();
            candidates.dedup();
            freed.sort();
            freed.dedup();
            let collected = tenant
                .collect_blobs(&candidates, now - policy.grace)
                .await
                .map_err(internal)?;
            tenant
                .settle_drive_upload_releases()
                .await
                .map_err(internal)?;
            Ok::<_, Error>((freed, collected))
        }
        .await;
        let (freed, collected) = ended(tenant, pass, internal).await?;
        let mut deleted = 0;
        for hash in hashes(&collected) {
            match self.blobs.delete_unindexed_object(org, hash).await {
                Ok(true) => deleted += 1,
                Ok(false) => {}
                Err(error) => {
                    tracing::warn!(%error, %hash, "could not delete an unreferenced object");
                }
            }
        }
        let orphans_deleted = self
            .blobs
            .sweep_unindexed_objects(org, now - policy.grace, policy.sweep_listed)
            .await
            .unwrap_or_else(|error| {
                tracing::warn!(%error, %org, "could not sweep the objects no index row names");
                0
            });
        Ok(RetentionReport {
            chunks_freed: freed.len(),
            objects_deleted: deleted,
            orphans_deleted,
        })
    }

    /// One retention pass, now, over every organization that has had runs.
    pub async fn apply_retention_everywhere(&self, policy: &Retention) -> Result<()> {
        let now = OffsetDateTime::now_utc();
        let orgs = self
            .db
            .system()
            .organizations_with_runs()
            .await
            .map_err(internal)?;
        for org in orgs {
            let org = OrganizationId::from_uuid(org);
            if let Err(error) = self.apply_retention(org, now, policy).await {
                tracing::warn!(%error, %org, "retention failed for an organization");
            }
        }
        Ok(())
    }
}

/// Rolls `tenant` back, and its row locks with it, before the worker gets `answer`. The answer
/// stands when the rollback fails: the connection is dropped then, which ends the transaction.
async fn rolled_back<T>(tenant: Tenant, answer: Result<T, SyncError>) -> Result<T, SyncError> {
    if let Err(error) = tenant.rollback().await {
        tracing::warn!(%error, "cannot roll back a transaction; its connection is dropped");
    }
    answer
}

fn hashes(rows: &[Vec<u8>]) -> Vec<BlobHash> {
    rows.iter()
        .filter_map(|row| BlobHash::from_bytes(row))
        .collect()
}

/// The read check of section 4.5: a chunk of the current manifest of a session whose run
/// attempt the worker holds, or of a checkpoint of a workspace it holds.
struct Grants {
    db: Db,
}

#[async_trait]
impl BlobReadAuthorization for Grants {
    async fn may_read(
        &self,
        worker: &WorkerCredential,
        hash: BlobHash,
    ) -> Result<bool, BlobServiceError> {
        let mut tenant = self.db.begin_tenant(worker.organization_id.uuid()).await?;
        let allowed = tenant
            .worker_may_read(worker.worker_id.uuid(), hash)
            .await?;
        tenant.commit().await?;
        Ok(allowed)
    }
}
