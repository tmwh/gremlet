//! Session manifests and workspace checkpoints over HTTPS (sections 4.5, 6.2, and 6.5). The
//! bytes travel as chunks through the blob endpoints; these endpoints carry the manifests that
//! reference them, and answer each one, so that a worker learns at once whether its copy became
//! current, which chunks it still has to upload, or that it no longer holds the attempt.

use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use prost::Message as _;
use serde::Deserialize;

use gremlet_core::blob::BlobHash;
use gremlet_core::id::{CheckpointId, IssueId, RunId, TeamSessionId};
use gremlet_core::session_shape::SessionRoot;
use gremlet_ops::{Checkpoint, CheckpointKind, ManifestUpload, SessionService, SyncError};
use gremlet_proto::v1::{
    self, BundleRoot, CheckpointReady, CheckpointReceipt, ManifestReceipt, MissingChunks,
    SessionDivergence, SessionManifest,
};
use gremlet_proto::{CONTENT_TYPE, paths};

use crate::Gateway;
use crate::blobs::Worker;
use crate::http::{Failure, Proto, decode};

pub(crate) fn router() -> Router<Gateway> {
    Router::new()
        .route(
            &format!("{}{{session}}/manifest", paths::SESSION_PREFIX),
            get(current_manifest).put(put_manifest),
        )
        .route(
            &format!("{}{{session}}/divergence", paths::SESSION_PREFIX),
            post(divergence),
        )
        .route(
            &format!("{}{{workspace}}/checkpoints", paths::WORKSPACE_PREFIX),
            post(put_checkpoint),
        )
        .route(
            &format!(
                "{}{{workspace}}/checkpoints/{{checkpoint}}",
                paths::WORKSPACE_PREFIX
            ),
            get(checkpoint),
        )
        .layer(DefaultBodyLimit::max(gremlet_ops::MAX_MANIFEST_BYTES))
}

fn service(gateway: &Gateway) -> Result<&SessionService, Failure> {
    gateway.inner.sessions.as_ref().ok_or(Failure(
        StatusCode::SERVICE_UNAVAILABLE,
        "session storage is not configured",
    ))
}

const NOT_FOUND: Failure = Failure(StatusCode::NOT_FOUND, "not found");

fn id<T: std::str::FromStr>(text: &str) -> Result<T, Failure> {
    text.parse().map_err(|_| NOT_FOUND)
}

fn run_id(text: &str) -> Result<RunId, Failure> {
    text.parse()
        .map_err(|_| Failure(StatusCode::BAD_REQUEST, "invalid run id"))
}

fn chunk(bytes: &[u8]) -> Result<BlobHash, Failure> {
    BlobHash::from_bytes(bytes).ok_or(Failure(
        StatusCode::BAD_REQUEST,
        "a chunk hash is not 32 bytes",
    ))
}

/// The answer to a refused manifest or checkpoint.
enum Refused {
    Missing(Vec<BlobHash>),
    Failure(Failure),
    Rejected(String),
}

impl IntoResponse for Refused {
    fn into_response(self) -> Response {
        match self {
            Self::Missing(hashes) => (
                StatusCode::CONFLICT,
                [(header::CONTENT_TYPE, CONTENT_TYPE)],
                MissingChunks {
                    chunks: hashes.iter().map(|h| h.as_bytes().to_vec()).collect(),
                }
                .encode_to_vec(),
            )
                .into_response(),
            Self::Failure(failure) => failure.into_response(),
            Self::Rejected(reason) => (StatusCode::BAD_REQUEST, reason).into_response(),
        }
    }
}

impl From<Failure> for Refused {
    fn from(failure: Failure) -> Self {
        Self::Failure(failure)
    }
}

impl From<SyncError> for Refused {
    fn from(error: SyncError) -> Self {
        match error {
            SyncError::Missing(hashes) => Self::Missing(hashes),
            SyncError::NotFound => Self::Failure(NOT_FOUND),
            SyncError::Stale => Self::Failure(Failure(
                StatusCode::PRECONDITION_FAILED,
                "a newer copy is current, or this worker does not hold the attempt",
            )),
            SyncError::Invalid(reason) => Self::Failure(Failure(StatusCode::BAD_REQUEST, reason)),
            SyncError::Refused(reason) => Self::Rejected(reason),
            SyncError::Internal(error) => {
                tracing::error!(%error, "session storage failed");
                Self::Failure(Failure(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "session storage failed",
                ))
            }
        }
    }
}

async fn put_manifest(
    State(gateway): State<Gateway>,
    Worker(worker): Worker,
    Path(session): Path<String>,
    body: Bytes,
) -> Result<Proto<ManifestReceipt>, Refused> {
    let sessions = service(&gateway)?;
    let session_id: TeamSessionId = id(&session)?;
    let encoded = body.to_vec();
    let manifest: SessionManifest = decode(body)?;
    if manifest.session_id != session {
        return Err(Failure(
            StatusCode::BAD_REQUEST,
            "the manifest names another session",
        )
        .into());
    }
    let mut chunks = Vec::new();
    let mut size = 0u64;
    let mut files = Vec::with_capacity(manifest.files.len());
    for file in &manifest.files {
        let root = match file.root() {
            BundleRoot::AccountHome => SessionRoot::AccountHome,
            BundleRoot::Meta => SessionRoot::Meta,
            BundleRoot::Unspecified => {
                return Err(
                    Failure(StatusCode::BAD_REQUEST, "a manifest file names no root").into(),
                );
            }
        };
        files.push((root, file.path.clone()));
        size = size.saturating_add(file.size);
        for hash in &file.chunks {
            chunks.push(chunk(hash)?);
        }
    }
    let origin = manifest.origin.unwrap_or_default();
    let upload = ManifestUpload {
        session_id,
        run_id: run_id(&manifest.run_id)?,
        attempt: manifest.attempt,
        version: manifest.version,
        chunks,
        size,
        harness: origin.harness,
        harness_version: origin.harness_version,
        harness_session_id: origin.harness_session_id,
        recorded_root: origin.workspace_root,
        files,
        encoded,
    };
    let version = sessions.accept_manifest(&worker, &upload).await?;
    Ok(Proto(ManifestReceipt { version }))
}

