//! What a team or a person submits on an issue for review, and the reviews of it (NCW-2, WP-21).

use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Error, Tenant};

/// One deliverable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliverableRow {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub run_id: Option<Uuid>,
    pub submitted_by_agent_id: Option<Uuid>,
    pub submitted_by_member_id: Option<Uuid>,
    pub kind: String,
    pub title: String,
    pub note: Option<String>,
    pub state: String,
    pub repository_id: Option<Uuid>,
    pub branch: Option<String>,
    pub path: Option<String>,
    pub url: Option<String>,
    /// For a record of an external action: when the agent says the action happened.
    pub action_at: Option<OffsetDateTime>,
    pub pull_request_id: Option<Uuid>,
    pub head_sha: Option<String>,
    pub content: Option<String>,
    pub before_blob: Option<Vec<u8>>,
    pub after_blob: Option<Vec<u8>>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

/// A deliverable to record.
#[derive(Debug, Clone)]
pub struct NewDeliverable<'a> {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub run_id: Option<Uuid>,
    pub submitted_by_agent_id: Option<Uuid>,
    pub submitted_by_member_id: Option<Uuid>,
    /// `pull_request`, `branch`, `document`, `link`, or `external_action`.
    pub kind: &'a str,
    pub title: &'a str,
    pub note: Option<&'a str>,
    pub repository_id: Option<Uuid>,
    pub branch: Option<&'a str>,
    pub path: Option<&'a str>,
    pub url: Option<&'a str>,
    /// For a record of an external action: when the agent says the action happened.
    pub action_at: Option<OffsetDateTime>,
    pub pull_request_id: Option<Uuid>,
}

/// What a change report filled a branch or a document with.
#[derive(Debug, Clone)]
pub struct DeliverableFill<'a> {
    pub head_sha: Option<&'a str>,
    /// `pending`, `ready`, `not_pushed`, `too_large`, or `binary`.
    pub content: &'a str,
    pub before_blob: Option<&'a [u8]>,
    pub after_blob: Option<&'a [u8]>,
}

/// One review of a deliverable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliverableReviewRow {
    pub id: Uuid,
    pub deliverable_id: Uuid,
    pub reviewer_member_id: Uuid,
    pub decision: String,
    pub body: Option<String>,
    pub comment_id: Option<Uuid>,
    pub created_at: OffsetDateTime,
}

/// A review to record.
#[derive(Debug, Clone)]
pub struct NewDeliverableReview<'a> {
    pub id: Uuid,
    pub deliverable_id: Uuid,
    pub reviewer_member_id: Uuid,
    /// `approve` or `request_changes`.
    pub decision: &'a str,
    pub body: Option<&'a str>,
    pub comment_id: Option<Uuid>,
}

