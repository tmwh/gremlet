//! Deliverables: what a team or a person submits on an issue for review, and the reviews of it
//! (architecture section 8, NCW-2, WP-21). A branch's pushed head and a document's texts come
//! from the change report of the run's end. A team's submit holds the run in a deliverable wait,
//! so the issue reads In review; a reviewer's decision wakes the team with the comment.

use gremlet_core::blob::BlobHash;
use gremlet_core::id::{
    AgentId, CommentId, DeliverableId, DeliverableReviewId, IssueId, MemberId, ProjectRepositoryId,
    PullRequestId, RunId,
};
use gremlet_core::model::{TriggerKind, WaitKind};
use gremlet_core::principal::TeamCaller;
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::{
    DeliverableFill, DeliverableReviewRow, DeliverableRow, IssueRow, NewComment, NewDeliverable,
    NewDeliverableReview, PullRequestRow, Tenant,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::OffsetDateTime;
use uuid::Uuid;

use super::change::{RepositoryChanges, is_document};
use super::issue::{Comment, find_row};
use super::orchestration::Wait;
use super::structure::{optional, required};
use crate::notifications::{self, NotificationParts, Raise};
use crate::operation::{
    Audience, Capability, Change, ChangeKind, Cx, Decision, Effect, Exposure, HttpBinding,
    Operation, OperationDef,
};
use crate::orchestration::{Source, WaitSpec, add_trigger, cancel_wait, insert_wait};
use crate::platform::internal;

/// Decided by a person only: never by a team, and never by an agent holding a person's token.
const PERSON_ONLY: Exposure = Exposure {
    api: true,
    mcp_remote: false,
    mcp_injected: false,
    cli: true,
};

const TITLE_MAX_CHARS: usize = 200;
const NOTE_MAX_CHARS: usize = 2000;
const BODY_MAX_CHARS: usize = 8000;
const URL_MAX_CHARS: usize = 2048;
const BRANCH_MAX_CHARS: usize = 255;
const PATH_MAX_CHARS: usize = 4096;
const WAIT_NOTE_MAX_CHARS: usize = 200;

const PULL_REQUEST_LINK: &str =
    "a pull request is submitted with kind pull_request and its url, so the issue owns it";

/// What a deliverable is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeliverableKind {
    /// A pull request the issue owns: opened by the platform, or adopted from its URL.
    PullRequest,
    /// A branch pushed to the repository's remote.
    Branch,
    /// A document file in a repository, such as a Markdown file.
    Document,
    /// A link to something outside the platform.
    Link,
    /// A record of an action the agent took outside the platform, which the platform executes
    /// nothing for: what was done, where if it has an address, and when.
    ExternalAction,
}

impl DeliverableKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::PullRequest => "pull_request",
            Self::Branch => "branch",
            Self::Document => "document",
            Self::Link => "link",
            Self::ExternalAction => "external_action",
        }
    }

    fn parse(text: &str) -> Result<Self> {
        Ok(match text {
            "pull_request" => Self::PullRequest,
            "branch" => Self::Branch,
            "document" => Self::Document,
            "link" => Self::Link,
            "external_action" => Self::ExternalAction,
            _ => return Err(internal(format!("unknown deliverable kind {text}"))),
        })
    }
}

/// Where a deliverable is in its review.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeliverableState {
    /// Waiting for a review.
    Submitted,
    /// A reviewer approved it. Approving merges nothing.
    Approved,
    /// A reviewer asked for changes.
    ChangesRequested,
    /// Taken back by whoever submitted it, or by a person.
    Withdrawn,
}

impl DeliverableState {
    fn as_str(self) -> &'static str {
        match self {
            Self::Submitted => "submitted",
            Self::Approved => "approved",
            Self::ChangesRequested => "changes_requested",
            Self::Withdrawn => "withdrawn",
        }
    }

    fn parse(text: &str) -> Result<Self> {
        Ok(match text {
            "submitted" => Self::Submitted,
            "approved" => Self::Approved,
            "changes_requested" => Self::ChangesRequested,
            "withdrawn" => Self::Withdrawn,
            _ => return Err(internal(format!("unknown deliverable state {text}"))),
        })
    }
}

/// What the platform knows of a branch's or a document's content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ContentState {
    /// Not filled yet: the change report at the end of the submitting run fills it.
    Pending,
    /// Filled: the branch's pushed head, or the document's texts.
    Ready,
    /// The branch was not pushed by the end of the run.
    NotPushed,
    /// The document is over the size the worker sends.
    TooLarge,
    /// The file is binary.
    Binary,
}

impl ContentState {
    fn parse(text: &str) -> Result<Self> {
        Ok(match text {
            "pending" => Self::Pending,
            "ready" => Self::Ready,
            "not_pushed" => Self::NotPushed,
            "too_large" => Self::TooLarge,
            "binary" => Self::Binary,
            _ => return Err(internal(format!("unknown content state {text}"))),
        })
    }
}

