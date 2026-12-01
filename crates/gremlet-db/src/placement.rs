//! What placement reads (architecture sections 7.4, 7.5 and 7.7): the run's team, project and
//! responsible member, and every worker of the organization with what it can run.

use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Error, Tenant};

/// A queued run as placement sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacementRunRow {
    pub id: Uuid,
    pub team_id: Uuid,
    pub project_id: Uuid,
    pub responsible_member_id: Uuid,
    pub harness: String,
    pub harness_version_pin: Option<String>,
    pub target_worker_id: Option<Uuid>,
    pub target_pool: Option<String>,
    pub default_pool: Option<String>,
    /// When the run joined the queue.
    pub queued_at: OffsetDateTime,
}

/// A worker as placement sees it, for one harness and one project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacementWorkerRow {
    pub id: Uuid,
    pub pool: Option<String>,
    pub owner_member_id: Option<Uuid>,
    /// Connected, taking new runs, and not revoked.
    pub available: bool,
    pub max_attempts: Option<i32>,
    /// The versions of the harness installed on it.
    pub versions: Vec<String>,
    /// It holds a mirror of at least one of the project's repositories.
    pub warm: bool,
    pub last_seen_at: Option<OffsetDateTime>,
}

impl Tenant {
    pub async fn placement_run(&mut self, run_id: Uuid) -> Result<Option<PlacementRunRow>, Error> {
        sqlx::query_as!(
            PlacementRunRow,
            r#"
            SELECT r.id, r.team_id, t.project_id, r.responsible_member_id, t.harness,
                t.harness_version_pin, t.target_worker_id, t.target_pool, p.default_pool,
                r.started_at AS queued_at
            FROM run r
            JOIN team t ON t.id = r.team_id
            JOIN project p ON p.id = t.project_id
            WHERE r.id = $1
            "#,
            run_id,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Every worker of the organization, with the versions of `harness` it has and whether it
    /// holds one of `project_id`'s repositories.
    pub async fn placement_workers(
        &mut self,
        project_id: Uuid,
        harness: &str,
    ) -> Result<Vec<PlacementWorkerRow>, Error> {
        sqlx::query_as!(
            PlacementWorkerRow,
            r#"
            SELECT w.id, w.pool, w.owner_member_id,
                (w.status = 'online' AND w.availability = 'accepting' AND k.revoked_at IS NULL)
                    AS "available!",
                w.max_attempts,
                COALESCE(
                    (SELECT array_agg(h.version ORDER BY h.version) FROM worker_harness h
                     WHERE h.worker_id = w.id AND h.harness = $2),
                    '{}'
                ) AS "versions!",
                EXISTS (
                    SELECT 1 FROM worker_repository wr
                    JOIN project_repository pr ON pr.remote_url = wr.remote_url
                    WHERE wr.worker_id = w.id AND pr.project_id = $1
                ) AS "warm!",
                w.last_seen_at
            FROM worker w
            JOIN worker_key k ON k.worker_id = w.id
            ORDER BY w.id
            "#,
            project_id,
            harness,
        )
        .fetch_all(self.conn())
        .await
    }
}
