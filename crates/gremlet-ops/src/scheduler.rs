//! The scheduler (architecture sections 7.4, 7.5 and 7.7, WRK-7, WRK-20, AGT-17): which worker
//! takes a queued run, or the one cause it waits with.
//!
//! A worker qualifies when it is connected and taking runs, is the team's worker or in the pool
//! the team or else the project names, is shared or belongs to the run's responsible member,
//! runs attempts in containers when it is shared, offers the team's harness at a version the
//! team accepts, allows the workspace mode the policy resolves for it and announces that mode,
//! has a credential the run may use there (see [`credential`]), and has a free attempt. An
//! `existing` checkout serves only on the member's
//! own worker that reports it, and until workspace checkpoints are uploaded an issue in `shared`
//! mode comes back only on the worker that holds its parked work. Among those it prefers a
//! worker whose checkout lease is free or already the issue's, then the worker of the issue's
//! last attempt, then one that holds the project's repositories, using a cold one only when
//! none that does is free within the policy's `max_cold_wait`; then the least loaded. It never
//! takes or skips the lease: placement takes it after the scheduler answers. A personal worker
//! takes only its owner's runs, so a member's login on their own worker serves only their own
//! work (D67).

use std::collections::BTreeMap;

use async_trait::async_trait;
use gremlet_core::Result;
use gremlet_core::id::{ProjectId, TeamId, WorkerId};
use gremlet_core::model::{Harness, RunBlockedReason};
use gremlet_core::worker::DEFAULT_MAX_ATTEMPTS;
use gremlet_db::{PlacementRunRow, PlacementWorkerRow};
use time::{Duration, OffsetDateTime};

use crate::accounts::{self, Credential, Credentials};
use crate::ops::placement_policies;
use crate::orchestration::{Placement, PlacementRequest, WorkerChooser};
use crate::platform::internal;
use crate::{Platform, ResolvedWorkspacePolicy, WorkspaceMode};

/// The feature a worker announces when it runs attempts in containers (section 7.3). A shared
/// worker qualifies only with it, because it never runs an attempt on the host (section 7.2).
pub const RUNTIME_CONTAINER: &str = "runtime.container.v1";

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
        let ids: Vec<WorkerId> = workers.iter().map(|w| WorkerId::from_uuid(w.id)).collect();
        let credentials = accounts::credentials(&mut tenant, harness, &ids).await?;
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
            credentials,
            policies,
            now: OffsetDateTime::now_utc(),
        }))
    }
}

/// Everything one placement decision reads.
#[derive(Debug, Clone)]
pub struct PlacementInput {
    pub run: PlacementRunRow,
    pub workers: Vec<PlacementWorkerRow>,
    /// The workers' usable logins and the organization's key for the team's harness.
    pub credentials: Credentials,
    pub policies: BTreeMap<WorkerId, ResolvedWorkspacePolicy>,
    pub now: OffsetDateTime,
}