/// A reviewer's decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReviewDecision {
    /// Accept the deliverable. Approving merges nothing.
    Approve,
    /// Ask the team for changes; the review's body is posted as a comment and wakes the team.
    RequestChanges,
}

impl ReviewDecision {
    fn as_str(self) -> &'static str {
        match self {
            Self::Approve => "approve",
            Self::RequestChanges => "request_changes",
        }
    }

    fn parse(text: &str) -> Result<Self> {
        Ok(match text {
            "approve" => Self::Approve,
            "request_changes" => Self::RequestChanges,
            _ => return Err(internal(format!("unknown review decision {text}"))),
        })
    }
}

/// One review of a deliverable.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct DeliverableReview {
    /// The review's identifier.
    pub id: DeliverableReviewId,
    /// The deliverable reviewed.
    pub deliverable_id: DeliverableId,
    /// The member who reviewed it.
    pub reviewer_member_id: MemberId,
    /// The decision.
    pub decision: ReviewDecision,
    /// What the reviewer wrote, in Markdown; null when they wrote nothing.
    pub body: Option<String>,
    /// The issue comment the body was posted as; null with no body.
    pub comment_id: Option<CommentId>,
    /// When the review was made.
    pub created_at: Timestamp,
}

impl DeliverableReview {
    fn from_row(row: DeliverableReviewRow) -> Result<Self> {
        Ok(Self {
            id: DeliverableReviewId::from_uuid(row.id),
            deliverable_id: DeliverableId::from_uuid(row.deliverable_id),
            reviewer_member_id: MemberId::from_uuid(row.reviewer_member_id),
            decision: ReviewDecision::parse(&row.decision)?,
            body: row.body,
            comment_id: row.comment_id.map(CommentId::from_uuid),
            created_at: row.created_at.into(),
        })
    }
}

/// A pull request deliverable's pull request, as the platform last saw it on GitHub.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct DeliverablePullRequest {
    /// The pull request's identifier.
    pub id: PullRequestId,
    /// Its number in the repository.
    pub number: i64,
    /// Its address on GitHub.
    pub url: String,
    /// open, closed, or merged.
    pub state: String,
    /// The head commit.
    pub head_sha: String,
}

/// Something submitted on an issue for review.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Deliverable {
    /// The deliverable's identifier.
    pub id: DeliverableId,
    /// The issue it is on.
    pub issue_id: IssueId,
    /// The run that submitted it; null when a person did.
    pub run_id: Option<RunId>,
    /// The agent that submitted it; null when a person did.
    pub submitted_by_agent_id: Option<AgentId>,
    /// The member who submitted it; null when a team did.
    pub submitted_by_member_id: Option<MemberId>,
    /// What it is.
    pub kind: DeliverableKind,
    /// A short title.
    pub title: String,
    /// What the submitter says about it, in Markdown.
    pub note: Option<String>,
    /// Where it is in its review.
    pub state: DeliverableState,
    /// For a branch or a document: the project repository.
    pub repository_id: Option<ProjectRepositoryId>,
    /// For a branch: its name.
    pub branch: Option<String>,
    /// For a document: its path in the repository.
    pub path: Option<String>,
    /// For a link: where it points. For a record of an external action: where it happened, when
    /// the agent gave an address for it.
    pub url: Option<String>,
    /// For a record of an external action: when the agent says the action happened.
    pub action_at: Option<Timestamp>,
    /// For a branch: the pushed head. For a document: the checkout's head when its texts were
    /// read.
    pub head_sha: Option<String>,
    /// For a branch or a document: what the platform knows of its content.
    pub content: Option<ContentState>,
    /// For a pull request: the pull request, whose state is kept apart from the review's.
    pub pull_request: Option<DeliverablePullRequest>,
    /// The newest review; null before the first.
    pub latest_review: Option<DeliverableReview>,
    /// When it was submitted.
    pub created_at: Timestamp,
    /// When it last changed.
    pub updated_at: Timestamp,
}

impl Deliverable {
    fn from_row(
        row: DeliverableRow,
        pull: Option<&PullRequestRow>,
        latest_review: Option<DeliverableReview>,
    ) -> Result<Self> {
        Ok(Self {
            pull_request: pull.map(|pull| DeliverablePullRequest {
                id: PullRequestId::from_uuid(pull.id),
                number: i64::from(pull.number),
                url: pull.url.clone(),
                state: pull.state.clone(),
                head_sha: pull.head_sha.clone(),
            }),
            id: DeliverableId::from_uuid(row.id),
            issue_id: IssueId::from_uuid(row.issue_id),
            run_id: row.run_id.map(RunId::from_uuid),
            submitted_by_agent_id: row.submitted_by_agent_id.map(AgentId::from_uuid),
            submitted_by_member_id: row.submitted_by_member_id.map(MemberId::from_uuid),
            kind: DeliverableKind::parse(&row.kind)?,
            title: row.title,
            note: row.note,
            state: DeliverableState::parse(&row.state)?,
            repository_id: row.repository_id.map(ProjectRepositoryId::from_uuid),
            branch: row.branch,
            path: row.path,
            url: row.url,
            action_at: row.action_at.map(Into::into),
            head_sha: row.head_sha,
            content: row
                .content
                .as_deref()
                .map(ContentState::parse)
                .transpose()?,
            latest_review,
            created_at: row.created_at.into(),
            updated_at: row.updated_at.into(),
        })
    }

