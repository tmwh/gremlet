//! What runs changed in their issues' workspaces (architecture section 6.5, WP-21): the worker
//! reports each run's branch, commits, and committed and uncommitted files at the run's end, and
//! the platform keeps them, so that a person reads them while the worker is offline.

use gremlet_core::blob::BlobHash;
use gremlet_core::id::{IssueId, ProjectRepositoryId, RunId, WorkerId};
use gremlet_core::timestamp::Timestamp;
use gremlet_core::worker::WorkerCredential;
use gremlet_core::{Error, Result};
use gremlet_db::{NewChangeDiff, NewWorkspaceChange, WorkspaceChangeRow};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::issue::find_row;
use super::worker::MEMBERS_ONLY;
use crate::operation::{Capability, Cx, Decision, Effect, HttpBinding, Operation, OperationDef};
use crate::platform::{Platform, internal};

/// The most a stored diff of one file may hold, in bytes.
pub const DIFF_LIMIT_BYTES: u64 = 256 * 1024;
/// The most diff text one report may hold, in bytes.
pub const REPORT_DIFF_LIMIT_BYTES: u64 = 4 * 1024 * 1024;
/// The most files one list of a checkout holds.
pub const MAX_FILES: usize = 1000;
/// The most commits a checkout lists.
pub const MAX_COMMITS: usize = 200;
/// The most one side of a document file's text may hold, in bytes.
pub const DOCUMENT_LIMIT_BYTES: u64 = 256 * 1024;
/// The most document text one report may hold, in bytes, apart from its diffs.
pub const REPORT_DOCUMENT_LIMIT_BYTES: u64 = 4 * 1024 * 1024;
/// The extensions of the files whose texts a report carries, for a rendered preview.
pub const DOCUMENT_EXTENSIONS: [&str; 6] = ["md", "markdown", "mdx", "txt", "rst", "adoc"];
const MAX_REPOSITORIES: usize = 64;
const MAX_TEXT: usize = 4096;

/// Whether a path names a document file, by its extension.
pub fn is_document(path: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            DOCUMENT_EXTENSIONS
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

/// How a file changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FileStatus {
    Added,
    Modified,
    Deleted,
    Renamed,
    Copied,
    TypeChanged,
    /// A new file git does not track yet; only among the uncommitted changes.
    Untracked,
}

/// Whether a file's diff can be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DiffState {
    /// Stored: `issue.change_diff` returns it.
    Stored,
    /// Larger than 256 KiB.
    TooLarge,
    /// A binary file: no text diff.
    Binary,
    /// The report reached its limits (4 MiB of diffs, or 300 diffs per list) before this file.
    NotStored,
}

/// One changed file of a checkout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FileChange {
    /// Relative to the checkout.
    pub path: String,
    /// The path before a rename or a copy.
    pub old_path: Option<String>,
    /// How the file changed.
    pub status: FileStatus,
    /// Lines added; null for a binary file.
    pub additions: Option<u32>,
    /// Lines removed; null for a binary file.
    pub deletions: Option<u32>,
    /// Whether git treats the file as binary.
    pub binary: bool,
    /// Whether `issue.change_diff` returns the file's diff, and when not, why.
    pub diff: DiffState,
    /// The size of the file's diff in bytes; null when it was never measured.
    pub diff_bytes: Option<u64>,
    /// The diff, as reported; kept apart from the report.
    #[serde(skip)]
    pub text: Option<String>,
    /// For a document file (Markdown or another text format) that the worker sent the texts
    /// of, where they are kept; null for any other file, or a document over the size limit.
    pub document: Option<DocumentTexts>,
    /// A document's text before the change, as reported; kept apart from the report.
    #[serde(skip)]
    pub before_text: Option<String>,
    /// A document's text after the change, as reported; kept apart from the report.
    #[serde(skip)]
    pub after_text: Option<String>,
}

/// Where a document file's texts are kept: hashes in the organization's content store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DocumentTexts {
    /// The hash of the text the change replaced; null for a new file.
    pub before: Option<String>,
    /// The hash of the text after the change; null for a deleted file.
    pub after: Option<String>,
}

