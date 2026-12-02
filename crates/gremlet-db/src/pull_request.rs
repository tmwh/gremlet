//! Pull requests owned by issues (GIT-3, MCP-9; architecture sections 14.3 and 14.4): the rows
//! the platform keeps current from webhooks and polling, the route from GitHub's installation id
//! to the organization that connected it, and the webhook deliveries already handled.

use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Error, System, Tenant};

/// A pull request owned by an issue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRequestRow {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub repository_id: Uuid,
    pub installation_id: Uuid,
    pub github_repository: String,
    pub number: i32,
    pub url: String,
    pub title: String,
    pub head_ref: String,
    pub head_sha: String,
    pub base_ref: String,
    pub state: String,
    pub draft: bool,
    pub mergeable_state: String,
    pub merged_at: Option<OffsetDateTime>,
    pub adopted: bool,
    pub created_by_run_id: Option<Uuid>,
    pub pull_etag: Option<String>,
    pub checks_etag: Option<String>,
    pub status_etag: Option<String>,
    pub next_poll_at: Option<OffsetDateTime>,
    pub polled_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

/// A pull request to record.
#[derive(Debug, Clone)]
pub struct NewPullRequest<'a> {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub repository_id: Uuid,
    pub installation_id: Uuid,
    pub github_repository: &'a str,
    pub number: i32,
    pub url: &'a str,
    pub title: &'a str,
    pub head_ref: &'a str,
    pub head_sha: &'a str,
    pub base_ref: &'a str,
    pub state: &'a str,
    pub draft: bool,
    pub mergeable_state: &'a str,
    pub merged_at: Option<OffsetDateTime>,
    pub adopted: bool,
    pub created_by_run_id: Option<Uuid>,
    pub next_poll_at: Option<OffsetDateTime>,
}

/// What GitHub says now about a pull request.
#[derive(Debug, Clone)]
pub struct PullRequestState<'a> {
    pub title: &'a str,
    pub head_ref: &'a str,
    pub head_sha: &'a str,
    pub base_ref: &'a str,
    pub state: &'a str,
    pub draft: bool,
    pub mergeable_state: &'a str,
    pub merged_at: Option<OffsetDateTime>,
}

/// How a pull request was recorded: new, or already owned by an issue of this organization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PullRequestClaim {
    Recorded(PullRequestRow),
    Existing(PullRequestRow),
}

impl System<'_> {
    /// The organization that connected GitHub's installation `installation_id`.
    pub async fn github_installation_org(
        &self,
        installation_id: i64,
    ) -> Result<Option<Uuid>, Error> {
        sqlx::query_scalar!(
            "SELECT org_id FROM github_installation_route WHERE installation_id = $1",
            installation_id,
        )
        .fetch_optional(self.pool)
        .await
    }

    /// Records a webhook delivery; false when it was handled before. Forgets deliveries older
    /// than a week, past which GitHub does not redeliver.
    pub async fn record_github_delivery(
        &self,
        delivery_id: &str,
        event: &str,
    ) -> Result<bool, Error> {
        sqlx::query!(
            "DELETE FROM github_webhook_delivery WHERE received_at < now() - interval '7 days'"
        )
        .execute(self.pool)
        .await?;
        let inserted = sqlx::query!(
            r#"
            INSERT INTO github_webhook_delivery (delivery_id, event) VALUES ($1, $2)
            ON CONFLICT (delivery_id) DO NOTHING
            "#,
            delivery_id,
            event,
        )
        .execute(self.pool)
        .await?
        .rows_affected();
        Ok(inserted == 1)
    }
}

