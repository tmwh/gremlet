//! What a run changed in its workspace, as the worker reports it at the run's end (sections 6.5
//! and WP-21): the platform keeps it, so that people read an issue's changes while the worker
//! is offline.

use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;

use gremlet_core::ErrorCode;
use gremlet_core::id::ProjectRepositoryId;
use gremlet_ops::{
    CommitSummary, DiffState, FileChange, FileStatus, ReportedChanges, RepositoryChanges,
};
use gremlet_proto::paths;
use gremlet_proto::v1;

use crate::Gateway;
use crate::blobs::Worker;
use crate::http::{Failure, decode};

/// A report holds at most 4 MiB of diffs and 4 MiB of document texts, plus its lists.
const MAX_BODY_BYTES: usize = 12 * 1024 * 1024;

pub(crate) fn router() -> Router<Gateway> {
    Router::new()
        .route(
            &format!("{}{{workspace}}/changes", paths::WORKSPACE_PREFIX),
            post(put_changes),
        )
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
}

fn text(value: String) -> Option<String> {
    (!value.is_empty()).then_some(value)
}

fn file(file: v1::FileChange) -> Result<FileChange, Failure> {
    let status = match file.status() {
        v1::FileStatus::Added => FileStatus::Added,
        v1::FileStatus::Modified => FileStatus::Modified,
        v1::FileStatus::Deleted => FileStatus::Deleted,
        v1::FileStatus::Renamed => FileStatus::Renamed,
        v1::FileStatus::Copied => FileStatus::Copied,
        v1::FileStatus::TypeChanged => FileStatus::TypeChanged,
        v1::FileStatus::Untracked => FileStatus::Untracked,
        v1::FileStatus::Unspecified => {
            return Err(Failure(StatusCode::BAD_REQUEST, "a file has no status"));
        }
    };
    let diff = match file.diff() {
        v1::DiffState::Stored => DiffState::Stored,
        v1::DiffState::TooLarge => DiffState::TooLarge,
        v1::DiffState::Binary => DiffState::Binary,
        v1::DiffState::NotStored | v1::DiffState::Unspecified => DiffState::NotStored,
    };
    Ok(FileChange {
        status,
        old_path: text(file.old_path),
        additions: (!file.binary).then_some(file.additions),
        deletions: (!file.binary).then_some(file.deletions),
        binary: file.binary,
        diff,
        diff_bytes: (file.diff_bytes > 0).then_some(file.diff_bytes),
        text: (diff == DiffState::Stored)
            .then(|| String::from_utf8_lossy(&file.diff_text).into_owned()),
        document: None,
        before_text: file
            .before_text
            .map(|text| String::from_utf8_lossy(&text).into_owned()),
        after_text: file
            .after_text
            .map(|text| String::from_utf8_lossy(&text).into_owned()),
        path: file.path,
    })
}

fn repository(repository: v1::RepositoryChanges) -> Result<RepositoryChanges, Failure> {
    let files = |files: Vec<v1::FileChange>| files.into_iter().map(file).collect::<Result<_, _>>();
    Ok(RepositoryChanges {
        repository_id: if repository.repository_id.is_empty() {
            None
        } else {
            Some(
                repository
                    .repository_id
                    .parse::<ProjectRepositoryId>()
                    .map_err(|_| Failure(StatusCode::BAD_REQUEST, "invalid repository id"))?,
            )
        },
        remote_url: repository.url,
        path: repository.path,
        branch: text(repository.branch),
        base_ref: repository.base_ref,
        base_sha: text(repository.base_sha),
        head_sha: text(repository.head_sha),
        pushed_sha: text(repository.pushed_sha),
        commits: repository
            .commits
            .into_iter()
            .map(|commit| CommitSummary {
                sha: commit.sha,
                author_name: commit.author_name,
                author_email: commit.author_email,
                authored_at: commit
                    .authored_at
                    .and_then(|t| std::time::SystemTime::try_from(t).ok())
                    .map(|t| time::OffsetDateTime::from(t).into()),
                subject: commit.subject,
                run_id: None,
            })
            .collect(),
        commits_truncated: repository.commits_truncated,
        committed: files(repository.committed)?,
        uncommitted: files(repository.uncommitted)?,
        files_truncated: repository.files_truncated,
    })
}

async fn put_changes(
    State(gateway): State<Gateway>,
    Worker(worker): Worker,
    Path(workspace): Path<String>,
    body: Bytes,
) -> Response {
    let Some(platform) = gateway.runs() else {
        return Failure(StatusCode::SERVICE_UNAVAILABLE, "runs are not served here")
            .into_response();
    };
    let report = match reported(&workspace, body) {
        Ok(report) => report,
        Err(failure) => return failure.into_response(),
    };
    match platform.accept_changes(&worker, report).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => {
            let status = match error.code {
                ErrorCode::InvalidInput => StatusCode::BAD_REQUEST,
                ErrorCode::NotFound => StatusCode::NOT_FOUND,
                ErrorCode::Conflict => StatusCode::PRECONDITION_FAILED,
                _ => {
                    tracing::error!(%error, "could not store a run's changes");
                    StatusCode::INTERNAL_SERVER_ERROR
                }
            };
            (status, error.message).into_response()
        }
    }
}

/// The report in `body`, for the workspace of the path.
fn reported(workspace: &str, body: Bytes) -> Result<ReportedChanges, Failure> {
    let report: v1::WorkspaceChanges = decode(body)?;
    if report.workspace_id != workspace {
        return Err(Failure(
            StatusCode::BAD_REQUEST,
            "the report names another workspace",
        ));
    }
    Ok(ReportedChanges {
        workspace_id: workspace
            .parse()
            .map_err(|_| Failure(StatusCode::NOT_FOUND, "not found"))?,
        run_id: report
            .run_id
            .parse()
            .map_err(|_| Failure(StatusCode::BAD_REQUEST, "invalid run id"))?,
        attempt: report.attempt,
        repositories: report
            .repositories
            .into_iter()
            .map(repository)
            .collect::<Result<_, _>>()?,
    })
}