    fn change(&self, kind: ChangeKind) -> Result<Change> {
        Change::new(
            "deliverable",
            self.id.uuid(),
            kind,
            format!("deliverable {}", self.title),
            self,
            Audience::issue(self.issue_id),
        )
    }
}

/// A document deliverable's texts, for a rendered preview and a rendered diff. The platform
/// renders nothing: the texts are raw.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct DocumentPreview {
    /// The document's path in the repository.
    pub path: String,
    /// The checkout's head when the texts were read; null until then.
    pub commit: Option<String>,
    /// Whether the texts are here, and when not, why.
    pub state: ContentState,
    /// The document's text; null until it is ready, or when the change deleted it.
    pub preview: Option<String>,
    /// The text it replaces, against the branch's base; null for a new file.
    pub before: Option<String>,
}

/// A deliverable with every review, newest first, and a document's texts.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct DeliverableDetail {
    /// The deliverable.
    pub deliverable: Deliverable,
    /// Every review, newest first.
    pub reviews: Vec<DeliverableReview>,
    /// For a document: its texts.
    pub document: Option<DocumentPreview>,
}

async fn load(cx: &mut Cx, id: DeliverableId, lock: bool) -> Result<(DeliverableRow, IssueRow)> {
    let not_found = || Error::not_found("no deliverable has this id");
    let row = cx
        .tenant()
        .get_deliverable(id.uuid(), lock)
        .await
        .map_err(internal)?
        .ok_or_else(not_found)?;
    let issue = find_row(cx, &IssueId::from_uuid(row.issue_id).to_string())
        .await
        .map_err(|_| not_found())?;
    Ok((row, issue))
}

async fn pull_of(tenant: &mut Tenant, row: &DeliverableRow) -> Result<Option<PullRequestRow>> {
    match row.pull_request_id {
        Some(id) => tenant.pull_request(id).await.map_err(internal),
        None => Ok(None),
    }
}

/// Records a pull request the issue now owns as its deliverable, once; called where
/// pull_request.create opens or adopts one.
pub(crate) async fn record_pull_request(
    cx: &mut Cx,
    caller: &TeamCaller,
    pull: &PullRequestRow,
) -> Result<DeliverableRow> {
    if let Some(row) = cx
        .tenant()
        .deliverable_of_pull_request(pull.id)
        .await
        .map_err(internal)?
    {
        return Ok(row);
    }
    let mut title: String = pull.title.trim().chars().take(TITLE_MAX_CHARS).collect();
    if title.is_empty() {
        title = format!("#{}", pull.number);
    }
    let row = cx
        .tenant()
        .insert_deliverable(&NewDeliverable {
            id: DeliverableId::new().uuid(),
            issue_id: pull.issue_id,
            run_id: Some(caller.run_id.uuid()),
            submitted_by_agent_id: Some(caller.agent_id.uuid()),
            submitted_by_member_id: None,
            kind: DeliverableKind::PullRequest.as_str(),
            title: &title,
            note: None,
            repository_id: None,
            branch: None,
            path: None,
            url: None,
            action_at: None,
            pull_request_id: Some(pull.id),
        })
        .await
        .map_err(internal)?;
    let deliverable = Deliverable::from_row(row.clone(), Some(pull), None)?;
    cx.changed(deliverable.change(ChangeKind::Created)?);
    Ok(row)
}

async fn reviews(tenant: &mut Tenant, ids: &[Uuid]) -> Result<Vec<DeliverableReview>> {
    tenant
        .deliverable_reviews(ids)
        .await
        .map_err(internal)?
        .into_iter()
        .map(DeliverableReview::from_row)
        .collect()
}

