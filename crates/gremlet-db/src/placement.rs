//! What placement reads (architecture sections 7.4, 7.5 and 7.7): the run's team, project and
//! responsible member, and every worker of the organization with what it can run.

use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Error, Tenant};

/// A queued run as placement sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacementRunRow {
    pub id: Uuid,
    pub issue_id: Uuid,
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
    /// The worker of the issue's latest attempt that reached a worker, which holds its
    /// workspace and session.
    pub last_worker_id: Option<Uuid>,
}

/// A worker as placement sees it, for one harness and one project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacementWorkerRow {
    pub id: Uuid,
    pub pool: Option<String>,
    pub owner_member_id: Option<Uuid>,
    /// Its owner is deactivated, so it is offered to no run.
    pub owner_deactivated: bool,
    /// Connected, taking new runs, and not revoked.
    pub available: bool,
    pub max_attempts: Option<i32>,
    /// The live attempts it holds.
    pub active: i64,
    /// The versions of the harness installed on it.
    pub versions: Vec<String>,
    /// It holds a mirror of at least one of the project's repositories.
    pub warm: bool,
    /// It reports a member's existing checkout of one of the project's repositories.
    pub existing_checkout: bool,
    /// The features of its last Hello.
    pub features: Vec<String>,
    /// The issue that holds the project's checkout on it, in the shared and existing modes.
    pub checkout_issue_id: Option<Uuid>,
    pub last_seen_at: Option<OffsetDateTime>,
}

impl Tenant {
    /// Locks the worker's row for the rest of the transaction and returns its limit and the
    /// live attempts it holds for runs other than `run_id`, so that two placements cannot both
    /// take its last free attempt (section 7.4). None for a worker that does not exist.
    pub async fn lock_worker_load(
        &mut self,
        worker_id: Uuid,
        run_id: Uuid,
    ) -> Result<Option<(Option<i32>, i64)>, Error> {
        let row = sqlx::query!(
            r#"
            SELECT w.max_attempts,
                (SELECT count(*) FROM run_attempt a
                 WHERE a.worker_id = w.id AND a.run_id <> $2
                   AND a.phase NOT IN ('ended', 'rejected', 'fenced', 'lost')) AS "active!"
            FROM worker w WHERE w.id = $1
            FOR UPDATE OF w
            "#,
            worker_id,
            run_id,
        )
        .fetch_optional(self.conn())
        .await?;
        Ok(row.map(|row| (row.max_attempts, row.active)))
    }