impl Tenant {
    /// Record a deliverable in the state `submitted`; a branch or a document starts `pending`.
    pub async fn insert_deliverable(
        &mut self,
        new: &NewDeliverable<'_>,
    ) -> Result<DeliverableRow, Error> {
        let org = self.org_id;
        sqlx::query_as!(
            DeliverableRow,
            r#"
            INSERT INTO deliverable (id, org_id, issue_id, run_id, submitted_by_agent_id,
                submitted_by_member_id, kind, title, note, repository_id, branch, path, url,
                action_at, pull_request_id, content)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15,
                CASE WHEN $7 IN ('branch', 'document') THEN 'pending' END)
            RETURNING id, issue_id, run_id, submitted_by_agent_id, submitted_by_member_id, kind,
                title, note, state, repository_id, branch, path, url, action_at, pull_request_id, head_sha,
                content, before_blob, after_blob, created_at, updated_at
            "#,
            new.id,
            org,
            new.issue_id,
            new.run_id,
            new.submitted_by_agent_id,
            new.submitted_by_member_id,
            new.kind,
            new.title,
            new.note,
            new.repository_id,
            new.branch,
            new.path,
            new.url,
            new.action_at,
            new.pull_request_id,
        )
        .fetch_one(self.conn())
        .await
    }

    /// An issue's deliverables, newest first.
    pub async fn deliverables_of_issue(
        &mut self,
        issue_id: Uuid,
    ) -> Result<Vec<DeliverableRow>, Error> {
        sqlx::query_as!(
            DeliverableRow,
            r#"
            SELECT id, issue_id, run_id, submitted_by_agent_id, submitted_by_member_id, kind,
                title, note, state, repository_id, branch, path, url, action_at, pull_request_id, head_sha,
                content, before_blob, after_blob, created_at, updated_at
            FROM deliverable WHERE issue_id = $1
            ORDER BY created_at DESC, id DESC
            "#,
            issue_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// An issue's submitted branches and documents that a change report may still fill, locked
    /// until the transaction ends.
    pub async fn lock_unfilled_deliverables(
        &mut self,
        issue_id: Uuid,
    ) -> Result<Vec<DeliverableRow>, Error> {
        sqlx::query_as!(
            DeliverableRow,
            r#"
            SELECT id, issue_id, run_id, submitted_by_agent_id, submitted_by_member_id, kind,
                title, note, state, repository_id, branch, path, url, action_at, pull_request_id, head_sha,
                content, before_blob, after_blob, created_at, updated_at
            FROM deliverable
            WHERE issue_id = $1 AND state = 'submitted' AND content IN ('pending', 'not_pushed')
            ORDER BY created_at, id
            FOR UPDATE
            "#,
            issue_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// One deliverable, locked until the transaction ends when `lock` is set.
    pub async fn get_deliverable(
        &mut self,
        id: Uuid,
        lock: bool,
    ) -> Result<Option<DeliverableRow>, Error> {
        if lock {
            sqlx::query_as!(
                DeliverableRow,
                r#"
                SELECT id, issue_id, run_id, submitted_by_agent_id, submitted_by_member_id, kind,
                title, note, state, repository_id, branch, path, url, action_at, pull_request_id, head_sha,
                content, before_blob, after_blob, created_at, updated_at
                FROM deliverable WHERE id = $1 FOR UPDATE
                "#,
                id,
            )
            .fetch_optional(self.conn())
            .await
        } else {
            sqlx::query_as!(
                DeliverableRow,
                r#"
                SELECT id, issue_id, run_id, submitted_by_agent_id, submitted_by_member_id, kind,
                title, note, state, repository_id, branch, path, url, action_at, pull_request_id, head_sha,
                content, before_blob, after_blob, created_at, updated_at
                FROM deliverable WHERE id = $1
                "#,
                id,
            )
            .fetch_optional(self.conn())
            .await
        }
    }

    /// The deliverable a pull request is.
    pub async fn deliverable_of_pull_request(
        &mut self,
        pull_request_id: Uuid,
    ) -> Result<Option<DeliverableRow>, Error> {
        sqlx::query_as!(
            DeliverableRow,
            r#"
            SELECT id, issue_id, run_id, submitted_by_agent_id, submitted_by_member_id, kind,
                title, note, state, repository_id, branch, path, url, action_at, pull_request_id, head_sha,
                content, before_blob, after_blob, created_at, updated_at
            FROM deliverable WHERE pull_request_id = $1
            "#,
            pull_request_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Set a deliverable's state.
    pub async fn set_deliverable_state(
        &mut self,
        id: Uuid,
        state: &str,
    ) -> Result<DeliverableRow, Error> {
        sqlx::query_as!(
            DeliverableRow,
            r#"
            UPDATE deliverable SET state = $2, updated_at = now() WHERE id = $1
            RETURNING id, issue_id, run_id, submitted_by_agent_id, submitted_by_member_id, kind,
                title, note, state, repository_id, branch, path, url, action_at, pull_request_id, head_sha,
                content, before_blob, after_blob, created_at, updated_at
            "#,
            id,
            state,
        )
        .fetch_one(self.conn())
        .await
    }

    /// Fill a branch or a document from a change report.
    pub async fn fill_deliverable(
        &mut self,
        id: Uuid,
        fill: &DeliverableFill<'_>,
    ) -> Result<DeliverableRow, Error> {
        sqlx::query_as!(
            DeliverableRow,
            r#"
            UPDATE deliverable
            SET head_sha = $2, content = $3, before_blob = $4, after_blob = $5,
                updated_at = now()
            WHERE id = $1
            RETURNING id, issue_id, run_id, submitted_by_agent_id, submitted_by_member_id, kind,
                title, note, state, repository_id, branch, path, url, action_at, pull_request_id, head_sha,
                content, before_blob, after_blob, created_at, updated_at
            "#,
            id,
            fill.head_sha,
            fill.content,
            fill.before_blob,
            fill.after_blob,
        )
        .fetch_one(self.conn())
        .await
    }

    /// Record a review.
    pub async fn insert_deliverable_review(
        &mut self,
        new: &NewDeliverableReview<'_>,
    ) -> Result<DeliverableReviewRow, Error> {
        let org = self.org_id;
        sqlx::query_as!(
            DeliverableReviewRow,
            r#"
            INSERT INTO deliverable_review (id, org_id, deliverable_id, reviewer_member_id,
                decision, body, comment_id)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            RETURNING id, deliverable_id, reviewer_member_id, decision, body, comment_id,
                created_at
            "#,
            new.id,
            org,
            new.deliverable_id,
            new.reviewer_member_id,
            new.decision,
            new.body,
            new.comment_id,
        )
        .fetch_one(self.conn())
        .await
    }

    /// The reviews of the deliverables named, newest first.
    pub async fn deliverable_reviews(
        &mut self,
        deliverable_ids: &[Uuid],
    ) -> Result<Vec<DeliverableReviewRow>, Error> {
        sqlx::query_as!(
            DeliverableReviewRow,
            r#"
            SELECT id, deliverable_id, reviewer_member_id, decision, body, comment_id, created_at
            FROM deliverable_review WHERE deliverable_id = ANY($1)
            ORDER BY created_at DESC, id DESC
            "#,
            deliverable_ids,
        )
        .fetch_all(self.conn())
        .await
    }
}