async fn detail(cx: &mut Cx, row: DeliverableRow) -> Result<DeliverableDetail> {
    let reviews = reviews(cx.tenant(), &[row.id]).await?;
    let document = if row.kind == "document" {
        let org = cx.principal().org_id();
        let text = async |hash: &Option<Vec<u8>>| -> Result<Option<String>> {
            let Some(hash) = hash.as_deref().and_then(BlobHash::from_bytes) else {
                return Ok(None);
            };
            let bytes = cx
                .blobs()?
                .get(org, hash)
                .await
                .map_err(internal)?
                .ok_or_else(|| internal("a document's text is missing from the store"))?;
            Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
        };
        Some(DocumentPreview {
            path: row.path.clone().unwrap_or_default(),
            commit: row.head_sha.clone(),
            state: ContentState::parse(row.content.as_deref().unwrap_or("pending"))?,
            preview: text(&row.after_blob).await?,
            before: text(&row.before_blob).await?,
        })
    } else {
        None
    };
    let pull = pull_of(cx.tenant(), &row).await?;
    Ok(DeliverableDetail {
        deliverable: Deliverable::from_row(row, pull.as_ref(), reviews.first().cloned())?,
        reviews,
        document,
    })
}

/// What a change report fills a branch or a document with, or nothing when the report does not
/// show it.
fn fill_of<'a>(row: &DeliverableRow, repositories: &'a [RepositoryChanges]) -> Option<Fill<'a>> {
    let repository = repositories
        .iter()
        .find(|r| r.repository_id.map(|id| id.uuid()) == row.repository_id)?;
    if row.kind == "branch" {
        if repository.branch != row.branch {
            return None;
        }
        return Some(match repository.pushed_sha.as_deref() {
            Some(sha) => Fill::new(Some(sha), "ready"),
            None => Fill::new(None, "not_pushed"),
        });
    }
    let path = row.path.as_deref()?;
    let committed = repository.committed.iter().find(|f| f.path == path);
    let latest = repository
        .uncommitted
        .iter()
        .find(|f| f.path == path)
        .or(committed)?;
    let head = repository.head_sha.as_deref();
    if latest.binary {
        return Some(Fill::new(head, "binary"));
    }
    let (Some(before), Some(after)) = (&committed.unwrap_or(latest).document, &latest.document)
    else {
        return Some(Fill::new(head, "too_large"));
    };
    let hash = |hash: &Option<String>| {
        hash.as_deref()
            .and_then(|hash| hash.parse::<BlobHash>().ok())
            .map(|hash| hash.as_bytes().to_vec())
    };
    Some(Fill {
        before_blob: hash(&before.before),
        after_blob: hash(&after.after),
        ..Fill::new(head, "ready")
    })
}

struct Fill<'a> {
    head_sha: Option<&'a str>,
    content: &'static str,
    before_blob: Option<Vec<u8>>,
    after_blob: Option<Vec<u8>>,
}

impl<'a> Fill<'a> {
    fn new(head_sha: Option<&'a str>, content: &'static str) -> Self {
        Self {
            head_sha,
            content,
            before_blob: None,
            after_blob: None,
        }
    }

    async fn apply(&self, tenant: &mut Tenant, id: Uuid) -> Result<DeliverableRow> {
        tenant
            .fill_deliverable(
                id,
                &DeliverableFill {
                    head_sha: self.head_sha,
                    content: self.content,
                    before_blob: self.before_blob.as_deref(),
                    after_blob: self.after_blob.as_deref(),
                },
            )
            .await
            .map_err(internal)
    }
}

/// Fills an issue's submitted branches and documents from a run's change report.
pub(crate) async fn fill_from_report(
    tenant: &mut Tenant,
    issue_id: Uuid,
    repositories: &[RepositoryChanges],
) -> Result<()> {
    for row in tenant
        .lock_unfilled_deliverables(issue_id)
        .await
        .map_err(internal)?
    {
        if let Some(fill) = fill_of(&row, repositories) {
            fill.apply(tenant, row.id).await?;
        }
    }
    Ok(())
}

/// The text a team's next run reads for a review: the deliverable, the decision, and the comment.
pub(crate) fn review_input(payload: &serde_json::Value, comment: Option<&str>) -> String {
    let title = payload["title"].as_str().unwrap_or_default();
    let id = payload["deliverable_id"].as_str().unwrap_or_default();
    let decision = match payload["decision"].as_str() {
        Some("approve") => "approved",
        _ => "asked for changes to",
    };
    let mut text = format!("A reviewer {decision} the deliverable \"{title}\" ({id}).");
    if let Some(comment) = comment {
        text.push_str("\n\n");
        text.push_str(comment);
    }
    text
}

/// What to submit, and where it is.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeliverableSubmitInput {
    /// The issue's identifier (iss_…) or a key it has had, such as GRM-12.
    pub issue: String,
    /// What it is: a pull request, a branch, a document, or a link. A pull request is
    /// submitted by a team, with its url; the issue then owns it, as with pull_request.create.
    pub kind: DeliverableKind,
    /// A short title, 1 to 200 characters.
    pub title: String,
    /// What to say about it, in Markdown, at most 2000 characters.
    pub note: Option<String>,
    /// For a branch or a document: the project repository it is in.
    pub repository_id: Option<ProjectRepositoryId>,
    /// For a branch: the branch's name, as the workspace's checkout has it.
    pub branch: Option<String>,
    /// For a document: its path in the repository, such as docs/plan.md. The extension is .md,
    /// .markdown, .mdx, .txt, .rst, or .adoc.
    pub path: Option<String>,
    /// For a link: an http or https URL. For a pull request: its address on GitHub. For a
    /// record of an external action: where it happened, when the agent has an address for it.
    pub url: Option<String>,
    /// For a record of an external action: when the agent says the action happened, as an RFC
    /// 3339 timestamp. Required for that kind and refused for every other; it may not be in the
    /// future.
    pub action_at: Option<Timestamp>,
}

