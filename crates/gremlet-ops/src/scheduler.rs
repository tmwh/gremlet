//! The scheduler (architecture sections 7.4, 7.5 and 7.7, WRK-7, WRK-20, AGT-17): which worker
//! takes a queued run, or the one cause it waits with.
//!
//! A worker qualifies when it is connected and taking runs, is the team's worker or in the pool
//! the team or else the project names, is shared or belongs to the run's responsible member,
//! offers the team's harness at a version the team accepts, allows the workspace mode the
//! policy resolves for it, has an account of the responsible member that is usable there, and
//! has a free attempt. Among those it takes one that holds the project's repositories, and uses
//! a cold one only when none that does is free within the policy's `max_cold_wait`; then the
//! least loaded. The accounts come from [`accounts::candidates`] alone, so a run is never placed
//! through another member's account.

use std::collections::BTreeMap;

use async_trait::async_trait;
use gremlet_core::Result;
use gremlet_core::id::{MemberId, ProjectId, TeamId, WorkerId};
use gremlet_core::model::{Harness, RunBlockedReason};
use gremlet_db::{PlacementRunRow, PlacementWorkerRow};
use time::{Duration, OffsetDateTime};

use crate::accounts::{self, AccountCandidate};
use crate::ops::placement_policies;
use crate::orchestration::{Placement, PlacementRequest, WorkerChooser};
use crate::platform::internal;
use crate::{Platform, ResolvedWorkspacePolicy, WorkspaceMode};

/// How many attempts a worker that does not report its limit is given.
const UNREPORTED_MAX_ATTEMPTS: u32 = 1;

/// The scheduler: the [`WorkerChooser`] the orchestrator uses.
pub struct Scheduler;

#[async_trait]
impl WorkerChooser for Scheduler {
    async fn choose(&self, platform: &Platform, request: &PlacementRequest) -> Result<Placement> {
        let mut tenant = platform.tenant(request.org_id.uuid()).await?;
        let Some(run) = tenant
            .placement_run(request.run_id.uuid())
            .await
            .map_err(internal)?
        else {
            return Ok(Placement::Blocked(RunBlockedReason::NoWorker));
        };
        let harness: Harness = run.harness.parse().map_err(internal)?;
        let workers = tenant
            .placement_workers(run.project_id, &run.harness)
            .await
            .map_err(internal)?;
        let accounts = accounts::candidates(
            &mut tenant,
            MemberId::from_uuid(run.responsible_member_id),
            harness,
        )
        .await?;
        let ids: Vec<WorkerId> = workers.iter().map(|w| WorkerId::from_uuid(w.id)).collect();
        let policies = placement_policies(
            &mut tenant,
            ProjectId::from_uuid(run.project_id),
            TeamId::from_uuid(run.team_id),
            &ids,
        )
        .await?
        .into_iter()
        .collect();
        Ok(place(&PlacementInput {
            run,
            workers,
            accounts,
            policies,
            active: BTreeMap::new(),
            now: OffsetDateTime::now_utc(),
        }))
    }
}

/// Everything one placement decision reads.
#[derive(Debug, Clone)]
pub struct PlacementInput {
    pub run: PlacementRunRow,
    pub workers: Vec<PlacementWorkerRow>,
    /// The responsible member's usable accounts for the team's harness.
    pub accounts: Vec<AccountCandidate>,
    pub policies: BTreeMap<WorkerId, ResolvedWorkspacePolicy>,
    /// The attempts each worker holds now.
    pub active: BTreeMap<WorkerId, u32>,
    pub now: OffsetDateTime,
}

/// Whether a team that pins `pin` accepts `version`: any version without a pin, else the pin
/// itself or a version under it (`2.1` accepts `2.1.4`, not `2.10.0`).
pub fn accepts(pin: Option<&str>, version: &str) -> bool {
    pin.is_none_or(|pin| {
        version == pin
            || version
                .strip_prefix(pin)
                .is_some_and(|rest| rest.starts_with('.'))
    })
}