/// One commit on the branch since its base.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CommitSummary {
    /// The commit's full hash.
    pub sha: String,
    /// The author's name as the commit records it.
    pub author_name: String,
    /// The author's email as the commit records it.
    pub author_email: String,
    /// When the commit was authored, as the commit records it.
    pub authored_at: Option<Timestamp>,
    /// The first line of the message.
    pub subject: String,
    /// The run whose report first listed the commit, among the reports kept: the run that made
    /// it, unless that report is no longer kept. Set when the report is read.
    #[serde(default)]
    pub run_id: Option<RunId>,
}

/// One checkout of the workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RepositoryChanges {
    /// The project's repository; null when the worker did not name it.
    pub repository_id: Option<ProjectRepositoryId>,
    /// The repository's remote URL.
    pub remote_url: String,
    /// The checkout's directory in the workspace; empty for the root.
    pub path: String,
    /// Null when HEAD is detached.
    pub branch: Option<String>,
    /// The branch the workspace was made from; empty for the remote's default.
    pub base_ref: String,
    /// Where the branch left the base: the merge base of the head with the base.
    pub base_sha: Option<String>,
    /// The checkout's HEAD.
    pub head_sha: Option<String>,
    /// The remote branch's head as the worker's copy last saw it; null when never pushed.
    pub pushed_sha: Option<String>,
    /// The commits from the base to the head, newest first.
    pub commits: Vec<CommitSummary>,
    /// More than 200 commits: only the newest are listed.
    pub commits_truncated: bool,
    /// The files the commits changed, from the base to the head.
    pub committed: Vec<FileChange>,
    /// The files changed since the head and not committed: staged, unstaged and untracked;
    /// ignored files are left out.
    pub uncommitted: Vec<FileChange>,
    /// A list was cut at 1,000 files.
    pub files_truncated: bool,
}

/// A worker's report of what one run attempt changed, as the gateway decoded it.
#[derive(Debug, Clone)]
pub struct ReportedChanges {
    pub workspace_id: IssueId,
    pub run_id: RunId,
    pub attempt: u32,
    pub repositories: Vec<RepositoryChanges>,
}

fn check_text(field: &str, value: &str) -> Result<()> {
    if value.len() > MAX_TEXT {
        return Err(Error::invalid_input(format!("{field} is too long")));
    }
    Ok(())
}

fn check_files(files: &[FileChange], budget: &mut u64, documents: &mut u64) -> Result<()> {
    if files.len() > MAX_FILES {
        return Err(Error::invalid_input("too many files in one list"));
    }
    for file in files {
        check_text("path", &file.path)?;
        if let Some(old) = &file.old_path {
            check_text("old_path", old)?;
        }
        let stored = file.diff == DiffState::Stored;
        if stored != file.text.is_some() {
            return Err(Error::invalid_input(format!(
                "{}: a stored diff comes with its text, and only then",
                file.path
            )));
        }
        if let Some(text) = &file.text {
            let size = text.len() as u64;
            if size > DIFF_LIMIT_BYTES || size > *budget {
                return Err(Error::invalid_input(format!(
                    "{}: the diff is over the limit",
                    file.path
                )));
            }
            *budget -= size;
        }
        if file.document.is_some() {
            return Err(Error::invalid_input(
                "the platform says where a document is kept",
            ));
        }
        for text in [&file.before_text, &file.after_text].into_iter().flatten() {
            let size = text.len() as u64;
            if !is_document(&file.path) || file.binary {
                return Err(Error::invalid_input(format!(
                    "{}: only a document file carries its texts",
                    file.path
                )));
            }
            if size > DOCUMENT_LIMIT_BYTES || size > *documents {
                return Err(Error::invalid_input(format!(
                    "{}: the document is over the limit",
                    file.path
                )));
            }
            *documents -= size;
        }
    }
    let mut paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
    paths.sort_unstable();
    if paths.windows(2).any(|w| w[0] == w[1]) {
        return Err(Error::invalid_input("a file is listed twice"));
    }
    Ok(())
}