fn refuse_extra(kind: DeliverableKind, fields: &[(&str, bool)]) -> Result<()> {
    match fields.iter().find(|(_, given)| *given) {
        Some((field, _)) => Err(Error::invalid_input(format!(
            "a {} deliverable takes no {field}",
            kind.as_str()
        ))),
        None => Ok(()),
    }
}

fn looks_like_pull_request(url: &str) -> bool {
    let mut segments = url.split(['/', '?', '#']);
    segments.any(|segment| matches!(segment, "pull" | "pulls" | "merge_requests"))
}

pub struct DeliverableSubmit;

impl Operation for DeliverableSubmit {
    type Input = DeliverableSubmitInput;
    type Output = Deliverable;

    const DEF: OperationDef = OperationDef {
        name: "deliverable.submit",
        summary: "Submit a deliverable for review",
        description: "Submits what the issue's work produced for review: a pushed branch, a \
            document in a repository, a link, or a record of an action taken outside the \
            platform: what was done in its title and note, where in url when the action has an \
            address, and when in action_at. A record executes nothing and reaches nothing, and \
            it goes through the same review as every other kind. A branch's pushed head and a \
            document's text before and after are filled from the change report at the end of the \
            submitting run, \
            so a team's submission reads content: pending until then; a person's is filled from \
            the latest report. A team submits on its own run's issue, and its run then waits for \
            the review, so the issue reads In review; the reviewer's decision wakes the team. A \
            pull request the platform opens with pull_request.create is a deliverable already; \
            one opened some other way is submitted by the team with kind pull_request and its \
            url, and the issue adopts it, titled as on GitHub.",
        http: HttpBinding::post("/v1/issues/{issue}/deliverables").created(),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"issue": "iss_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "kind": "link", "title": "Release notes", "url": "https://example.com/notes"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let issue = find_row(cx, &input.issue).await?;
        let team = cx.principal().team().cloned();
        if let Some(caller) = &team
            && caller.issue_id.uuid() != issue.id
        {
            return Err(Error::forbidden(
                "a team submits deliverables on its own run's issue",
            ));
        }
        let title = required("title", &input.title, TITLE_MAX_CHARS)?;
        let note = optional("note", input.note.as_deref(), NOTE_MAX_CHARS)?;
        let kind = input.kind;
        let extra = |repository: bool, branch: bool, path: bool, url: bool| {
            refuse_extra(
                kind,
                &[
                    ("repository_id", repository && input.repository_id.is_some()),
                    ("branch", branch && input.branch.is_some()),
                    ("path", path && input.path.is_some()),
                    ("url", url && input.url.is_some()),
                ],
            )
        };
        let (mut repository_id, mut branch, mut path, mut url) = (None, None, None, None);
        let action_at = match kind {
            DeliverableKind::ExternalAction => {
                let at = input.action_at.ok_or_else(|| {
                    Error::invalid_input(
                        "a record of an external action says when it happened, in action_at",
                    )
                })?;
                if at.0 > OffsetDateTime::now_utc() {
                    return Err(Error::invalid_input("action_at is not in the future"));
                }
                Some(at.0)
            }
            _ if input.action_at.is_some() => {
                return Err(Error::invalid_input(format!(
                    "a {} deliverable takes no action_at",
                    kind.as_str()
                )));
            }
            _ => None,
        };
        match kind {
            DeliverableKind::PullRequest => {
                extra(true, true, true, false)?;
                let Some(caller) = &team else {
                    return Err(Error::forbidden(
                        "a team submits a pull request, from its run, so the issue owns it",
                    ));
                };
                let link = required(
                    "url",
                    input.url.as_deref().unwrap_or_default(),
                    URL_MAX_CHARS,
                )?;
                let pull = super::pull_request::adopt_submitted(cx, caller, link).await?;
                let row = cx
                    .tenant()
                    .deliverable_of_pull_request(pull.uuid())
                    .await
                    .map_err(internal)?
                    .ok_or_else(|| Error::internal("an adopted pull request has no deliverable"))?;
                let pull = pull_of(cx.tenant(), &row).await?;
                let ids = [row.id];
                let latest = reviews(cx.tenant(), &ids).await?.into_iter().next();
                return Deliverable::from_row(row, pull.as_ref(), latest);
            }
            DeliverableKind::Link => {
                extra(true, true, true, false)?;
                let link = required(
                    "url",
                    input.url.as_deref().unwrap_or_default(),
                    URL_MAX_CHARS,
                )?;
                if !(link.starts_with("https://") || link.starts_with("http://")) {
                    return Err(Error::invalid_input("url must be an http or https URL"));
                }
                if looks_like_pull_request(link) {
                    return Err(Error::invalid_input(PULL_REQUEST_LINK));
                }
                url = Some(link);
            }
            DeliverableKind::ExternalAction => {
                extra(true, true, true, false)?;
                if let Some(given) = input.url.as_deref() {
                    let link = required("url", given, URL_MAX_CHARS)?;
                    if !(link.starts_with("https://") || link.starts_with("http://")) {
                        return Err(Error::invalid_input("url must be an http or https URL"));
                    }
                    url = Some(link);
                }
            }
            DeliverableKind::Branch | DeliverableKind::Document => {
                let id = input.repository_id.ok_or_else(|| {
                    Error::invalid_input(format!(
                        "a {} deliverable names its repository_id",
                        kind.as_str()
                    ))
                })?;
                let repositories = cx
                    .tenant()
                    .list_project_repositories(&[issue.project_id])
                    .await
                    .map_err(internal)?;
                if !repositories.iter().any(|r| r.id == id.uuid()) {
                    return Err(Error::not_found(
                        "the issue's project has no repository with this id",
                    ));
                }
                repository_id = Some(id.uuid());
                if kind == DeliverableKind::Branch {
                    extra(false, false, true, true)?;
                    let name = required(
                        "branch",
                        input.branch.as_deref().unwrap_or_default(),
                        BRANCH_MAX_CHARS,
                    )?;
                    if name.contains(char::is_whitespace) || name.contains("..") {
                        return Err(Error::invalid_input("branch is not a branch name"));
                    }
                    branch = Some(name);
                } else {
                    extra(false, true, false, true)?;
                    let file = required(
                        "path",
                        input.path.as_deref().unwrap_or_default(),
                        PATH_MAX_CHARS,
                    )?;
                    if file.starts_with('/') || file.split('/').any(|part| part == "..") {
                        return Err(Error::invalid_input(
                            "path is relative to the repository and stays inside it",
                        ));
                    }
                    if !is_document(file) {
                        return Err(Error::invalid_input(
                            "a document's path ends in .md, .markdown, .mdx, .txt, .rst, or .adoc",
                        ));
                    }
                    path = Some(file);
                }
            }
        }
        let id = DeliverableId::new();
        let member = cx.principal().member_id().uuid();
        let mut row = cx
            .tenant()
            .insert_deliverable(&NewDeliverable {
                id: id.uuid(),
                issue_id: issue.id,
                run_id: team.as_ref().map(|caller| caller.run_id.uuid()),
                submitted_by_agent_id: team.as_ref().map(|caller| caller.agent_id.uuid()),
                submitted_by_member_id: team.is_none().then_some(member),
                kind: kind.as_str(),
                title,
                note: (!note.is_empty()).then_some(note),
                repository_id,
                branch,
                path,
                url,
                action_at,
                pull_request_id: None,
            })
            .await
            .map_err(internal)?;
        match &team {
            Some(caller) => {
                let note: String = format!("review of {title}")
                    .chars()
                    .take(WAIT_NOTE_MAX_CHARS)
                    .collect();
                let wait = insert_wait(
                    cx.tenant(),
                    &WaitSpec {
                        issue_id: caller.issue_id,
                        kind: WaitKind::Deliverable,
                        created_by_run_id: Some(caller.run_id),
                        waited_issue_id: None,
                        reference: Some(id.to_string()),
                        note: Some(note),
                        due_at: None,
                        max_age: None,
                    },
                )
                .await?;
                let wait = Wait::from_row(wait)?;
                cx.changed(Change::new(
                    "wait",
                    wait.id.uuid(),
                    ChangeKind::Created,
                    "deliverable wait",
                    &wait,
                    Audience::issue(wait.issue_id),
                )?);
            }
            None if row.content.is_some() => {
                let latest = cx
                    .tenant()
                    .workspace_changes(issue.id)
                    .await
                    .map_err(internal)?
                    .into_iter()
                    .next();
                if let Some(latest) = latest {
                    let repositories: Vec<RepositoryChanges> =
                        serde_json::from_value(latest.repositories).map_err(internal)?;
                    if let Some(fill) = fill_of(&row, &repositories) {
                        row = fill.apply(cx.tenant(), row.id).await?;
                    }
                }
            }
            None => {}
        }
        cx.notify(Raise {
            parts: NotificationParts::ReviewRequested {
                deliverable: notifications::headline(&row.title),
            },
            member: issue.responsible_member_id,
            issue: Some(issue.id),
            team: team.as_ref().map(|caller| caller.team_id.uuid()),
            reference: notifications::deliverable_reference(id.uuid()),
            excerpt: row.note.as_deref(),
            actor: team.is_none().then_some(member),
        })
        .await?;
        let deliverable = Deliverable::from_row(row, None, None)?;
        cx.changed(deliverable.change(ChangeKind::Created)?);
        Ok(deliverable)
    }
}

