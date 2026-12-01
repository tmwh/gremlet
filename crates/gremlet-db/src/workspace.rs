//! The workspace policy and what workers hold (architecture section 7.7).

use serde_json::Value;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Error, Tenant};

/// One workspace policy row: a project's, or a worker's or a team's override in a project.
/// Null fields inherit.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkspacePolicyRow {
    pub id: Uuid,
    pub project_id: Uuid,
    pub team_id: Option<Uuid>,
    pub worker_id: Option<Uuid>,
    pub mode: Option<String>,
    pub fetch: Option<String>,
    pub fetch_depth: Option<i32>,
    pub sparse_paths: Vec<String>,
    pub repositories: Value,
    pub max_workspaces: Option<i32>,
    pub disk_budget_bytes: Option<i64>,
    pub after_issue: Option<String>,
    pub keep_warm: Option<i32>,
    pub ignored_files: Option<String>,
    pub max_cold_wait_seconds: Option<i32>,
    pub set_by_member_id: Option<Uuid>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

/// The fields of a policy row to store, replacing what the scope had.
#[derive(Debug, Clone)]
pub struct NewWorkspacePolicy<'a> {
    pub id: Uuid,
    pub project_id: Uuid,
    pub team_id: Option<Uuid>,
    pub worker_id: Option<Uuid>,
    pub mode: Option<&'a str>,
    pub fetch: Option<&'a str>,
    pub fetch_depth: Option<i32>,
    pub sparse_paths: &'a [String],
    pub repositories: &'a Value,
    pub max_workspaces: Option<i32>,
    pub disk_budget_bytes: Option<i64>,
    pub after_issue: Option<&'a str>,
    pub keep_warm: Option<i32>,
    pub ignored_files: Option<&'a str>,
    pub max_cold_wait_seconds: Option<i32>,
    pub set_by_member_id: Option<Uuid>,
}

/// A project repository a worker holds, from the worker's heartbeats.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerRepositoryRow {
    pub worker_id: Uuid,
    pub repository_id: Uuid,
    pub remote_url: String,
    pub fetch: String,
    pub size_bytes: i64,
    pub last_fetch_at: Option<OffsetDateTime>,
    pub clone_millis: i64,
    pub warm_checkout: bool,
    pub checkout_path: Option<String>,
    pub updated_at: OffsetDateTime,
}