/// A worker's limit of concurrent attempts: what it reports, else the default (section 7.4).
pub fn max_attempts(reported: Option<i32>) -> u64 {
    reported.map_or(u64::from(DEFAULT_MAX_ATTEMPTS), |n| {
        u64::try_from(n).unwrap_or(0)
    })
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

/// The credential a run uses on a worker (D67, section 10.4): the worker's login for the
/// team's harness when it is usable and not limited; else the organization's key for the
/// harness when the worker has no usable login; else none, with the cause. The key never takes
/// over from a limited login on the same worker. A run that reaches a login's limit ends and
/// its issue waits for the reset (D31, section 10.4): while the limit lasts there is no run of
/// the issue to move to another login or to the key.
pub fn credential(
    credentials: &Credentials,
    worker: WorkerId,
    now: OffsetDateTime,
) -> std::result::Result<Credential, RunBlockedReason> {
    match credentials.logins.get(&worker) {
        Some(login) if login.limited_at(now) => Err(RunBlockedReason::AccountLimited),
        Some(login) => Ok(Credential::Login(login.clone())),
        None => credentials
            .key
            .clone()
            .map(Credential::OrganizationKey)
            .ok_or(RunBlockedReason::AccountMissing),
    }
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
    let contained: Vec<_> = allowed
        .into_iter()
        .filter(|w| {
            w.owner_member_id.is_some() || w.features.iter().any(|f| f == RUNTIME_CONTAINER)
        })
        .collect();
    if contained.is_empty() {
        return Placement::Blocked(RunBlockedReason::ContainerRuntimeMissing);
    }
    let offering: Vec<_> = contained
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
    let mode = |w: &PlacementWorkerRow| policy(w).map(|p| p.mode.value);
    let parked_elsewhere = |w: &PlacementWorkerRow| {
        mode(w) == Some(WorkspaceMode::Shared)
            && run.last_worker_id.is_some_and(|last| last != w.id)
    };
    let fitting: Vec<_> = offering
        .into_iter()
        .filter(|w| {
            mode(w).is_some_and(|mode| {
                mode.feature()
                    .is_none_or(|feature| w.features.iter().any(|f| f == feature))
                    && (mode != WorkspaceMode::Existing
                        || (w.owner_member_id == Some(member) && w.existing_checkout))
            }) && !parked_elsewhere(w)
        })
        .collect();
    if fitting.is_empty() {
        let parked_on_away_worker =
            run.last_worker_id.is_some() && input.workers.iter().any(parked_elsewhere);
        return Placement::Blocked(if parked_on_away_worker {
            RunBlockedReason::WorkerOffline
        } else {
            RunBlockedReason::NoWorker
        });
    }
    let mut account_reason = RunBlockedReason::AccountMissing;
    let usable: Vec<_> = fitting
        .into_iter()
        .filter(
            |w| match credential(&input.credentials, WorkerId::from_uuid(w.id), input.now) {
                Ok(_) => true,
                Err(reason) => {
                    if reason == RunBlockedReason::AccountLimited {
                        account_reason = reason;
                    }
                    false
                }
            },
        )
        .collect();
    if usable.is_empty() {
        return Placement::Blocked(account_reason);
    }
    let load = |w: &PlacementWorkerRow| {
        (
            u64::try_from(w.active).unwrap_or(0),
            max_attempts(w.max_attempts),
        )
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
    let lease_free = |w: &PlacementWorkerRow| {
        w.checkout_issue_id
            .is_none_or(|issue| issue == run.issue_id)
    };
    let holds_issue = |w: &PlacementWorkerRow| run.last_worker_id == Some(w.id);
    free.into_iter()
        .filter(|w| w.warm || holds_issue(w) || cold_allowed(w))
        .min_by(|a, b| {
            let (a_active, a_max) = load(a);
            let (b_active, b_max) = load(b);
            lease_free(b)
                .cmp(&lease_free(a))
                .then_with(|| holds_issue(b).cmp(&holds_issue(a)))
                .then_with(|| b.warm.cmp(&a.warm))
                .then_with(|| (a_active * b_max).cmp(&(b_active * a_max)))
                .then_with(|| b.last_seen_at.cmp(&a.last_seen_at))
                .then_with(|| a.id.cmp(&b.id))
        })
        .map_or(Placement::Blocked(RunBlockedReason::Capacity), |w| {
            Placement::Worker(WorkerId::from_uuid(w.id))
        })
}

#[cfg(test)]
mod tests {
    use gremlet_core::id::{AccountId, OrganizationKeyId};

    use super::*;
    use crate::accounts::{KeyCandidate, LoginCandidate};

    fn login(provider: &str, limited_until: Option<OffsetDateTime>) -> LoginCandidate {
        LoginCandidate {
            account_id: AccountId::new(),
            provider: provider.to_owned(),
            limited_until,
        }
    }

    fn key() -> KeyCandidate {
        KeyCandidate {
            key_id: OrganizationKeyId::new(),
            provider: "anthropic".to_owned(),
        }
    }

    #[test]
    fn a_run_uses_the_workers_login_else_the_organizations_key_else_waits() {
        let (signed_in, bare) = (WorkerId::new(), WorkerId::new());
        let now = OffsetDateTime::now_utc();
        let own = login("anthropic", None);
        let mut credentials = Credentials {
            logins: BTreeMap::from([(signed_in, own.clone())]),
            key: None,
        };
        assert_eq!(
            credential(&credentials, signed_in, now),
            Ok(Credential::Login(own.clone()))
        );
        assert_eq!(
            credential(&credentials, bare, now),
            Err(RunBlockedReason::AccountMissing)
        );
        credentials.key = Some(key());
        assert_eq!(
            credential(&credentials, bare, now),
            Ok(Credential::OrganizationKey(key_of(&credentials))),
        );
        assert_eq!(
            credential(&credentials, signed_in, now),
            Ok(Credential::Login(own)),
            "a worker's own login comes before the organization's key"
        );
    }

    fn key_of(credentials: &Credentials) -> KeyCandidate {
        credentials.key.clone().expect("a key")
    }

    #[test]
    fn us_23_2_a_limited_login_is_not_replaced_by_the_key_on_its_worker_and_lifts_by_itself() {
        let worker = WorkerId::new();
        let now = OffsetDateTime::now_utc();
        let credentials = Credentials {
            logins: BTreeMap::from([(worker, login("anthropic", Some(now + Duration::hours(1))))]),
            key: Some(key()),
        };
        assert_eq!(
            credential(&credentials, worker, now),
            Err(RunBlockedReason::AccountLimited)
        );
        assert!(matches!(
            credential(&credentials, worker, now + Duration::hours(2)),
            Ok(Credential::Login(_))
        ));
    }
}