/// The issue whose deliverables to list.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeliverableListInput {
    /// The issue's identifier (iss_…) or a key it has had, such as GRM-12.
    pub issue: String,
}

/// An issue's deliverables, newest first.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DeliverableListing {
    /// The deliverables, each with its newest review.
    pub items: Vec<Deliverable>,
}

pub struct DeliverableList;

impl Operation for DeliverableList {
    type Input = DeliverableListInput;
    type Output = DeliverableListing;

    const DEF: OperationDef = OperationDef {
        name: "deliverable.list",
        summary: "List an issue's deliverables",
        description: "Lists what was submitted on an issue for review, newest first, each with \
            its state and its newest review. Read a deliverable's every review and a document's \
            texts with deliverable.get. Anyone who may read the issue may list them.",
        http: HttpBinding::get("/v1/issues/{issue}/deliverables"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"issue": "iss_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let issue = find_row(cx, &input.issue).await?;
        let rows = cx
            .tenant()
            .deliverables_of_issue(issue.id)
            .await
            .map_err(internal)?;
        let ids: Vec<Uuid> = rows.iter().map(|row| row.id).collect();
        let reviews = reviews(cx.tenant(), &ids).await?;
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            let latest = reviews
                .iter()
                .find(|review| review.deliverable_id.uuid() == row.id)
                .cloned();
            let pull = pull_of(cx.tenant(), &row).await?;
            items.push(Deliverable::from_row(row, pull.as_ref(), latest)?);
        }
        Ok(DeliverableListing { items })
    }
}