async fn keep_text(
    blobs: &crate::blobs::BlobService,
    org: gremlet_core::id::OrganizationId,
    text: Option<String>,
) -> Result<Option<String>> {
    let Some(text) = text else {
        return Ok(None);
    };
    let hash = BlobHash::digest(text.as_bytes());
    blobs
        .put(org, hash, bytes::Bytes::from(text))
        .await
        .map_err(internal)?;
    Ok(Some(hash.to_string()))
}

impl Platform {
    /// Store what a run attempt changed in its workspace, replacing an earlier report of the same
    /// attempt. Accepted only from the worker that holds the workspace and the attempt.
    pub async fn accept_changes(
        &self,
        worker: &WorkerCredential,
        mut report: ReportedChanges,
    ) -> Result<()> {
        if report.repositories.len() > MAX_REPOSITORIES {
            return Err(Error::invalid_input("too many checkouts"));
        }
        let mut budget = REPORT_DIFF_LIMIT_BYTES;
        let mut documents = REPORT_DOCUMENT_LIMIT_BYTES;
        for repository in &report.repositories {
            check_text("path", &repository.path)?;
            check_text("remote_url", &repository.remote_url)?;
            check_text("base_ref", &repository.base_ref)?;
            if repository.commits.len() > MAX_COMMITS {
                return Err(Error::invalid_input("too many commits"));
            }
            for commit in &repository.commits {
                check_text("subject", &commit.subject)?;
                check_text("author", &commit.author_name)?;
                check_text("author", &commit.author_email)?;
            }
            check_files(&repository.committed, &mut budget, &mut documents)?;
            check_files(&repository.uncommitted, &mut budget, &mut documents)?;
        }
        self.keep_documents(worker.organization_id, &mut report)
            .await?;
        let attempt = i32::try_from(report.attempt)
            .ok()
            .filter(|a| *a > 0)
            .ok_or_else(|| Error::invalid_input("attempt"))?;
        let worker_id = worker.worker_id.uuid();
        let mut tenant = self
            .database()
            .begin_tenant(worker.organization_id.uuid())
            .await
            .map_err(internal)?;
        let workspace = tenant
            .lock_workspace(report.workspace_id.uuid())
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::not_found("no workspace has this id"))?;
        let run = tenant
            .run_holder(report.run_id.uuid())
            .await
            .map_err(internal)?
            .ok_or_else(|| Error::not_found("no run has this id"))?;
        if run.issue_id != workspace.issue_id {
            return Err(Error::not_found("the run is not the workspace's issue's"));
        }
        if workspace.worker_id != Some(worker_id) || !run.held_by(worker_id, attempt) {
            return Err(Error::conflict(
                "this worker does not hold the workspace and the run's attempt",
            ));
        }
        let mut diffs = Vec::new();
        for repository in &report.repositories {
            let repository_id = repository
                .repository_id
                .map(|id| id.to_string())
                .unwrap_or_default();
            for (scope, files) in [
                ("committed", &repository.committed),
                ("uncommitted", &repository.uncommitted),
            ] {
                for file in files {
                    if let Some(text) = &file.text {
                        diffs.push((repository_id.clone(), scope, file.path.as_str(), text));
                    }
                }
            }
        }
        let summary = serde_json::to_value(&report.repositories).map_err(internal)?;
        tenant
            .replace_workspace_change(
                &NewWorkspaceChange {
                    id: uuid::Uuid::now_v7(),
                    issue_id: workspace.issue_id,
                    run_id: report.run_id.uuid(),
                    attempt,
                    worker_id,
                    repositories: &summary,
                },
                &diffs
                    .iter()
                    .map(|(repository_id, scope, path, diff)| NewChangeDiff {
                        repository_id,
                        scope,
                        path,
                        diff,
                    })
                    .collect::<Vec<_>>(),
            )
            .await
            .map_err(internal)?;
        super::deliverable::fill_from_report(&mut tenant, workspace.issue_id, &report.repositories)
            .await?;
        tenant.commit().await.map_err(internal)
    }

    /// Puts each document's texts in the content store and notes their hashes on its entry. With
    /// no content store configured, the texts are dropped.
    async fn keep_documents(
        &self,
        org: gremlet_core::id::OrganizationId,
        report: &mut ReportedChanges,
    ) -> Result<()> {
        for repository in &mut report.repositories {
            for files in [&mut repository.committed, &mut repository.uncommitted] {
                for file in files.iter_mut() {
                    let before = file.before_text.take();
                    let after = file.after_text.take();
                    if before.is_none() && after.is_none() {
                        continue;
                    }
                    let Some(blobs) = self.blobs() else {
                        continue;
                    };
                    file.document = Some(DocumentTexts {
                        before: keep_text(blobs, org, before).await?,
                        after: keep_text(blobs, org, after).await?,
                    });
                }
            }
        }
        Ok(())
    }
}

