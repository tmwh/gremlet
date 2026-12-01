//! What runs changed in their issues' workspaces, as workers report it (architecture section 6.5,
//! WP-21).

use serde_json::Value;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Error, Tenant};

/// How many reports an issue keeps: the newest, the rest are deleted as new ones arrive.
pub const CHANGE_REPORTS_KEPT: i64 = 20;

/// One stored report: a run attempt's changes, without the diff text.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkspaceChangeRow {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub run_id: Uuid,
    pub attempt: i32,
    pub worker_id: Option<Uuid>,
    pub repositories: Value,
    pub reported_at: OffsetDateTime,
}

/// A report to store.
#[derive(Debug, Clone)]
pub struct NewWorkspaceChange<'a> {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub run_id: Uuid,
    pub attempt: i32,
    pub worker_id: Uuid,
    pub repositories: &'a Value,
}

/// The diff of one file of a report.
#[derive(Debug, Clone)]
pub struct NewChangeDiff<'a> {
    pub repository_id: &'a str,
    /// `committed` or `uncommitted`.
    pub scope: &'a str,
    pub path: &'a str,
    pub diff: &'a str,
}

impl Tenant {
    /// Store a report and its diffs, replacing an earlier report of the same attempt, and keep
    /// only the issue's newest [`CHANGE_REPORTS_KEPT`] reports.
    pub async fn replace_workspace_change(
        &mut self,
        change: &NewWorkspaceChange<'_>,
        diffs: &[NewChangeDiff<'_>],
    ) -> Result<(), Error> {
        let org = self.org_id;
        sqlx::query!(
            "DELETE FROM workspace_change WHERE run_id = $1 AND attempt = $2",
            change.run_id,
            change.attempt,
        )
        .execute(self.conn())
        .await?;
        sqlx::query!(
            r#"
            INSERT INTO workspace_change (id, org_id, issue_id, run_id, attempt, worker_id, repositories)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            "#,
            change.id,
            org,
            change.issue_id,
            change.run_id,
            change.attempt,
            change.worker_id,
            change.repositories,
        )
        .execute(self.conn())
        .await?;
        if !diffs.is_empty() {
            let repositories: Vec<String> =
                diffs.iter().map(|d| d.repository_id.to_owned()).collect();
            let scopes: Vec<String> = diffs.iter().map(|d| d.scope.to_owned()).collect();
            let paths: Vec<String> = diffs.iter().map(|d| d.path.to_owned()).collect();
            let texts: Vec<String> = diffs.iter().map(|d| d.diff.to_owned()).collect();
            sqlx::query!(
                r#"
                INSERT INTO workspace_change_diff (org_id, change_id, repository_id, scope, path, diff)
                SELECT $1, $2, d.repository_id, d.scope, d.path, d.diff
                FROM UNNEST($3::text[], $4::text[], $5::text[], $6::text[])
                    AS d (repository_id, scope, path, diff)
                "#,
                org,
                change.id,
                &repositories,
                &scopes,
                &paths,
                &texts,
            )
            .execute(self.conn())
            .await?;
        }
        sqlx::query!(
            r#"
            DELETE FROM workspace_change
            WHERE issue_id = $1
              AND id NOT IN (
                  SELECT id FROM workspace_change WHERE issue_id = $1
                  ORDER BY reported_at DESC, id DESC LIMIT $2
              )
            "#,
            change.issue_id,
            CHANGE_REPORTS_KEPT,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// An issue's reports, newest first.
    pub async fn workspace_changes(
        &mut self,
        issue_id: Uuid,
    ) -> Result<Vec<WorkspaceChangeRow>, Error> {
        sqlx::query_as!(
            WorkspaceChangeRow,
            r#"
            SELECT id, issue_id, run_id, attempt, worker_id, repositories, reported_at
            FROM workspace_change
            WHERE issue_id = $1
            ORDER BY reported_at DESC, id DESC
            "#,
            issue_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The text of one file's diff in a report.
    pub async fn workspace_change_diff(
        &mut self,
        change_id: Uuid,
        repository_id: &str,
        scope: &str,
        path: &str,
    ) -> Result<Option<String>, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT diff FROM workspace_change_diff
            WHERE change_id = $1 AND repository_id = $2 AND scope = $3 AND path = $4
            "#,
            change_id,
            repository_id,
            scope,
            path,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// The worker that holds an issue's workspace, if one does; `None` when the issue has no
    /// workspace.
    pub async fn workspace_holder(
        &mut self,
        issue_id: Uuid,
    ) -> Result<Option<Option<Uuid>>, Error> {
        sqlx::query_scalar!(
            "SELECT worker_id FROM workspace WHERE issue_id = $1",
            issue_id,
        )
        .fetch_optional(self.conn())
        .await
    }
}
