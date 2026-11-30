use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use gremlet_core::id::{IssueId, MemberId};
use gremlet_core::model::{IssuePriority, IssueStatus};
use gremlet_core::principal::Principal;
use gremlet_core::timestamp::Timestamp;
use gremlet_core::{Error, Result};
use gremlet_db::{IssueRow, NewIssue};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::operation::{
    Capability, Change, ChangeKind, Cx, Decision, Effect, Exposure, HttpBinding, Operation,
    OperationDef,
};
use crate::platform::internal;

const TITLE_MAX_CHARS: usize = 500;
const LIST_DEFAULT_LIMIT: u32 = 50;
const LIST_MAX_LIMIT: u32 = 200;

/// An issue: the unit of work and its record.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Issue {
    /// The issue's identifier.
    pub id: IssueId,
    /// The human key: the organization's prefix and the issue's number, as in `GRM-12`.
    pub key: String,
    /// The issue's number, unique in the organization.
    pub number: i64,
    /// The title.
    pub title: String,
    /// The description, in Markdown. Empty when there is none.
    pub description: String,
    /// Where the issue is in its life.
    pub status: IssueStatus,
    /// How urgent the issue is.
    pub priority: IssuePriority,
    /// The member whose accounts pay for work on the issue and whose permissions bound it.
    pub responsible_member_id: MemberId,
    /// The member who created the issue. Null when a team or the platform created it.
    pub created_by_member_id: Option<MemberId>,
    /// When the issue was created.
    pub created_at: Timestamp,
    /// When the issue last changed.
    pub updated_at: Timestamp,
}

impl Issue {
    fn from_row(row: IssueRow) -> Result<Self> {
        Ok(Self {
            id: IssueId::from_uuid(row.id),
            key: format!("{}-{}", row.issue_prefix, row.number),
            number: row.number,
            title: row.title,
            description: row.description,
            status: row.status.parse().map_err(internal)?,
            priority: row.priority.parse().map_err(internal)?,
            responsible_member_id: MemberId::from_uuid(row.responsible_member_id),
            created_by_member_id: row.created_by_member_id.map(MemberId::from_uuid),
            created_at: row.created_at.into(),
            updated_at: row.updated_at.into(),
        })
    }
}

/// A new issue.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IssueCreateInput {
    /// The title: one line, 1 to 500 characters.
    pub title: String,
    /// The description, in Markdown.
    pub description: Option<String>,
    /// The initial status. Defaults to `todo`.
    pub status: Option<IssueStatus>,
    /// The priority. Defaults to `none`.
    pub priority: Option<IssuePriority>,
}

pub struct IssueCreate;

impl Operation for IssueCreate {
    type Input = IssueCreateInput;
    type Output = Issue;

    const DEF: OperationDef = OperationDef {
        name: "issue.create",
        summary: "Create an issue",
        description: "Creates an issue in the current organization and returns it with its key. \
            The caller becomes the issue's responsible member.",
        http: HttpBinding::post("/v1/issues").created(),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: r#"{"title": "Add a retry to webhook delivery", "priority": "high"}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let title = input.title.trim();
        if title.is_empty() || title.chars().count() > TITLE_MAX_CHARS {
            return Err(Error::invalid_input(format!(
                "title must be 1 to {TITLE_MAX_CHARS} characters"
            )));
        }
        let Principal::Member { member_id, .. } = *cx.principal();
        let row = cx
            .tenant()
            .insert_issue(&NewIssue {
                id: IssueId::new().uuid(),
                title,
                description: input.description.as_deref().unwrap_or_default(),
                status: input.status.unwrap_or(IssueStatus::Todo).as_str(),
                priority: input.priority.unwrap_or(IssuePriority::None).as_str(),
                responsible_member_id: member_id.uuid(),
                created_by_member_id: Some(member_id.uuid()),
            })
            .await
            .map_err(internal)?;
        let issue = Issue::from_row(row)?;
        let label = format!("{} {}", issue.key, issue.title);
        cx.changed(Change::new(
            "issue",
            issue.id.uuid(),
            ChangeKind::Created,
            label,
            &issue,
        )?);
        Ok(issue)
    }
}

/// Which issues to list.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IssueListInput {
    /// Only issues with this status.
    pub status: Option<IssueStatus>,
    /// How many issues to return, 1 to 200. Defaults to 50.
    #[schemars(range(min = 1, max = 200))]
    pub limit: Option<u32>,
    /// The `next_cursor` of the previous page.
    pub cursor: Option<String>,
}

/// One page of issues, newest first.
#[derive(Debug, Serialize, JsonSchema)]
pub struct IssuePage {
    /// The issues on this page.
    pub items: Vec<Issue>,
    /// Pass as `cursor` to get the next page. Null on the last page.
    pub next_cursor: Option<String>,
}

pub struct IssueList;

impl Operation for IssueList {
    type Input = IssueListInput;
    type Output = IssuePage;

    const DEF: OperationDef = OperationDef {
        name: "issue.list",
        summary: "List issues",
        description: "Lists the issues of the current organization that are not archived, newest first, \
            optionally only those with one status. Pages with next_cursor.",
        http: HttpBinding::get("/v1/issues"),
        capability: Capability::Issues,
        effect: Effect::Read,
        exposure: Exposure::ALL,
        example: r#"{"status": "todo", "limit": 20}"#,
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        let limit = input.limit.unwrap_or(LIST_DEFAULT_LIMIT);
        if !(1..=LIST_MAX_LIMIT).contains(&limit) {
            return Err(Error::invalid_input(format!(
                "limit must be 1 to {LIST_MAX_LIMIT}"
            )));
        }
        let before = input.cursor.as_deref().map(decode_cursor).transpose()?;
        let mut rows = cx
            .tenant()
            .list_issues(
                input.status.map(IssueStatus::as_str),
                before,
                i64::from(limit) + 1,
            )
            .await
            .map_err(internal)?;
        let more = rows.len() > limit as usize;
        rows.truncate(limit as usize);
        let next_cursor = rows
            .last()
            .filter(|_| more)
            .map(|row| encode_cursor(row.number));
        Ok(IssuePage {
            items: rows
                .into_iter()
                .map(Issue::from_row)
                .collect::<Result<_>>()?,
            next_cursor,
        })
    }
}

fn encode_cursor(number: i64) -> String {
    URL_SAFE_NO_PAD.encode(format!("issue:{number}"))
}

fn decode_cursor(cursor: &str) -> Result<i64> {
    URL_SAFE_NO_PAD
        .decode(cursor)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|text| text.strip_prefix("issue:")?.parse().ok())
        .ok_or_else(|| Error::invalid_input("cursor is not one this API returned"))
}
