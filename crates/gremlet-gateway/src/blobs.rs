use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, FromRequestParts, Path, State};
use axum::http::{StatusCode, header, request::Parts};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use gremlet_core::blob::{BlobHash, MAX_WORKER_BLOB_BYTES};
use gremlet_core::worker::WorkerCredential;
use gremlet_ops::{BlobService, BlobServiceError};
use gremlet_proto::paths;

use crate::Gateway;
use crate::http::{Failure, TOO_MANY_UPLOADS, authenticated_worker, busy};

pub(crate) fn router() -> Router<Gateway> {
    Router::new()
        .route(
            &format!("{}{{hash}}", paths::BLOB_PREFIX),
            get(download).head(exists).put(upload),
        )
        .layer(DefaultBodyLimit::max(MAX_WORKER_BLOB_BYTES))
        .layer(axum::middleware::map_response(no_cache))
}

async fn no_cache(mut response: Response) -> Response {
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    response
}

pub(crate) struct Worker(pub(crate) WorkerCredential);

impl FromRequestParts<Gateway> for Worker {
    type Rejection = Failure;

    async fn from_request_parts(parts: &mut Parts, gateway: &Gateway) -> Result<Self, Failure> {
        authenticated_worker(gateway, &parts.headers)
            .await
            .map(|(credential, _)| Self(credential))
    }
}

struct Hash(BlobHash);

impl FromRequestParts<Gateway> for Hash {
    type Rejection = Failure;

    async fn from_request_parts(parts: &mut Parts, gateway: &Gateway) -> Result<Self, Failure> {
        let invalid = |_| Failure(StatusCode::BAD_REQUEST, "invalid blob hash");
        let Path(text) = Path::<String>::from_request_parts(parts, gateway)
            .await
            .map_err(invalid)?;
        text.parse()
            .map(Self)
            .map_err(|_| Failure(StatusCode::BAD_REQUEST, "invalid blob hash"))
    }
}

fn service(gateway: &Gateway) -> Result<&BlobService, Failure> {
    gateway.inner.blobs.as_ref().ok_or(Failure(
        StatusCode::SERVICE_UNAVAILABLE,
        "blob storage is not configured",
    ))
}

impl From<BlobServiceError> for Failure {
    fn from(error: BlobServiceError) -> Self {
        match error {
            BlobServiceError::HashMismatch => Self(
                StatusCode::UNPROCESSABLE_ENTITY,
                "the blob bytes do not match the hash",
            ),
            BlobServiceError::Size => Self(StatusCode::PAYLOAD_TOO_LARGE, "the blob is too large"),
            _ => {
                tracing::error!(%error, "blob request failed");
                Self(StatusCode::INTERNAL_SERVER_ERROR, "blob storage failed")
            }
        }
    }
}

async fn upload(
    State(gateway): State<Gateway>,
    Worker(worker): Worker,
    Hash(hash): Hash,
    body: Bytes,
) -> Result<Response, Failure> {
    let service = service(&gateway)?;
    let Some(_slot) = gateway.upload_slot(worker.worker_id) else {
        return Ok(busy(TOO_MANY_UPLOADS));
    };
    match service.upload(&worker, hash, body).await {
        Ok(()) => Ok(StatusCode::NO_CONTENT.into_response()),
        Err(error @ BlobServiceError::Busy) => Ok(busy(error.to_string())),
        Err(error) => Err(error.into()),
    }
}

async fn exists(
    State(gateway): State<Gateway>,
    Worker(worker): Worker,
    Hash(hash): Hash,
) -> Result<StatusCode, Failure> {
    let exists = service(&gateway)?.has_for_worker(&worker, hash).await?;
    Ok(if exists {
        StatusCode::OK
    } else {
        StatusCode::NOT_FOUND
    })
}

async fn download(
    State(gateway): State<Gateway>,
    Worker(worker): Worker,
    Hash(hash): Hash,
) -> Result<Response, Failure> {
    let bytes = service(&gateway)?
        .download(&worker, hash)
        .await?
        .ok_or(Failure(StatusCode::NOT_FOUND, "no such blob"))?;
    Ok(([(header::CONTENT_TYPE, "application/octet-stream")], bytes).into_response())
}