/// One deliverable.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeliverableGetInput {
    /// The deliverable's identifier (dlv_…).
    pub id: DeliverableId,
}

pub struct DeliverableGet;

impl Operation for DeliverableGet {
    type Input = DeliverableGetInput;
    type Output = DeliverableDetail;

    const DEF: OperationDef = OperationDef {
        name: "deliverable.get",
        summary: "Get a deliverable",
        description: "Returns a deliverable with every review, newest first, and for a document \
            its raw text and the text it replaces, for a rendered preview and a rendered diff. \
            Anyone who may read the issue may read it.",
        http: HttpBinding::get("/v1/deliverables/{id}"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"id": "dlv_019ad6a0c3e47b2a9f1d5e8c4b7a6d30"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let (row, _) = load(cx, input.id, false).await?;
        detail(cx, row).await
    }
}

/// A decision on a deliverable.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeliverableReviewInput {
    /// The deliverable's identifier (dlv_…).
    pub id: DeliverableId,
    /// Approve it, or ask for changes.
    pub decision: ReviewDecision,
    /// What to tell the team, in Markdown, at most 8000 characters; required to ask for
    /// changes. It is posted as your comment on the issue.
    pub body: Option<String>,
}

pub struct DeliverableReviewDecide;

impl Operation for DeliverableReviewDecide {
    type Input = DeliverableReviewInput;
    type Output = DeliverableDetail;