#[derive(Deserialize)]
struct AttemptQuery {
    run_id: String,
    attempt: u32,
}

async fn current_manifest(
    State(gateway): State<Gateway>,
    Worker(worker): Worker,
    Path(session): Path<String>,
    Query(query): Query<AttemptQuery>,
) -> Result<Response, Refused> {
    let sessions = service(&gateway)?;
    let stored = sessions
        .current_manifest(
            &worker,
            id(&session)?,
            run_id(&query.run_id)?,
            query.attempt,
        )
        .await?;
    Ok(([(header::CONTENT_TYPE, CONTENT_TYPE)], stored.encoded).into_response())
}

async fn divergence(
    State(gateway): State<Gateway>,
    Worker(worker): Worker,
    Path(session): Path<String>,
    body: Bytes,
) -> Result<StatusCode, Refused> {
    let sessions = service(&gateway)?;
    let report: SessionDivergence = decode(body)?;
    sessions
        .report_divergence(
            &worker,
            id(&session)?,
            run_id(&report.run_id)?,
            report.attempt,
            report.local_version,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

fn kind(kind: v1::CheckpointKind) -> CheckpointKind {
    match kind {
        v1::CheckpointKind::RunEnd => CheckpointKind::RunEnd,
        v1::CheckpointKind::Move => CheckpointKind::Move,
        v1::CheckpointKind::Manual => CheckpointKind::Manual,
        v1::CheckpointKind::Leftover => CheckpointKind::Leftover,
        v1::CheckpointKind::Auto | v1::CheckpointKind::Unspecified => CheckpointKind::Auto,
    }
}

fn proto_kind(kind: CheckpointKind) -> v1::CheckpointKind {
    match kind {
        CheckpointKind::Auto => v1::CheckpointKind::Auto,
        CheckpointKind::RunEnd => v1::CheckpointKind::RunEnd,
        CheckpointKind::Move => v1::CheckpointKind::Move,
        CheckpointKind::Manual => v1::CheckpointKind::Manual,
        CheckpointKind::Leftover => v1::CheckpointKind::Leftover,
    }
}

async fn put_checkpoint(
    State(gateway): State<Gateway>,
    Worker(worker): Worker,
    Path(workspace): Path<String>,
    body: Bytes,
) -> Result<Proto<CheckpointReceipt>, Refused> {
    let sessions = service(&gateway)?;
    let workspace_id: IssueId = id(&workspace)?;
    let ready: CheckpointReady = decode(body)?;
    if ready.workspace_id != workspace {
        return Err(Failure(
            StatusCode::BAD_REQUEST,
            "the checkpoint names another workspace",
        )
        .into());
    }
    let run = if ready.run_id.is_empty() {
        None
    } else {
        Some(run_id(&ready.run_id)?)
    };
    let checkpoint = Checkpoint {
        workspace_id,
        run_id: run,
        attempt: ready.attempt,
        kind: kind(ready.kind()),
        base_ref: ready.base_ref,
        tree_id: ready.tree_id,
        bundle_hash: chunk(&ready.bundle_sha256)?,
        chunks: ready
            .chunks
            .iter()
            .map(|c| chunk(c))
            .collect::<Result<_, _>>()?,
        size: ready.size,
        skipped: ready.skipped,
        git_operation: match ready.git_operation.as_str() {
            "" => None,
            "merge" | "rebase" | "cherry_pick" | "revert" => Some(ready.git_operation),
            _ => return Err(Failure(StatusCode::BAD_REQUEST, "unknown git operation").into()),
        },
        base: if ready.base_checkpoint_id.is_empty() {
            None
        } else {
            Some(
                ready
                    .base_checkpoint_id
                    .parse()
                    .map_err(|_| Failure(StatusCode::BAD_REQUEST, "invalid base checkpoint id"))?,
            )
        },
    };
    let stored = sessions.accept_checkpoint(&worker, &checkpoint).await?;
    Ok(Proto(CheckpointReceipt {
        checkpoint_id: stored.id.to_string(),
        seq: stored.seq,
    }))
}

async fn checkpoint(
    State(gateway): State<Gateway>,
    Worker(worker): Worker,
    Path((workspace, checkpoint)): Path<(String, String)>,
) -> Result<Proto<CheckpointReady>, Refused> {
    let sessions = service(&gateway)?;
    let checkpoint_id: CheckpointId = id(&checkpoint)?;
    let stored = sessions
        .checkpoint(&worker, id(&workspace)?, checkpoint_id)
        .await?;
    let c = stored.checkpoint;
    Ok(Proto(CheckpointReady {
        run_id: c.run_id.map(|r| r.to_string()).unwrap_or_default(),
        attempt: c.attempt,
        workspace_id: workspace,
        bundle_sha256: c.bundle_hash.as_bytes().to_vec(),
        base_ref: c.base_ref,
        tree_id: c.tree_id,
        chunks: c.chunks.iter().map(|h| h.as_bytes().to_vec()).collect(),
        size: c.size,
        kind: proto_kind(c.kind).into(),
        skipped: c.skipped,
        checkpoint_id: stored.id.to_string(),
        base_checkpoint_id: c.base.map(|b| b.to_string()).unwrap_or_default(),
        git_operation: c.git_operation.unwrap_or_default(),
    }))
}
