//! Leases and worker loss (architecture sections 5.5 and 5.6, WRK-10).
//!
//! An attempt's lease is its worker's connection, which heartbeats keep alive. A worker not
//! heard from for [`WORKER_LEASE_SECONDS`] is offline even when the gateway replica that held
//! its connection never said so. When the worker of a current attempt has been away longer than
//! its pool's grace period, and the pool is replaceable, the worker is shared, and the team does
//! not pin it, the attempt ends as `lost` with the cause `worker_lost` and its run goes back to
//! the queue for a new attempt, or ends if it was already ending. Every other run waits for its
//! worker. Losing the attempt fences it in the same transaction, so whatever the old worker
//! sends later is refused, and the new attempt is placed only afterwards.

use gremlet_core::Result;
use gremlet_core::id::OrganizationId;

use crate::operation::ChangeKind;
use crate::orchestration::{end_run, run_change};
use crate::platform::{Platform, internal};
use crate::runs::{link, notice, session_runs};

/// How long a worker may go without a heartbeat before its attempts count as offline: four
/// heartbeats at the default interval of 15 seconds.
pub const WORKER_LEASE_SECONDS: i32 = 60;

/// The cause recorded on an attempt whose worker was lost.
pub const WORKER_LOST: &str = "worker_lost";

const BATCH: i64 = 100;

impl Platform {
    /// Expires the leases of workers not heard from, and moves the runs whose worker is lost by
    /// the pool's rules. Returns how many attempts it ended.
    pub async fn reclaim_lost_attempts(&self, org: OrganizationId) -> Result<usize> {
        let mut work = self.work(org.uuid()).await?;
        let mut changed = Vec::new();
        for worker in work
            .tenant
            .expire_worker_leases(WORKER_LEASE_SECONDS)
            .await
            .map_err(internal)?
        {
            changed.extend(link(&mut work.tenant, worker, false).await?);
        }
        let lost = work
            .tenant
            .lock_lost_attempts(BATCH)
            .await
            .map_err(internal)?;
        let mut ended = 0;
        for attempt in &lost {
            if !work
                .tenant
                .lose_attempt(attempt.run_id, attempt.attempt, WORKER_LOST)
                .await
                .map_err(internal)?
            {
                continue;
            }
            ended += 1;
            changed.push(attempt.run_id);
            let Some(run) = work
                .tenant
                .lock_run(attempt.run_id)
                .await
                .map_err(internal)?
            else {
                continue;
            };
            notice(
                &mut work.tenant,
                &run,
                "warning",
                WORKER_LOST,
                "The worker has been away longer than its pool allows; the run starts again on another worker.",
            )
            .await?;
            if attempt.run_state == "ending" {
                end_run(&mut work.tenant, &mut work.changes, &run, None, None).await?;
            } else if work
                .tenant
                .requeue_run(run.id, attempt.attempt)
                .await
                .map_err(internal)?
                && let Some(row) = work.tenant.get_run(run.id).await.map_err(internal)?
            {
                let change = run_change(&mut work.tenant, &row, ChangeKind::Updated).await?;
                work.changes.push(change);
            }
        }
        let changes = session_runs(&mut work.tenant, changed).await?;
        work.changes.extend(changes);
        self.commit(work).await?;
        if ended > 0 {
            self.runs().stored();
        }
        Ok(ended)
    }
}