impl Tenant {
    /// Every policy row of a project: its own and the overrides.
    pub async fn list_workspace_policies(
        &mut self,
        project_id: Uuid,
    ) -> Result<Vec<WorkspacePolicyRow>, Error> {
        sqlx::query_as!(
            WorkspacePolicyRow,
            r#"
            SELECT id, project_id, team_id, worker_id, mode, fetch_shape AS fetch, fetch_depth, sparse_paths, repositories,
                max_workspaces, disk_budget_bytes, after_issue, keep_warm, ignored_files,
                max_cold_wait_seconds, set_by_member_id, created_at, updated_at
            FROM workspace_policy WHERE project_id = $1
            ORDER BY team_id NULLS FIRST, worker_id NULLS FIRST, created_at
            "#,
            project_id,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Store a scope's policy, replacing the row it had.
    pub async fn put_workspace_policy(
        &mut self,
        new: &NewWorkspacePolicy<'_>,
    ) -> Result<WorkspacePolicyRow, Error> {
        let updated = sqlx::query_as!(
            WorkspacePolicyRow,
            r#"
            UPDATE workspace_policy SET
                mode = $4, fetch_shape = $5, fetch_depth = $6, sparse_paths = $7, repositories = $8,
                max_workspaces = $9, disk_budget_bytes = $10, after_issue = $11, keep_warm = $12,
                ignored_files = $13, max_cold_wait_seconds = $14, set_by_member_id = $15,
                updated_at = now()
            WHERE project_id = $1
              AND team_id IS NOT DISTINCT FROM $2
              AND worker_id IS NOT DISTINCT FROM $3
            RETURNING id, project_id, team_id, worker_id, mode, fetch_shape AS fetch, fetch_depth, sparse_paths, repositories,
                max_workspaces, disk_budget_bytes, after_issue, keep_warm, ignored_files,
                max_cold_wait_seconds, set_by_member_id, created_at, updated_at
            "#,
            new.project_id,
            new.team_id,
            new.worker_id,
            new.mode,
            new.fetch,
            new.fetch_depth,
            new.sparse_paths,
            new.repositories,
            new.max_workspaces,
            new.disk_budget_bytes,
            new.after_issue,
            new.keep_warm,
            new.ignored_files,
            new.max_cold_wait_seconds,
            new.set_by_member_id,
        )
        .fetch_optional(self.conn())
        .await?;
        if let Some(row) = updated {
            return Ok(row);
        }
        let org_id = self.org_id;
        sqlx::query_as!(
            WorkspacePolicyRow,
            r#"
            INSERT INTO workspace_policy (
                id, org_id, project_id, team_id, worker_id, mode, fetch_shape, fetch_depth, sparse_paths,
                repositories, max_workspaces, disk_budget_bytes, after_issue, keep_warm,
                ignored_files, max_cold_wait_seconds, set_by_member_id
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17)
            RETURNING id, project_id, team_id, worker_id, mode, fetch_shape AS fetch, fetch_depth, sparse_paths, repositories,
                max_workspaces, disk_budget_bytes, after_issue, keep_warm, ignored_files,
                max_cold_wait_seconds, set_by_member_id, created_at, updated_at
            "#,
            new.id,
            org_id,
            new.project_id,
            new.team_id,
            new.worker_id,
            new.mode,
            new.fetch,
            new.fetch_depth,
            new.sparse_paths,
            new.repositories,
            new.max_workspaces,
            new.disk_budget_bytes,
            new.after_issue,
            new.keep_warm,
            new.ignored_files,
            new.max_cold_wait_seconds,
            new.set_by_member_id,
        )
        .fetch_one(self.conn())
        .await
    }

    /// Remove a scope's policy row.
    pub async fn delete_workspace_policy(
        &mut self,
        project_id: Uuid,
        team_id: Option<Uuid>,
        worker_id: Option<Uuid>,
    ) -> Result<Option<WorkspacePolicyRow>, Error> {
        sqlx::query_as!(
            WorkspacePolicyRow,
            r#"
            DELETE FROM workspace_policy
            WHERE project_id = $1
              AND team_id IS NOT DISTINCT FROM $2
              AND worker_id IS NOT DISTINCT FROM $3
            RETURNING id, project_id, team_id, worker_id, mode, fetch_shape AS fetch, fetch_depth, sparse_paths, repositories,
                max_workspaces, disk_budget_bytes, after_issue, keep_warm, ignored_files,
                max_cold_wait_seconds, set_by_member_id, created_at, updated_at
            "#,
            project_id,
            team_id,
            worker_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// When the latest prefetch of a project's repositories was asked of a worker, and when the
    /// worker acknowledged it: once they were fetched (section 7.7). `project_id` is the
    /// project's id as the command names it.
    pub async fn latest_prefetch(
        &mut self,
        worker_id: Uuid,
        project_id: &str,
    ) -> Result<Option<(OffsetDateTime, Option<OffsetDateTime>)>, Error> {
        let row = sqlx::query!(
            r#"
            SELECT created_at, acked_at
            FROM worker_command
            WHERE worker_id = $1
              AND kind = 'workspace_command'
              AND payload->>'kind' = 'prefetch'
              AND payload->>'project_id' = $2
            ORDER BY created_at DESC, id DESC
            LIMIT 1
            "#,
            worker_id,
            project_id,
        )
        .fetch_optional(self.conn())
        .await?;
        Ok(row.map(|row| (row.created_at, row.acked_at)))
    }

    /// The workers that hold a project's repositories, optionally one worker only: what
    /// placement reads to prefer a worker that already has them.
    pub async fn list_worker_repositories(
        &mut self,
        project_id: Uuid,
        worker_id: Option<Uuid>,
    ) -> Result<Vec<WorkerRepositoryRow>, Error> {
        sqlx::query_as!(
            WorkerRepositoryRow,
            r#"
            SELECT wr.worker_id, pr.id AS repository_id, wr.remote_url, wr.fetch_shape AS fetch, wr.size_bytes,
                wr.last_fetch_at, wr.clone_millis, wr.warm_checkout, wr.checkout_path, wr.updated_at
            FROM worker_repository wr
            JOIN project_repository pr ON pr.remote_url = wr.remote_url
            WHERE pr.project_id = $1
              AND ($2::uuid IS NULL OR wr.worker_id = $2)
            ORDER BY pr.created_at, pr.id, wr.worker_id
            "#,
            project_id,
            worker_id,
        )
        .fetch_all(self.conn())
        .await
    }
}
