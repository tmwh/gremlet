//! The write-back of a run's Drives (architecture section 8.8, Appendix A): at the run's end the
//! worker reports what changed under `drive/` in its workspace, after uploading the content,
//! and the platform answers with what it did with each file.

use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{post, put};

use gremlet_core::ErrorCode;
use gremlet_core::blob::{BlobHash, MAX_WORKER_BLOB_BYTES};
use gremlet_ops::{ReportedDriveChange, ReportedDriveChanges};
use gremlet_proto::paths;
use gremlet_proto::v1;

use crate::Gateway;
use crate::blobs::{Worker, take_upload};
use crate::http::{Failure, Proto, busy, decode};

/// A report lists at most 10,000 changes of a few hundred bytes each.
const MAX_BODY_BYTES: usize = 16 * 1024 * 1024;

pub(crate) fn router() -> Router<Gateway> {
    Router::new()
        .route(
            &format!("{}{{run}}/drive", paths::RUN_PREFIX),
            post(put_drive_changes),
        )
        .route(
            &format!("{}{{run}}/drive/{{attempt}}/{{hash}}", paths::RUN_PREFIX),
            put(put_drive_content),
        )
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
}

/// Content a run's write-back uses, uploaded for the run's attempt.
async fn put_drive_content(
    State(gateway): State<Gateway>,
    Worker(worker): Worker,
    Path((run, attempt, hash)): Path<(String, u32, String)>,
    headers: axum::http::HeaderMap,
    body: axum::body::Body,
) -> Response {
    let Some(platform) = gateway.runs() else {
        return Failure(StatusCode::SERVICE_UNAVAILABLE, "runs are not served here")
            .into_response();
    };
    let (Ok(run), Ok(hash)) = (run.parse(), hash.parse::<BlobHash>()) else {
        return Failure(StatusCode::NOT_FOUND, "not found").into_response();
    };
    let (_slot, body) =
        match take_upload(&gateway, &worker, &headers, body, MAX_WORKER_BLOB_BYTES).await {
            Ok(taken) => taken,
            Err(failure) => return failure.into_response(),
        };
    match platform
        .accept_drive_content(&worker, run, attempt, hash, body)
        .await
    {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => failed(error),
    }
}

/// The status and message for a refused Drive request.
fn failed(error: gremlet_core::Error) -> Response {
    let status = match error.code {
        ErrorCode::InvalidInput => StatusCode::BAD_REQUEST,
        ErrorCode::NotFound => StatusCode::NOT_FOUND,
        ErrorCode::Conflict => StatusCode::PRECONDITION_FAILED,
        ErrorCode::TryAgain => return busy(error.message),
        _ => {
            tracing::error!(%error, "a run's Drive request failed");
            StatusCode::INTERNAL_SERVER_ERROR
        }
    };
    (status, error.message).into_response()
}

async fn put_drive_changes(
    State(gateway): State<Gateway>,
    Worker(worker): Worker,
    Path(run): Path<String>,
    body: Bytes,
) -> Response {
    let Some(platform) = gateway.runs() else {
        return Failure(StatusCode::SERVICE_UNAVAILABLE, "runs are not served here")
            .into_response();
    };
    let report = match reported(&run, body) {
        Ok(report) => report,
        Err(failure) => return failure.into_response(),
    };
    match platform.accept_drive_changes(&worker, report).await {
        Ok(outcomes) => Proto(v1::DriveChangesResult {
            outcomes: outcomes
                .into_iter()
                .map(|outcome| v1::DriveOutcome {
                    scope: outcome.scope,
                    path: outcome.path,
                    version: outcome
                        .version
                        .and_then(|v| u32::try_from(v).ok())
                        .unwrap_or_default(),
                    replaced_version: outcome
                        .replaced_version
                        .and_then(|v| u32::try_from(v).ok())
                        .unwrap_or_default(),
                    refused: outcome.refused.unwrap_or_default(),
                    deleted: outcome.deleted,
                })
                .collect(),
        })
        .into_response(),
        Err(error) => failed(error),
    }
}

/// The report in `body`, for the run of the path.
fn reported(run: &str, body: Bytes) -> Result<ReportedDriveChanges, Failure> {
    let report: v1::DriveChanges = decode(body)?;
    if report.run_id != run {
        return Err(Failure(
            StatusCode::BAD_REQUEST,
            "the report names another run",
        ));
    }
    Ok(ReportedDriveChanges {
        run_id: run
            .parse()
            .map_err(|_| Failure(StatusCode::NOT_FOUND, "not found"))?,
        attempt: report.attempt,
        abandoned: (!report.abandoned.is_empty()).then_some(report.abandoned),
        changes: report
            .changes
            .into_iter()
            .map(|change| {
                let sha256 = if change.deleted || change.link || change.sha256.is_empty() {
                    None
                } else {
                    Some(BlobHash::from_bytes(&change.sha256).ok_or(Failure(
                        StatusCode::BAD_REQUEST,
                        "a written file's hash is not 32 bytes",
                    ))?)
                };
                Ok(ReportedDriveChange {
                    scope: change.scope,
                    path: change.path,
                    base_version: change.base_version,
                    sha256,
                    size: change.size,
                    deleted: change.deleted,
                    link: change.link,
                })
            })
            .collect::<Result<_, Failure>>()?,
    })
}

#[cfg(test)]
mod tests {
    use prost::Message;

    use super::*;

    fn body(run: &str, sha256: Vec<u8>) -> Bytes {
        v1::DriveChanges {
            run_id: run.to_owned(),
            attempt: 1,
            changes: vec![v1::DriveChange {
                scope: "team".into(),
                path: "big.bin".into(),
                sha256,
                size: 8_000_000,
                ..Default::default()
            }],
            ..Default::default()
        }
        .encode_to_vec()
        .into()
    }

    #[test]
    fn a_change_past_the_limits_comes_without_a_hash_and_a_short_hash_is_refused() {
        let run = gremlet_core::id::RunId::new().to_string();
        let report = reported(&run, body(&run, Vec::new()))
            .map_err(|f| f.1)
            .unwrap();
        assert_eq!(report.changes[0].sha256, None);
        assert_eq!(report.changes[0].size, 8_000_000);
        let hash = BlobHash::digest(b"x");
        let report = reported(&run, body(&run, hash.as_bytes().to_vec()))
            .map_err(|f| f.1)
            .unwrap();
        assert_eq!(report.changes[0].sha256, Some(hash));
        assert!(matches!(
            reported(&run, body(&run, vec![1; 5])),
            Err(Failure(StatusCode::BAD_REQUEST, _))
        ));
    }
}