    /// Records the credential an attempt uses: a worker's login or the organization's key
    /// (section 10.4).
    pub async fn set_attempt_credential(
        &mut self,
        run_id: Uuid,
        attempt: i32,
        account_id: Option<Uuid>,
        organization_key_id: Option<Uuid>,
    ) -> Result<(), Error> {
        sqlx::query!(
            r#"
            UPDATE run_attempt SET account_id = $3, organization_key_id = $4
            WHERE run_id = $1 AND attempt = $2
            "#,
            run_id,
            attempt,
            account_id,
            organization_key_id,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    pub async fn placement_run(&mut self, run_id: Uuid) -> Result<Option<PlacementRunRow>, Error> {
        sqlx::query_as!(
            PlacementRunRow,
            r#"
            SELECT r.id, r.issue_id, r.team_id, t.project_id, r.responsible_member_id, t.harness,
                t.harness_version_pin,
                CASE WHEN i.target_worker_id IS NOT NULL OR i.target_pool IS NOT NULL
                    THEN i.target_worker_id ELSE t.target_worker_id END AS target_worker_id,
                CASE WHEN i.target_worker_id IS NOT NULL OR i.target_pool IS NOT NULL
                    THEN i.target_pool ELSE t.target_pool END AS target_pool,
                p.default_pool,
                r.started_at AS queued_at,
                (SELECT a.worker_id FROM run_attempt a JOIN run past ON past.id = a.run_id
                 WHERE past.issue_id = r.issue_id AND a.phase <> 'rejected'
                   AND a.created_at > COALESCE(
                       (SELECT max(rel.cut_at) FROM relocation_issue ri
                        JOIN relocation rel ON rel.id = ri.relocation_id
                        WHERE ri.issue_id = r.issue_id AND ri.state = 'moved'),
                       '-infinity')
                 ORDER BY a.created_at DESC LIMIT 1) AS last_worker_id
            FROM run r
            JOIN issue i ON i.id = r.issue_id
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
                EXISTS (
                    SELECT 1 FROM member m
                    WHERE m.org_id = w.org_id AND m.id = w.owner_member_id
                      AND m.deactivated_at IS NOT NULL
                ) AS "owner_deactivated!",
                (w.status = 'online' AND w.availability = 'accepting' AND k.revoked_at IS NULL)
                    AS "available!",
                w.max_attempts,
                (SELECT count(*) FROM run_attempt a
                 WHERE a.worker_id = w.id AND a.phase NOT IN ('ended', 'rejected', 'fenced', 'lost'))
                    AS "active!",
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
                EXISTS (
                    SELECT 1 FROM worker_repository wr
                    JOIN project_repository pr ON pr.remote_url = wr.remote_url
                    WHERE wr.worker_id = w.id AND pr.project_id = $1
                      AND wr.checkout_path IS NOT NULL
                ) AS "existing_checkout!",
                w.features,
                (SELECT l.issue_id FROM checkout_lease l
                 WHERE l.worker_id = w.id AND l.project_id = $1) AS checkout_issue_id,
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

    /// Locks the online workers whose last heartbeat is older than `lease_seconds`: the gateway
    /// replica that held one may be gone and never say so (section 5.5).
    pub async fn lock_expired_worker_leases(
        &mut self,
        lease_seconds: i32,
    ) -> Result<Vec<Uuid>, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT id FROM worker
            WHERE status = 'online' AND last_seen_at < now() - make_interval(secs => $1)
            FOR UPDATE SKIP LOCKED
            "#,
            f64::from(lease_seconds),
        )
        .fetch_all(self.conn())
        .await
    }

    /// Marks one worker offline as if its connection had closed, if its last heartbeat is still
    /// older than `lease_seconds`. Returns whether it did.
    pub async fn expire_worker_lease(
        &mut self,
        worker_id: Uuid,
        lease_seconds: i32,
    ) -> Result<bool, Error> {
        let updated = sqlx::query!(
            r#"
            UPDATE worker SET status = 'offline', disconnected_at = last_seen_at
            WHERE id = $1 AND status = 'online'
              AND last_seen_at < now() - make_interval(secs => $2)
            "#,
            worker_id,
            f64::from(lease_seconds),
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        Ok(updated > 0)
    }

    /// The current attempts whose worker has been away longer than its pool's grace period, in
    /// a replaceable pool, on a shared worker the team does not pin (section 5.5), each locked,
    /// leaving out the runs in `skip`.
    pub async fn lock_lost_attempts(
        &mut self,
        skip: &[Uuid],
        limit: i64,
    ) -> Result<Vec<LostAttemptRow>, Error> {
        sqlx::query_as!(
            LostAttemptRow,
            r#"
            SELECT a.run_id, a.attempt, a.worker_id, r.state AS run_state
            FROM run_attempt a
            JOIN run r ON r.id = a.run_id AND r.current_attempt = a.attempt
            JOIN team t ON t.id = r.team_id
            JOIN issue i ON i.id = r.issue_id
            JOIN worker w ON w.id = a.worker_id
            JOIN worker_pool p ON p.org_id = w.org_id AND p.name = w.pool
            WHERE a.phase NOT IN ('ended', 'rejected', 'fenced', 'lost')
              AND a.worker_link = 'offline'
              AND r.state IN ('starting', 'running', 'ending')
              AND p.replaceable
              AND w.owner_member_id IS NULL
              AND w.status = 'offline'
              AND t.target_worker_id IS NULL
              AND i.target_worker_id IS NULL
              AND a.worker_offline_since <= now() - make_interval(secs => p.grace_seconds)
              AND (w.last_seen_at IS NULL
                OR w.last_seen_at <= now() - make_interval(secs => p.grace_seconds))
              AND a.run_id <> ALL($1)
            ORDER BY a.worker_offline_since, a.run_id
            LIMIT $2
            FOR UPDATE OF a, r SKIP LOCKED
            "#,
            skip,
            limit,
        )
        .fetch_all(self.conn())
        .await
    }

    /// Ends a live attempt as lost, with the cause.
    pub async fn lose_attempt(
        &mut self,
        run_id: Uuid,
        attempt: i32,
        reason: &str,
    ) -> Result<bool, Error> {
        let updated = sqlx::query!(
            r#"
            UPDATE run_attempt SET phase = 'lost', end_reason = $3, ended_at = now()
            WHERE run_id = $1 AND attempt = $2
              AND phase NOT IN ('ended', 'rejected', 'fenced', 'lost')
            "#,
            run_id,
            attempt,
            reason,
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        Ok(updated > 0)
    }

    /// Returns a started run whose attempt was lost to the queue, for a new attempt.
    pub async fn requeue_run(&mut self, run_id: Uuid, attempt: i32) -> Result<bool, Error> {
        let updated = sqlx::query!(
            r#"
            UPDATE run SET state = 'queued', blocked_reason = NULL, blocked_by_issue_id = NULL
            WHERE id = $1 AND current_attempt = $2 AND state IN ('starting', 'running')
            "#,
            run_id,
            attempt,
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        Ok(updated > 0)
    }

    /// Whether the worker holds the attempt: it is placed there, is its run's current one, and
    /// is still live. Only such an attempt's assignment, with its credentials, goes to a worker,
    /// and only its live output reaches clients (section 5.6).
    pub async fn attempt_is_held(
        &mut self,
        run_id: Uuid,
        attempt: i32,
        worker_id: Uuid,
    ) -> Result<bool, Error> {
        sqlx::query_scalar!(
            r#"
            SELECT EXISTS (
                SELECT 1 FROM run r JOIN run_attempt a ON a.run_id = r.id
                WHERE r.id = $1 AND a.attempt = $2 AND a.worker_id = $3
                  AND r.current_attempt = a.attempt AND r.state <> 'ended'
                  AND a.phase NOT IN ('ended', 'rejected', 'fenced', 'lost')
            ) AS "held!"
            "#,
            run_id,
            attempt,
            worker_id,
        )
        .fetch_one(self.conn())
        .await
    }

    /// Creates or changes the settings of the pool named `name`; a new row takes `id`.
    pub async fn set_worker_pool(
        &mut self,
        id: Uuid,
        name: &str,
        replaceable: bool,
        grace_seconds: i32,
    ) -> Result<WorkerPoolRow, Error> {
        let org = self.org_id;
        sqlx::query_as!(
            WorkerPoolRow,
            r#"
            INSERT INTO worker_pool (id, org_id, name, replaceable, grace_seconds)
            VALUES ($1, $2, $3, $4, $5)
            ON CONFLICT (org_id, name) DO UPDATE SET replaceable = excluded.replaceable,
                grace_seconds = excluded.grace_seconds, updated_at = now()
            RETURNING id, name, replaceable, grace_seconds, updated_at
            "#,
            id,
            org,
            name,
            replaceable,
            grace_seconds,
        )
        .fetch_one(self.conn())
        .await
    }

    pub async fn list_worker_pools(&mut self) -> Result<Vec<WorkerPoolRow>, Error> {
        sqlx::query_as!(
            WorkerPoolRow,
            "SELECT id, name, replaceable, grace_seconds, updated_at FROM worker_pool ORDER BY name",
        )
        .fetch_all(self.conn())
        .await
    }
}

/// A current attempt whose worker is lost.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LostAttemptRow {
    pub run_id: Uuid,
    pub attempt: i32,
    pub worker_id: Uuid,
    pub run_state: String,
}

/// A pool's settings (section 7.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerPoolRow {
    pub id: Uuid,
    pub name: String,
    pub replaceable: bool,
    pub grace_seconds: i32,
    pub updated_at: OffsetDateTime,
}