    const DEF: OperationDef = OperationDef {
        name: "deliverable.review",
        summary: "Review a deliverable",
        description: "Approves a submitted deliverable or asks for changes. The body is posted as \
            the reviewer's comment on the issue, the deliverable's wait resolves, and the issue's \
            team wakes with the decision and the comment. Approving merges nothing. Only a person \
            who may read the issue reviews.",
        http: HttpBinding::post("/v1/deliverables/{id}/reviews"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: PERSON_ONLY,
        example: r#"{"id": "dlv_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "decision": "request_changes", "body": "Cover the retry limit too."}"#,
    };

    async fn authorize(cx: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(if cx.principal().team().is_some() {
            Decision::Deny("only a person reviews a deliverable".to_owned())
        } else {
            Decision::Allow
        })
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let (row, issue) = load(cx, input.id, true).await?;
        if row.state != DeliverableState::Submitted.as_str() {
            return Err(Error::conflict(format!(
                "this deliverable is {}",
                row.state
            )));
        }
        let body = optional("body", input.body.as_deref(), BODY_MAX_CHARS)?;
        if body.is_empty() && input.decision == ReviewDecision::RequestChanges {
            return Err(Error::invalid_input("say what to change in body"));
        }
        let reviewer = cx.principal().member_id().uuid();
        let comment = if body.is_empty() {
            None
        } else {
            let inserted = cx
                .tenant()
                .insert_comment(&NewComment {
                    id: CommentId::new().uuid(),
                    issue_id: issue.id,
                    author_member_id: Some(reviewer),
                    author_agent_id: None,
                    body,
                    delivery: "trigger",
                    client_key: None,
                    mentions: &[],
                })
                .await
                .map_err(internal)?;
            let comment = Comment::from_row(inserted)?;
            comment.changed(cx, ChangeKind::Created)?;
            Some(comment.id.uuid())
        };
        let review = cx
            .tenant()
            .insert_deliverable_review(&NewDeliverableReview {
                id: DeliverableReviewId::new().uuid(),
                deliverable_id: row.id,
                reviewer_member_id: reviewer,
                decision: input.decision.as_str(),
                body: (!body.is_empty()).then_some(body),
                comment_id: comment,
            })
            .await
            .map_err(internal)?;
        let state = match input.decision {
            ReviewDecision::Approve => DeliverableState::Approved,
            ReviewDecision::RequestChanges => DeliverableState::ChangesRequested,
        };
        cx.resolve_notifications(&notifications::deliverable_reference(row.id))
            .await?;
        let team = cx.principal().team().map(|caller| caller.team_id.uuid());
        cx.notify(Raise {
            parts: NotificationParts::ReviewDecided {
                decision: input.decision,
                deliverable: notifications::headline(&row.title),
            },
            member: issue.responsible_member_id,
            issue: Some(issue.id),
            team,
            reference: format!("review:{}", DeliverableReviewId::from_uuid(review.id)),
            excerpt: (!body.is_empty()).then_some(body),
            actor: Some(reviewer),
        })
        .await?;
        let row = cx
            .tenant()
            .set_deliverable_state(row.id, state.as_str())
            .await
            .map_err(internal)?;
        let waits = cx
            .tenant()
            .lock_open_waits_on(
                WaitKind::Deliverable.as_str(),
                None,
                Some(&input.id.to_string()),
            )
            .await
            .map_err(internal)?;
        let mut resolved = None;
        for wait in &waits {
            if cx
                .tenant()
                .resolve_wait(wait.id, "done")
                .await
                .map_err(internal)?
            {
                resolved.get_or_insert(wait.id);
            }
        }
        if issue.assignee_team_id.is_some() {
            add_trigger(
                cx.tenant(),
                issue.id,
                TriggerKind::ReviewDecided,
                json!({
                    "deliverable_id": input.id,
                    "title": row.title,
                    "decision": input.decision,
                    "review_id": DeliverableReviewId::from_uuid(review.id),
                }),
                Source {
                    actor_member_id: Some(reviewer),
                    comment_id: comment,
                    wait_id: resolved,
                },
                &format!("review:{}", review.id),
            )
            .await?;
        }
        let detail = detail(cx, row).await?;
        cx.changed(detail.deliverable.change(ChangeKind::Updated)?);
        Ok(detail)
    }
}

/// The deliverable to take back.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeliverableWithdrawInput {
    /// The deliverable's identifier (dlv_…).
    pub id: DeliverableId,
}

pub struct DeliverableWithdraw;

impl Operation for DeliverableWithdraw {
    type Input = DeliverableWithdrawInput;
    type Output = Deliverable;

    const DEF: OperationDef = OperationDef {
        name: "deliverable.withdraw",
        summary: "Withdraw a deliverable",
        description: "Takes back a deliverable that waits for review. Its wait ends without \
            waking the team. A team withdraws what a team submitted on its own run's issue; a \
            person who may read the issue withdraws any.",
        http: HttpBinding::post("/v1/deliverables/{id}/withdraw"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"id": "dlv_019ad6a0c3e47b2a9f1d5e8c4b7a6d31"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let (row, _) = load(cx, input.id, true).await?;
        if let Some(caller) = cx.principal().team()
            && (caller.issue_id.uuid() != row.issue_id || row.submitted_by_agent_id.is_none())
        {
            return Err(Error::forbidden(
                "a team withdraws only what a team submitted on its own run's issue",
            ));
        }
        if row.state != DeliverableState::Submitted.as_str() {
            return Err(Error::conflict(format!(
                "this deliverable is {}",
                row.state
            )));
        }
        let row = cx
            .tenant()
            .set_deliverable_state(row.id, DeliverableState::Withdrawn.as_str())
            .await
            .map_err(internal)?;
        cx.resolve_notifications(&notifications::deliverable_reference(row.id))
            .await?;
        let waits = cx
            .tenant()
            .lock_open_waits_on(
                WaitKind::Deliverable.as_str(),
                None,
                Some(&input.id.to_string()),
            )
            .await
            .map_err(internal)?;
        for wait in &waits {
            cancel_wait(cx.tenant(), wait).await?;
        }
        let ids = [row.id];
        let latest = reviews(cx.tenant(), &ids).await?.into_iter().next();
        let pull = pull_of(cx.tenant(), &row).await?;
        let deliverable = Deliverable::from_row(row, pull.as_ref(), latest)?;
        cx.changed(deliverable.change(ChangeKind::Updated)?);
        Ok(deliverable)
    }
}