/// Where the issue's workspace is now, as the platform knows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceState {
    /// A worker holds it: in use, waiting, or parked on that worker.
    Held,
    /// The issue closed and its workspace was released.
    Released,
    /// The issue never had one.
    None,
}

/// One run attempt of the issue with a report.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ChangeReportEntry {
    /// The run that reported.
    pub run_id: RunId,
    /// The run's attempt that reported.
    pub attempt: u32,
    /// When the platform stored the report.
    pub reported_at: Timestamp,
}

/// The issue, and optionally one of its runs.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IssueChangesInput {
    /// The issue's identifier (iss_…) or a key it has had, such as GRM-12.
    pub issue: String,
    /// Only this run's report; without it, the latest.
    pub run_id: Option<RunId>,
}

/// What a run changed in the issue's workspace.
#[derive(Debug, Serialize, JsonSchema)]
pub struct IssueChanges {
    /// The issue.
    pub issue_id: IssueId,
    /// The run whose end this report is; null when no run has reported yet.
    pub run_id: Option<RunId>,
    /// The run's attempt that reported; null with no report.
    pub attempt: Option<u32>,
    /// When the platform stored the report; null with no report.
    pub reported_at: Option<Timestamp>,
    /// The worker that reported it.
    pub worker_id: Option<WorkerId>,
    /// Where the workspace is now.
    pub workspace: WorkspaceState,
    /// Every run attempt of the issue with a report, newest first; the newest 20 are kept.
    pub reports: Vec<ChangeReportEntry>,
    /// Each checkout of the workspace.
    pub repositories: Vec<RepositoryChanges>,
}

fn pick(rows: &[WorkspaceChangeRow], run_id: Option<RunId>) -> Result<Option<&WorkspaceChangeRow>> {
    match run_id {
        None => Ok(rows.first()),
        Some(run) => rows
            .iter()
            .find(|row| row.run_id == run.uuid())
            .map(Some)
            .ok_or_else(|| Error::not_found("this run of the issue reported no changes")),
    }
}

fn repositories_of(row: &WorkspaceChangeRow) -> Result<Vec<RepositoryChanges>> {
    serde_json::from_value(row.repositories.clone()).map_err(internal)
}

pub struct IssueChangesGet;

impl Operation for IssueChangesGet {
    type Input = IssueChangesInput;
    type Output = IssueChanges;