impl Tenant {
    /// Records a pull request for an issue, or returns the row that already has it.
    pub async fn claim_pull_request(
        &mut self,
        new: &NewPullRequest<'_>,
    ) -> Result<PullRequestClaim, Error> {
        let org_id = self.org_id;
        let inserted = sqlx::query!(
            r#"
            INSERT INTO pull_request (id, org_id, issue_id, repository_id, installation_id,
                github_repository, number, url, title, head_ref, head_sha, base_ref, state, draft,
                mergeable_state, merged_at, adopted, created_by_run_id, next_poll_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17,
                $18, $19)
            ON CONFLICT (org_id, github_repository, number) DO NOTHING
            "#,
            new.id,
            org_id,
            new.issue_id,
            new.repository_id,
            new.installation_id,
            new.github_repository,
            new.number,
            new.url,
            new.title,
            new.head_ref,
            new.head_sha,
            new.base_ref,
            new.state,
            new.draft,
            new.mergeable_state,
            new.merged_at,
            new.adopted,
            new.created_by_run_id,
            new.next_poll_at,
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        let row = self
            .pull_request_by_number(new.github_repository, new.number)
            .await?
            .ok_or(Error::RowNotFound)?;
        Ok(if inserted == 1 {
            PullRequestClaim::Recorded(row)
        } else {
            PullRequestClaim::Existing(row)
        })
    }

    pub async fn pull_request(&mut self, id: Uuid) -> Result<Option<PullRequestRow>, Error> {
        sqlx::query_as!(
            PullRequestRow,
            "SELECT id, issue_id, repository_id, installation_id, github_repository, number, url,
                title, head_ref, head_sha, base_ref, state, draft, mergeable_state, merged_at,
                adopted, created_by_run_id, pull_etag, checks_etag, status_etag, next_poll_at,
                polled_at, created_at, updated_at
            FROM pull_request WHERE id = $1",
            id,
        )
        .fetch_optional(self.conn())
        .await
    }

    pub async fn pull_request_by_number(
        &mut self,
        github_repository: &str,
        number: i32,
    ) -> Result<Option<PullRequestRow>, Error> {
        sqlx::query_as!(
            PullRequestRow,
            "SELECT id, issue_id, repository_id, installation_id, github_repository, number, url,
                title, head_ref, head_sha, base_ref, state, draft, mergeable_state, merged_at,
                adopted, created_by_run_id, pull_etag, checks_etag, status_etag, next_poll_at,
                polled_at, created_at, updated_at
            FROM pull_request WHERE lower(github_repository) = lower($1) AND number = $2",
            github_repository,
            number,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// The pull requests an issue owns, oldest first.
    pub async fn issue_pull_requests(
        &mut self,
        issue_id: Uuid,
    ) -> Result<Vec<PullRequestRow>, Error> {
        sqlx::query_as!(
            PullRequestRow,
            "SELECT id, issue_id, repository_id, installation_id, github_repository, number, url,
                title, head_ref, head_sha, base_ref, state, draft, mergeable_state, merged_at,
                adopted, created_by_run_id, pull_etag, checks_etag, status_etag, next_poll_at,
                polled_at, created_at, updated_at
            FROM pull_request WHERE issue_id = $1 ORDER BY created_at, id",
            issue_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Open pull requests whose next look is due, soonest first.
    pub async fn due_pull_requests(&mut self, limit: i64) -> Result<Vec<PullRequestRow>, Error> {
        sqlx::query_as!(
            PullRequestRow,
            "SELECT id, issue_id, repository_id, installation_id, github_repository, number, url,
                title, head_ref, head_sha, base_ref, state, draft, mergeable_state, merged_at,
                adopted, created_by_run_id, pull_etag, checks_etag, status_etag, next_poll_at,
                polled_at, created_at, updated_at
            FROM pull_request WHERE next_poll_at <= now()
            ORDER BY next_poll_at, id LIMIT $1",
            limit,
        )
        .fetch_all(self.conn())
        .await
    }

    /// When the next pull request is due for a look.
    pub async fn next_pull_request_poll(&mut self) -> Result<Option<OffsetDateTime>, Error> {
        sqlx::query_scalar!("SELECT min(next_poll_at) FROM pull_request")
            .fetch_one(self.conn())
            .await
    }

    /// Stores what GitHub said about a pull request. A closed or merged one is not looked at
    /// again.
    pub async fn update_pull_request(
        &mut self,
        id: Uuid,
        state: &PullRequestState<'_>,
    ) -> Result<(), Error> {
        sqlx::query!(
            r#"
            UPDATE pull_request
            SET title = $2, head_ref = $3, head_sha = $4, base_ref = $5, state = $6, draft = $7,
                mergeable_state = $8, merged_at = $9,
                next_poll_at = CASE WHEN $6 = 'open' THEN next_poll_at END, updated_at = now()
            WHERE id = $1
            "#,
            id,
            state.title,
            state.head_ref,
            state.head_sha,
            state.base_ref,
            state.state,
            state.draft,
            state.mergeable_state,
            state.merged_at,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Records a look: the ETags of what was read and when to look next (None once it is
    /// closed or merged).
    pub async fn record_pull_request_poll(
        &mut self,
        id: Uuid,
        etags: [Option<&str>; 3],
        next_poll_at: Option<OffsetDateTime>,
    ) -> Result<(), Error> {
        sqlx::query!(
            r#"
            UPDATE pull_request
            SET pull_etag = $2, checks_etag = $3, status_etag = $4, polled_at = now(),
                next_poll_at = CASE WHEN state = 'open' THEN $5::timestamptz END
            WHERE id = $1
            "#,
            id,
            etags[0],
            etags[1],
            etags[2],
            next_poll_at,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Makes the open pull requests of a GitHub repository due now: those with `number`, or
    /// with `head_sha` as their head. Wakes the orchestrator when there is one. Returns how
    /// many.
    pub async fn pull_requests_due_now(
        &mut self,
        github_repository: &str,
        number: Option<i32>,
        head_sha: Option<&str>,
    ) -> Result<u64, Error> {
        let org_id = self.org_id;
        let touched = sqlx::query!(
            r#"
            UPDATE pull_request SET next_poll_at = now()
            WHERE state = 'open' AND lower(github_repository) = lower($1)
                AND (number = $2 OR head_sha = $3)
            "#,
            github_repository,
            number,
            head_sha,
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        if touched > 0 {
            sqlx::query!("SELECT orchestration_wake($1, now())", org_id)
                .execute(self.conn())
                .await?;
        }
        Ok(touched)
    }
}