/// Decide. Each filter that leaves no worker names the cause.
pub fn place(input: &PlacementInput) -> Placement {
    let run = &input.run;
    let member = run.responsible_member_id;
    let pool = run.target_pool.as_deref().or(run.default_pool.as_deref());
    let targeted: Vec<&PlacementWorkerRow> = input
        .workers
        .iter()
        .filter(|w| match run.target_worker_id {
            Some(pinned) => w.id == pinned,
            None => pool.is_none_or(|pool| w.pool.as_deref() == Some(pool)),
        })
        .collect();
    let available: Vec<_> = targeted.into_iter().filter(|w| w.available).collect();
    if available.is_empty() {
        return Placement::Blocked(if run.target_worker_id.is_some() {
            RunBlockedReason::WorkerOffline
        } else {
            RunBlockedReason::NoWorker
        });
    }
    let allowed: Vec<_> = available
        .into_iter()
        .filter(|w| w.owner_member_id.is_none_or(|owner| owner == member))
        .collect();
    if allowed.is_empty() {
        return Placement::Blocked(RunBlockedReason::NoWorker);
    }
    let offering: Vec<_> = allowed
        .into_iter()
        .filter(|w| {
            w.versions
                .iter()
                .any(|v| accepts(run.harness_version_pin.as_deref(), v))
        })
        .collect();
    if offering.is_empty() {
        return Placement::Blocked(RunBlockedReason::HarnessMissing);
    }
    let policy = |w: &PlacementWorkerRow| input.policies.get(&WorkerId::from_uuid(w.id));
    let fitting: Vec<_> = offering
        .into_iter()
        .filter(|w| {
            policy(w).is_some_and(|p| {
                p.mode.value != WorkspaceMode::Existing || w.owner_member_id == Some(member)
            })
        })
        .collect();
    if fitting.is_empty() {
        return Placement::Blocked(RunBlockedReason::NoWorker);
    }
    let usable: Vec<_> = fitting
        .into_iter()
        .filter(|w| {
            input
                .accounts
                .iter()
                .any(|a| a.usable_on(WorkerId::from_uuid(w.id)))
        })
        .collect();
    if usable.is_empty() {
        return Placement::Blocked(RunBlockedReason::AccountMissing);
    }
    let load = |w: &PlacementWorkerRow| {
        let max = w
            .max_attempts
            .map_or(UNREPORTED_MAX_ATTEMPTS, |n| u32::try_from(n).unwrap_or(0));
        let active = input
            .active
            .get(&WorkerId::from_uuid(w.id))
            .copied()
            .unwrap_or(0);
        (active, max)
    };
    let free: Vec<_> = usable
        .iter()
        .copied()
        .filter(|w| {
            let (active, max) = load(w);
            active < max
        })
        .collect();
    let waited = input.now - run.queued_at;
    let cold_allowed = |w: &PlacementWorkerRow| {
        !usable.iter().any(|u| u.warm)
            || policy(w).is_some_and(|p| {
                waited >= Duration::seconds(i64::from(p.max_cold_wait_seconds.value))
            })
    };
    free.into_iter()
        .filter(|w| w.warm || cold_allowed(w))
        .min_by(|a, b| {
            let (a_active, a_max) = load(a);
            let (b_active, b_max) = load(b);
            b.warm
                .cmp(&a.warm)
                .then_with(|| (u64::from(a_active) * u64::from(b_max)).cmp(&(u64::from(b_active) * u64::from(a_max))))
                .then_with(|| b.last_seen_at.cmp(&a.last_seen_at))
                .then_with(|| a.id.cmp(&b.id))
        })
        .map_or(Placement::Blocked(RunBlockedReason::Capacity), |w| {
            Placement::Worker(WorkerId::from_uuid(w.id))
        })
}