    const DEF: OperationDef = OperationDef {
        name: "issue.changes",
        summary: "Get what a run changed in an issue's workspace",
        description: "Returns, for each checkout of the issue's workspace, the branch and its base, \
            the commits since the base, and the committed and uncommitted files with their \
            lines added and removed, as the worker reported them at the end of a run: the \
            latest run's, or the given run's. The report is kept by the platform, so it reads \
            the same while the worker is offline or after the workspace was released. Read one \
            file's diff with issue.change_diff. Anyone who may read the issue may read it.",
        http: HttpBinding::get("/v1/issues/{issue}/changes"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: MEMBERS_ONLY,
        example: r#"{"issue": "iss_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let issue = find_row(cx, &input.issue).await?;
        let rows = cx
            .tenant()
            .workspace_changes(issue.id)
            .await
            .map_err(internal)?;
        let workspace = match cx
            .tenant()
            .workspace_holder(issue.id)
            .await
            .map_err(internal)?
        {
            Some(Some(_)) => WorkspaceState::Held,
            Some(None) => WorkspaceState::Released,
            None => WorkspaceState::None,
        };
        let reports = rows
            .iter()
            .map(|row| ChangeReportEntry {
                run_id: RunId::from_uuid(row.run_id),
                attempt: u32::try_from(row.attempt).unwrap_or(0),
                reported_at: row.reported_at.into(),
            })
            .collect();
        let chosen = pick(&rows, input.run_id)?;
        let mut repositories = chosen.map(repositories_of).transpose()?.unwrap_or_default();
        if repositories.iter().any(|r| !r.commits.is_empty()) {
            let mut first_seen = std::collections::HashMap::new();
            for row in rows.iter().rev() {
                for repository in repositories_of(row)? {
                    for commit in repository.commits {
                        first_seen.entry(commit.sha).or_insert(row.run_id);
                    }
                }
            }
            for commit in repositories.iter_mut().flat_map(|r| r.commits.iter_mut()) {
                commit.run_id = first_seen.get(&commit.sha).copied().map(RunId::from_uuid);
            }
        }
        Ok(IssueChanges {
            issue_id: IssueId::from_uuid(issue.id),
            run_id: chosen.map(|row| RunId::from_uuid(row.run_id)),
            attempt: chosen.map(|row| u32::try_from(row.attempt).unwrap_or(0)),
            reported_at: chosen.map(|row| row.reported_at.into()),
            worker_id: chosen.and_then(|row| row.worker_id.map(WorkerId::from_uuid)),
            workspace,
            reports,
            repositories,
        })
    }
}

/// Which file's diff, in which report.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IssueChangeDiffInput {
    /// The issue's identifier (iss_…) or a key it has had.
    pub issue: String,
    /// The run whose report to read; without it, the latest.
    pub run_id: Option<RunId>,
    /// The checkout's repository; null for a checkout the worker did not name.
    pub repository_id: Option<ProjectRepositoryId>,
    /// `committed` (from the base to the head) or `uncommitted`.
    pub scope: ChangeScope,
    /// The file's path in the checkout, as the report lists it.
    pub path: String,
}

/// Which list of a checkout a file is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChangeScope {
    Committed,
    Uncommitted,
}

impl ChangeScope {
    fn as_str(self) -> &'static str {
        match self {
            Self::Committed => "committed",
            Self::Uncommitted => "uncommitted",
        }
    }
}

/// One file's diff.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ChangeDiff {
    /// The file's path in the checkout.
    pub path: String,
    /// The path before a rename or a copy.
    pub old_path: Option<String>,
    /// The list of the checkout the file is in.
    pub scope: ChangeScope,
    /// How the file changed.
    pub status: FileStatus,
    /// Whether git treats the file as binary.
    pub binary: bool,
    /// Whether the text is here; when it is not, why.
    pub state: DiffState,
    /// The size of the diff in bytes; null when it was never measured.
    pub size_bytes: Option<u64>,
    /// The most one file's diff may hold.
    pub limit_bytes: u64,
    /// The file's `git diff` output, headers included; null unless `state` is `stored`.
    pub diff: Option<String>,
}

pub struct IssueChangeDiff;

impl Operation for IssueChangeDiff {
    type Input = IssueChangeDiffInput;
    type Output = ChangeDiff;

