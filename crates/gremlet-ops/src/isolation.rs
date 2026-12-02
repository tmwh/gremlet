//! One failing item must not stop an organization's orchestration pass (architecture section
//! 5.8). Each step of the pass works item by item: a wait, an approval, a team, a run. A failing
//! item is undone alone, logged with its id, counted in a metric, and skipped, and the step and
//! the pass go on. An item that keeps failing is tried again later each time, up to [`LONGEST`]
//! apart, instead of on every pass, and meanwhile its step's listing leaves it out so that it
//! does not take a place in the batch. That memory is this replica's own and starts empty.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use gremlet_core::id::OrganizationId;
use gremlet_core::{Error, Result};
use uuid::Uuid;

use crate::orchestration::Work;
use crate::platform::{Platform, internal};

/// How long an item waits after its first failure; each further failure doubles it.
const FIRST: Duration = Duration::from_secs(2);
/// The longest an item waits between tries.
const LONGEST: Duration = Duration::from_secs(300);

/// A step of the orchestration pass, as it is named in logs and in the metrics.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    Waits,
    Approvals,
    Budgets,
    IdleTeams,
    Credentials,
    LostAttempts,
    NeedsRecovery,
    Relocations,
    PullRequests,
    Dispatch,
    Placement,
    Cancels,
    Stuck,
}

impl Step {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Waits => "sweep_waits",
            Self::Approvals => "sweep_approvals",
            Self::Budgets => "sweep_budgets",
            Self::IdleTeams => "sweep_idle_teams",
            Self::Credentials => "sweep_credentials",
            Self::LostAttempts => "reclaim_lost_attempts",
            Self::NeedsRecovery => "mark_needs_recovery",
            Self::Relocations => "advance_relocations",
            Self::PullRequests => "poll_pull_requests",
            Self::Dispatch => "dispatch",
            Self::Placement => "place_runs",
            Self::Cancels => "send_cancels",
            Self::Stuck => "mark_stuck",
        }
    }
}

/// The items that failed and when each may be tried again.
#[derive(Default)]
pub(crate) struct Failing {
    items: Mutex<HashMap<(Step, Uuid), Failure>>,
    #[cfg(feature = "testing")]
    injected: Mutex<std::collections::HashSet<(Step, Uuid)>>,
    /// A test's own clock for the backoff, once it stopped the real one.
    #[cfg(feature = "testing")]
    clock: Mutex<Option<Instant>>,
}

#[derive(Clone, Copy)]
struct Failure {
    org: OrganizationId,
    count: u32,
    retry_at: Instant,
}

impl Failing {
    /// The time the backoff is measured by: now, or a test's own clock.
    fn now(&self) -> Instant {
        #[cfg(feature = "testing")]
        if let Some(now) = *self
            .clock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
        {
            return now;
        }
        Instant::now()
    }

    fn due(&self, step: Step, id: Uuid, now: Instant) -> bool {
        self.items
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&(step, id))
            .is_none_or(|failure| failure.retry_at <= now)
    }

    /// The items of `org`'s `step` waiting before their next try, which its listing leaves out
    /// so that they do not fill its batch.
    fn waiting(&self, org: OrganizationId, step: Step, now: Instant) -> Vec<Uuid> {
        self.items
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .filter(|((s, _), failure)| *s == step && failure.org == org && failure.retry_at > now)
            .map(|((_, id), _)| *id)
            .collect()
    }

    /// Records one more failure of an item and returns how many in a row and the wait before
    /// the next try. Items not tried again for a long while are forgotten.
    fn failed(&self, org: OrganizationId, step: Step, id: Uuid, now: Instant) -> (u32, Duration) {
        let mut items = self
            .items
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        items.retain(|_, failure| failure.retry_at + LONGEST * 2 > now);
        let count = items.get(&(step, id)).map_or(0, |f| f.count) + 1;
        let wait = FIRST.saturating_mul(1 << (count - 1).min(16)).min(LONGEST);
        items.insert(
            (step, id),
            Failure {
                org,
                count,
                retry_at: now + wait,
            },
        );
        (count, wait)
    }

    fn succeeded(&self, step: Step, id: Uuid) {
        self.items
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&(step, id));
    }

    #[cfg(feature = "testing")]
    fn injected(&self, step: Step, id: Uuid) -> bool {
        self.injected
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(&(step, id))
    }
}

impl Platform {
    /// The items of `org`'s `step` waiting before their next try, for its listing to leave out.
    pub(crate) fn backing_off(&self, org: OrganizationId, step: Step) -> Vec<Uuid> {
        self.failing.waiting(org, step, self.failing.now())
    }

    /// Runs one item of `step` in `work`'s transaction. A failing item's writes and changes are
    /// undone and the transaction stays usable for the next item. Returns None when the item
    /// failed or is waiting before its next try; an error only when the transaction itself
    /// cannot go on.
    pub(crate) async fn item<T>(
        &self,
        org: OrganizationId,
        work: &mut Work,
        step: Step,
        id: Uuid,
        body: impl AsyncFnOnce(&mut Work) -> Result<T>,
    ) -> Result<Option<T>> {
        if !self.failing.due(step, id, self.failing.now()) {
            return Ok(None);
        }
        let changes = work.changes.len();
        let item = work.tenant.begin_item().await.map_err(internal)?;
        #[cfg_attr(not(feature = "testing"), allow(unused_mut))]
        let mut done = body(work).await;
        #[cfg(feature = "testing")]
        if done.is_ok() && self.failing.injected(step, id) {
            let failed = work.tenant.fail().await.map_err(internal);
            done = failed.and_then(|()| Err(Error::internal("an injected failure")));
        }
        match done {
            Ok(value) => {
                work.tenant.keep_item(item).await.map_err(internal)?;
                self.failing.succeeded(step, id);
                Ok(Some(value))
            }
            Err(error) => {
                work.tenant.rollback_item(item).await.map_err(internal)?;
                work.changes.truncate(changes);
                self.item_failed(org, step, id, &error);
                Ok(None)
            }
        }
    }