    const DEF: OperationDef = OperationDef {
        name: "issue.change_diff",
        summary: "Get one file's diff from what a run changed",
        description: "Returns the unified diff of one file listed by issue.changes, from the \
            latest report or the given run's. A diff over 256 KiB, a binary file, or a file \
            past the report's limits comes back without text and says which. Anyone who may \
            read the issue may read it.",
        http: HttpBinding::get("/v1/issues/{issue}/changes/diff"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: MEMBERS_ONLY,
        example: r#"{"issue": "iss_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "repository_id": "rep_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "scope": "committed", "path": "README.md"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let (report_id, file) = listed_file(cx, &input).await?;
        let diff = if file.diff == DiffState::Stored {
            cx.tenant()
                .workspace_change_diff(
                    report_id,
                    &input
                        .repository_id
                        .map(|id| id.to_string())
                        .unwrap_or_default(),
                    input.scope.as_str(),
                    &file.path,
                )
                .await
                .map_err(internal)?
        } else {
            None
        };
        Ok(ChangeDiff {
            path: file.path,
            old_path: file.old_path,
            scope: input.scope,
            status: file.status,
            binary: file.binary,
            state: file.diff,
            size_bytes: file.diff_bytes,
            limit_bytes: DIFF_LIMIT_BYTES,
            diff,
        })
    }
}

/// The report the input names and its entry for the file, when the caller may read the issue.
async fn listed_file(
    cx: &mut Cx,
    input: &IssueChangeDiffInput,
) -> Result<(uuid::Uuid, FileChange)> {
    let issue = find_row(cx, &input.issue).await?;
    let rows = cx
        .tenant()
        .workspace_changes(issue.id)
        .await
        .map_err(internal)?;
    let not_found = || Error::not_found("the report lists no such file");
    let row = pick(&rows, input.run_id)?.ok_or_else(not_found)?;
    let file = repositories_of(row)?
        .into_iter()
        .find(|r| r.repository_id == input.repository_id)
        .and_then(|r| {
            let files = match input.scope {
                ChangeScope::Committed => r.committed,
                ChangeScope::Uncommitted => r.uncommitted,
            };
            files.into_iter().find(|f| f.path == input.path)
        })
        .ok_or_else(not_found)?;
    Ok((row.id, file))
}

/// A changed document's two texts, for a rendered view of what changed. The platform renders
/// nothing: the texts are raw.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ChangeDocument {
    /// The file's path in the checkout.
    pub path: String,
    /// The path before a rename or a copy.
    pub old_path: Option<String>,
    /// The list of the checkout the file is in.
    pub scope: ChangeScope,
    /// How the file changed.
    pub status: FileStatus,
    /// The text the change replaced; null for a new file.
    pub before: Option<String>,
    /// The text after the change; null for a deleted file.
    pub after: Option<String>,
}

pub struct IssueChangeDocument;

impl Operation for IssueChangeDocument {
    type Input = IssueChangeDiffInput;
    type Output = ChangeDocument;

    const DEF: OperationDef = OperationDef {
        name: "issue.change_document",
        summary: "Get a changed document's texts before and after",
        description: "Returns both texts of one document file listed by issue.changes (an entry \
            whose document field is set: Markdown or another text format, each side at most \
            256 KiB), from the latest report or the given run's, so a client can render what \
            changed. A file the report keeps no texts of is not found. Anyone who may read the \
            issue may read it.",
        http: HttpBinding::get("/v1/issues/{issue}/changes/document"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: MEMBERS_ONLY,
        example: r#"{"issue": "iss_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "repository_id": "rep_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "scope": "committed", "path": "docs/plan.md"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let (_, file) = listed_file(cx, &input).await?;
        let texts = file
            .document
            .ok_or_else(|| Error::not_found("the report keeps no texts of this file"))?;
        let org = cx.principal().org_id();
        let text = async |hash: Option<String>| -> Result<Option<String>> {
            let Some(hash) = hash else {
                return Ok(None);
            };
            let hash = hash.parse::<BlobHash>().map_err(internal)?;
            let bytes = cx
                .blobs()?
                .get(org, hash)
                .await
                .map_err(internal)?
                .ok_or_else(|| internal("a document's text is missing from the store"))?;
            Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
        };
        let before = text(texts.before).await?;
        let after = text(texts.after).await?;
        Ok(ChangeDocument {
            path: file.path,
            old_path: file.old_path,
            scope: input.scope,
            status: file.status,
            before,
            after,
        })
    }
}