    /// Runs one item of `step` that works in transactions of its own. Returns None when the item
    /// failed or is waiting before its next try.
    pub(crate) async fn own_item<T>(
        &self,
        org: OrganizationId,
        step: Step,
        id: Uuid,
        body: impl AsyncFnOnce() -> Result<T>,
    ) -> Option<T> {
        if !self.failing.due(step, id, self.failing.now()) {
            return None;
        }
        #[cfg(feature = "testing")]
        if self.failing.injected(step, id) {
            self.item_failed(org, step, id, &Error::internal("an injected failure"));
            return None;
        }
        match body().await {
            Ok(value) => {
                self.failing.succeeded(step, id);
                Some(value)
            }
            Err(error) => {
                self.item_failed(org, step, id, &error);
                None
            }
        }
    }

    fn item_failed(&self, org: OrganizationId, step: Step, id: Uuid, error: &Error) {
        let (failures, wait) = self.failing.failed(org, step, id, self.failing.now());
        metrics::counter!("gremlet_orchestration_item_failures_total", "step" => step.as_str())
            .increment(1);
        tracing::warn!(
            %org,
            step = step.as_str(),
            item = %id,
            failures,
            retry_in_seconds = wait.as_secs(),
            %error,
            "an item of the orchestration pass failed and was skipped"
        );
    }

    /// Notes a step that failed as a whole, before or after its items; the pass goes on.
    pub(crate) fn step_failed(&self, org: OrganizationId, step: Step, error: &Error) {
        metrics::counter!("gremlet_orchestration_step_failures_total", "step" => step.as_str())
            .increment(1);
        tracing::warn!(%org, step = step.as_str(), %error, "a step of the orchestration pass failed");
    }

    /// Stops the clock the backoff is measured by, so an item that failed waits before its next
    /// try however slowly the test runs, until [`Self::advance_backoff_clock`] moves it on.
    #[cfg(feature = "testing")]
    pub fn stop_backoff_clock(&self) {
        *self
            .failing
            .clock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Instant::now());
    }

    /// Moves the backoff's stopped clock on by `by`.
    #[cfg(feature = "testing")]
    pub fn advance_backoff_clock(&self, by: Duration) {
        if let Some(now) = self
            .failing
            .clock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut()
        {
            *now += by;
        }
    }

    /// Makes every later try of one item fail, inside its transaction where it has one, as a
    /// broken row would.
    #[cfg(feature = "testing")]
    pub fn fail_item(&self, step: Step, id: Uuid) {
        self.failing
            .injected
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert((step, id));
    }

    /// Lets one item succeed again, and forgets its failures, after [`Self::fail_item`].
    #[cfg(feature = "testing")]
    pub fn heal_item(&self, step: Step, id: Uuid) {
        self.failing
            .injected
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&(step, id));
        self.failing.succeeded(step, id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_item_that_keeps_failing_waits_longer_each_time_up_to_the_longest() {
        let failing = Failing::default();
        let org = OrganizationId::new();
        let id = Uuid::now_v7();
        let other = Uuid::now_v7();
        let start = Instant::now();
        assert!(failing.due(Step::Waits, id, start));
        let waits: Vec<u64> = (0..10)
            .map(|_| failing.failed(org, Step::Waits, id, start).1.as_secs())
            .collect();
        assert_eq!(waits, [2, 4, 8, 16, 32, 64, 128, 256, 300, 300]);
        assert!(!failing.due(Step::Waits, id, start + Duration::from_secs(299)));
        assert!(failing.due(Step::Waits, id, start + LONGEST));
        assert!(
            failing.due(Step::Waits, other, start),
            "other items are not held back"
        );
        assert!(
            failing.due(Step::Placement, id, start),
            "nor the same id in another step"
        );
        assert_eq!(failing.waiting(org, Step::Waits, start), [id]);
        assert!(failing.waiting(org, Step::Placement, start).is_empty());
        assert!(
            failing
                .waiting(OrganizationId::new(), Step::Waits, start)
                .is_empty(),
            "nor another organization's listing"
        );
        assert!(
            failing
                .waiting(org, Step::Waits, start + LONGEST)
                .is_empty(),
            "an item due again is listed again"
        );
        failing.succeeded(Step::Waits, id);
        assert!(failing.due(Step::Waits, id, start));
        assert_eq!(
            failing.failed(org, Step::Waits, id, start).1,
            FIRST,
            "success starts over"
        );
    }

    #[test]
    fn an_item_not_tried_again_for_long_is_forgotten() {
        let failing = Failing::default();
        let org = OrganizationId::new();
        let start = Instant::now();
        let old = Uuid::now_v7();
        failing.failed(org, Step::Waits, old, start);
        failing.failed(org, Step::Waits, Uuid::now_v7(), start + LONGEST * 3);
        let items = failing.items.lock().unwrap();
        assert!(!items.contains_key(&(Step::Waits, old)));
        assert_eq!(items.len(), 1);
    }
}
