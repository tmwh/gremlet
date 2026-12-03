//! Placement through the scheduler (US-05, US-06, US-07; architecture sections 7.4, 7.5 and
//! 7.7, WRK-7, WRK-20, AGT-17): a queued run goes only to a worker that qualifies, waits with one
//! named cause while none does, and starts by itself once one does. A run pays with the
//! worker's login for the team's harness, else the organization's key (D67); a personal worker,
//! and so its login, serves only its owner's runs.

#![allow(clippy::unwrap_used)]

use std::time::SystemTime;

use gremlet_core::id::{AccountId, IssueId, MemberId, UserId, WorkerId};
use gremlet_core::model::{Harness, PresenceState, Role, TriggerKind, Via};
use gremlet_core::principal::Principal;
use gremlet_core::worker::{
    AccountReport, Capabilities, HarnessInstallation, RepositoryHolding, WorkerStore,
};
use gremlet_ops::runs::{EndReport, ReportedPhase, StatusReport};
use gremlet_ops::scheduler::{Scheduler, accepts};
use gremlet_ops::testing::{RecordingChannel, TestOrganization, TestPlatform};
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use uuid::Uuid;

const FAKE_KEY: &str = "[redacted]";
const REPO: &str = "https://example.test/acme/core.git";

struct World {
    test: TestPlatform,
    org: TestOrganization,
    channel: RecordingChannel,
    project: String,
}

async fn world(default_pool: Option<&str>, repository: bool) -> Option<World> {
    let test = TestPlatform::new().await?;
    let org = test.organization("acme", "ACME").await;
    let mut input = json!({ "name": "Core", "key": "CORE", "default_pool": default_pool });
    if repository {
        input["repository"] =
            json!({ "provider": "git", "remote_url": REPO, "default_branch": "main" });
    }
    let project = test
        .platform
        .call(org.principal.clone(), Via::Api, "project.create", input)
        .await
        .unwrap();
    Some(World {
        project: project["id"].as_str().unwrap().to_owned(),
        test,
        org,
        channel: RecordingChannel::default(),
    })
}

impl World {
    async fn call(&self, principal: &Principal, name: &str, input: Value) -> Value {
        self.test
            .platform
            .call(principal.clone(), Via::Api, name, input)
            .await
            .unwrap_or_else(|error| panic!("{name}: {error}"))
    }

    fn admin(&self) -> Principal {
        self.org.principal.clone()
    }

    async fn member(&self, email: &str) -> Principal {
        let (user_id, member_id) = (UserId::new(), MemberId::new());
        let system = self.test.database().system();
        system
            .create_user(user_id.uuid(), email, email, None)
            .await
            .unwrap();
        system
            .add_member(
                member_id.uuid(),
                self.org.id.uuid(),
                user_id.uuid(),
                "member",
            )
            .await
            .unwrap();
        Principal::Member {
            org_id: self.org.id,
            member_id,
            user_id,
            role: Role::Member,
        }
    }

    async fn team(&self, extra: Value) -> String {
        let mut input = json!({ "project_id": self.project, "name": "Builders", "harness": "codex",
            "lead": { "name": "Lead" } });
        for (key, value) in extra.as_object().unwrap() {
            input[key] = value.clone();
        }
        let team = self.call(&self.admin(), "team.create", input).await;
        team["id"].as_str().unwrap().to_owned()
    }

    async fn issue(&self, by: &Principal, team: &str) -> String {
        let issue = self
            .call(
                by,
                "issue.create",
                json!({ "title": "Do the thing", "assignee_team_id": team,
                    "project_id": self.project }),
            )
            .await;
        issue["id"].as_str().unwrap().to_owned()
    }

    async fn pass(&self) {
        self.test
            .platform
            .orchestrate(self.org.id, &Scheduler, &self.channel)
            .await
            .unwrap();
    }

    async fn run(&self, issue: &str) -> Value {
        self.call(&self.admin(), "run.list", json!({ "issue": issue }))
            .await["items"][0]
            .clone()
    }

    async fn blocked(&self, issue: &str) -> Option<String> {
        self.pass().await;
        self.run(issue).await["blocked_reason"]
            .as_str()
            .map(str::to_owned)
    }

    fn placed_on(&self, issue: &str) -> Option<WorkerId> {
        self.channel
            .assignments()
            .iter()
            .rev()
            .find(|a| a.issue_id.to_string() == issue)
            .map(|a| a.worker_id)
    }

    async fn worker(&self, name: &str, pool: Option<&str>) -> Worker {
        let (id, connection) = self.test.enrolled_worker(self.org.id, name, pool).await;
        Worker { id, connection }
    }

    async fn offer(&self, worker: &Worker, versions: &[&str], max_attempts: Option<u32>) {
        self.offer_harness(worker, Harness::Codex, versions, max_attempts)
            .await;
    }

    async fn offer_harness(
        &self,
        worker: &Worker,
        harness: Harness,
        versions: &[&str],
        max_attempts: Option<u32>,
    ) {
        let credential = self
            .test
            .database()
            .credential(worker.id)
            .await
            .unwrap()
            .unwrap();
        self.test
            .database()
            .set_capabilities(
                &credential,
                worker.connection,
                Capabilities {
                    harnesses: versions
                        .iter()
                        .map(|v| HarnessInstallation {
                            harness,
                            version: (*v).to_owned(),
                        })
                        .collect(),
                    max_attempts,
                },
                SystemTime::now(),
            )
            .await
            .unwrap();
    }

    async fn signed_in(&self, worker: &Worker, accounts: &[&Value]) {
        let credential = self
            .test
            .database()
            .credential(worker.id)
            .await
            .unwrap()
            .unwrap();
        self.test
            .database()
            .set_accounts(
                &credential,
                worker.connection,
                accounts
                    .iter()
                    .map(|a| AccountReport {
                        harness: a["harness"].as_str().unwrap().parse().unwrap(),
                        state: PresenceState::SignedIn,
                        providers: a["provider"]
                            .as_str()
                            .map(|p| vec![p.to_owned()])
                            .unwrap_or_default(),
                    })
                    .collect(),
                SystemTime::now(),
            )
            .await
            .unwrap();
    }

    /// The worker's Codex login, its notice acknowledged by `by`; signed in once reported.
    async fn login(&self, by: &Principal, worker: &Worker) -> Value {
        self.call(
            by,
            "worker_login.acknowledge",
            json!({ "worker_id": worker.id, "harness": "codex", "notice_version": 1 }),
        )
        .await
    }

    /// What the team's next run would pay with.
    async fn credential_of(&self, team: &str) -> Value {
        self.call(&self.admin(), "team.credential", json!({ "team_id": team }))
            .await
    }

    /// The organization's Codex key.
    async fn api_key(&self) -> Value {
        self.call(
            &self.admin(),
            "organization_key.set",
            json!({ "harness": "codex", "api_key": FAKE_KEY }),
        )
        .await
    }

    async fn holds(&self, worker: &Worker, checkout_path: Option<&str>) {
        let credential = self
            .test
            .database()
            .credential(worker.id)
            .await
            .unwrap()
            .unwrap();
        self.test
            .database()
            .set_repositories(
                &credential,
                worker.connection,
                vec![RepositoryHolding {
                    remote_url: REPO.to_owned(),
                    fetch: "blobless".to_owned(),
                    size_bytes: 1,
                    last_fetch_at: None,
                    clone_millis: 1,
                    warm_checkout: false,
                    checkout_path: checkout_path.map(str::to_owned),
                }],
                SystemTime::now(),
            )
            .await
            .unwrap();
    }

    /// Records that the login is at its limit until `from_now` from now, as a limit error does.
    async fn limit(&self, login: &Value, from_now: time::Duration) -> OffsetDateTime {
        let account: AccountId = login["id"].as_str().unwrap().parse().unwrap();
        let until = (OffsetDateTime::now_utc() + from_now)
            .replace_nanosecond(0)
            .unwrap();
        sqlx::query(
            "INSERT INTO account_limit (org_id, account_id, \"window\", resets_at, limited_until, \
             source) VALUES ($1, $2, 'turn', $3, $3, 'limit_error') \
             ON CONFLICT (account_id, \"window\") \
             DO UPDATE SET resets_at = $3, limited_until = $3",
        )
        .bind(self.org.id.uuid())
        .bind(account.uuid())
        .bind(until)
        .execute(self.test.database().pool())
        .await
        .unwrap();
        until
    }

    /// Brings the issue's open timer waits due now, as if their time had come.
    async fn fire_timers(&self, issue: &str) {
        let issue: IssueId = issue.parse().unwrap();
        self.sql(
            "UPDATE wait SET due_at = now() WHERE issue_id = $1 AND kind = 'timer' \
             AND resolution IS NULL",
            issue.uuid(),
        )
        .await;
    }

    async fn runs(&self, issue: &str) -> Vec<Value> {
        self.call(&self.admin(), "run.list", json!({ "issue": issue }))
            .await["items"]
            .as_array()
            .unwrap()
            .clone()
    }

    /// When the issue's open timer waits come due.
    async fn timers(&self, issue: &str) -> Vec<OffsetDateTime> {
        self.call(&self.admin(), "wait.list", json!({ "issue": issue }))
            .await["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|wait| wait["kind"] == "timer")
            .map(|wait| at(&wait["due_at"]))
            .collect()
    }

    /// The issue's `account_limited` notices, oldest first.
    async fn limit_notices(&self, issue: &str) -> Vec<Value> {
        self.notices(issue, "account_limited").await
    }

    /// The issue's notices with this code, oldest first.
    async fn notices(&self, issue: &str, code: &str) -> Vec<Value> {
        self.call(&self.admin(), "issue.transcript", json!({ "issue": issue }))
            .await["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["kind"] == "notice" && e["payload"]["code"] == code)
            .map(|e| e["payload"].clone())
            .collect()
    }

    /// Passes as the platform does, through its own run channel, which records each attempt.
    async fn dispatch(&self) {
        self.test
            .platform
            .orchestrate(self.org.id, &Scheduler, self.test.platform.runs())
            .await
            .unwrap();
    }

    /// The issue's latest attempt: its run, number and worker.
    async fn attempt(&self, issue: &str) -> Option<(Uuid, i32, Uuid)> {
        let issue: IssueId = issue.parse().unwrap();
        sqlx::query_as(
            "SELECT a.run_id, a.attempt, a.worker_id FROM run_attempt a \
             JOIN run r ON r.id = a.run_id WHERE r.issue_id = $1 \
             ORDER BY a.created_at DESC LIMIT 1",
        )
        .bind(issue.uuid())
        .fetch_optional(self.test.database().pool())
        .await
        .unwrap()
    }

    /// The issue's latest attempt reports running, then ends cleanly, as a harness's own end does.
    async fn end_run(&self, worker: &Worker, issue: &str) {
        let (run_id, attempt, worker_id) = self.attempt(issue).await.unwrap();
        assert_eq!(worker_id, worker.id.uuid());
        let credential = self
            .test
            .database()
            .credential(worker.id)
            .await
            .unwrap()
            .unwrap();
        for end in [
            None,
            Some(EndReport {
                reason: "completed".to_owned(),
                ..EndReport::default()
            }),
        ] {
            self.test
                .platform
                .worker_status(
                    &credential,
                    &StatusReport {
                        run_id: gremlet_core::id::RunId::from_uuid(run_id).to_string(),
                        attempt: u32::try_from(attempt).unwrap(),
                        phase: if end.is_some() {
                            ReportedPhase::Ended
                        } else {
                            ReportedPhase::Running
                        },
                        end,
                        reason: String::new(),
                        blocked_reason: None,
                        disk: Value::Null,
                    },
                )
                .await
                .unwrap();
        }
    }

    /// The issue's latest attempt reports running, then ends at its login's limit with no reset
    /// named, as a harness's limit error does. Returns how long the login is limited for.
    async fn end_at_limit(
        &self,
        worker: &Worker,
        issue: &str,
        account: AccountId,
    ) -> time::Duration {
        let (run_id, attempt, worker_id) = self.attempt(issue).await.unwrap();
        assert_eq!(worker_id, worker.id.uuid());
        let credential = self
            .test
            .database()
            .credential(worker.id)
            .await
            .unwrap()
            .unwrap();
        for end in [
            None,
            Some(EndReport {
                reason: "limit".to_owned(),
                harness_session_id: "session-1".to_owned(),
                ..EndReport::default()
            }),
        ] {
            self.test
                .platform
                .worker_status(
                    &credential,
                    &StatusReport {
                        run_id: gremlet_core::id::RunId::from_uuid(run_id).to_string(),
                        attempt: u32::try_from(attempt).unwrap(),
                        phase: if end.is_some() {
                            ReportedPhase::Ended
                        } else {
                            ReportedPhase::Running
                        },
                        end,
                        reason: String::new(),
                        blocked_reason: None,
                        disk: Value::Null,
                    },
                )
                .await
                .unwrap();
        }
        let (until, observed): (OffsetDateTime, OffsetDateTime) = sqlx::query_as(
            "SELECT limited_until, observed_at FROM account_limit \
             WHERE account_id = $1 AND \"window\" = 'turn'",
        )
        .bind(account.uuid())
        .fetch_one(self.test.database().pool())
        .await
        .unwrap();
        until - observed
    }

    /// The issue's latest attempt reports running, then ends at the organization's key limit
    /// with no reset named, as a harness's limit error on a key does. Returns how long the key
    /// is limited for.
    async fn end_key_at_limit(&self, worker: &Worker, issue: &str) -> time::Duration {
        let (run_id, attempt, worker_id) = self.attempt(issue).await.unwrap();
        assert_eq!(worker_id, worker.id.uuid());
        let credential = self
            .test
            .database()
            .credential(worker.id)
            .await
            .unwrap()
            .unwrap();
        for end in [
            None,
            Some(EndReport {
                reason: "limit".to_owned(),
                harness_session_id: "session-1".to_owned(),
                ..EndReport::default()
            }),
        ] {
            self.test
                .platform
                .worker_status(
                    &credential,
                    &StatusReport {
                        run_id: gremlet_core::id::RunId::from_uuid(run_id).to_string(),
                        attempt: u32::try_from(attempt).unwrap(),
                        phase: if end.is_some() {
                            ReportedPhase::Ended
                        } else {
                            ReportedPhase::Running
                        },
                        end,
                        reason: String::new(),
                        blocked_reason: None,
                        disk: Value::Null,
                    },
                )
                .await
                .unwrap();
        }
        let (until, observed): (OffsetDateTime, OffsetDateTime) = sqlx::query_as(
            "SELECT limited_until, limit_observed_at FROM organization_harness_key \
             WHERE harness = 'codex'",
        )
        .fetch_one(self.test.database().pool())
        .await
        .unwrap();
        until - observed
    }

    fn last_triggers(&self) -> Vec<TriggerKind> {
        self.channel
            .assignments()
            .last()
            .unwrap()
            .triggers
            .iter()
            .map(|trigger| trigger.kind)
            .collect()
    }

    async fn sql(&self, sql: &str, id: Uuid) {
        sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()))
            .bind(id)
            .execute(self.test.database().pool())
            .await
            .unwrap();
    }
}

struct Worker {
    id: WorkerId,
    connection: Uuid,
}

fn member_uuid(principal: &Principal) -> Uuid {
    principal.member_id().uuid()
}

fn at(value: &Value) -> OffsetDateTime {
    OffsetDateTime::parse(value.as_str().unwrap(), &Rfc3339).unwrap()
}

/// Decision A on limits (D31, US-23.1): a run that only a limited login keeps from starting ends
/// as waiting, with a timer at the lift and a notice naming the login, so the team is free. A
/// timer that fires while the login is still limited waits again at the newly reported lift
/// with a new notice, and the run after the lift starts with every trigger the issue gathered.
#[tokio::test]
async fn us_23_1_a_run_held_only_by_a_limited_login_waits_again_until_the_limit_lifts() {
    let Some(w) = world(None, false).await else {
        return;
    };
    let team = w.team(json!({})).await;
    let shared = w.worker("shared", None).await;
    w.offer(&shared, &["0.9.0"], Some(4)).await;
    let login = w.login(&w.admin(), &shared).await;
    w.signed_in(&shared, &[&login]).await;
    let first_lift = w.limit(&login, time::Duration::hours(1)).await;

    let issue = w.issue(&w.admin(), &team).await;
    w.pass().await;
    assert_eq!(w.placed_on(&issue), None);
    let runs = w.runs(&issue).await;
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["state"], "ended", "the team is not held: {runs:?}");
    assert_eq!(runs[0]["outcome"], "waiting");
    assert_eq!(w.timers(&issue).await, vec![first_lift]);
    let notices = w.limit_notices(&issue).await;
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0]["worker_id"], json!(shared.id));
    assert_eq!(notices[0]["harness"], login["harness"]);
    assert!(
        notices[0].get("account_id").is_none(),
        "a transcript never names a login"
    );
    assert_eq!(at(&notices[0]["limited_until"]), first_lift);

    let second_lift = w.limit(&login, time::Duration::hours(2)).await;
    w.fire_timers(&issue).await;
    w.pass().await;
    assert_eq!(w.placed_on(&issue), None, "the login is still limited");
    let runs = w.runs(&issue).await;
    assert_eq!(runs.len(), 2);
    for run in &runs {
        assert_eq!(run["state"], "ended", "the team is not held: {runs:?}");
        assert_eq!(run["outcome"], "waiting");
    }
    assert_eq!(
        w.timers(&issue).await,
        vec![second_lift],
        "a new timer at the newly reported lift"
    );
    let notices = w.limit_notices(&issue).await;
    assert_eq!(notices.len(), 2);
    assert_eq!(notices[1]["worker_id"], json!(shared.id));
    assert_eq!(notices[1]["harness"], login["harness"]);
    assert!(
        notices[1].get("account_id").is_none(),
        "a transcript never names a login"
    );
    assert_eq!(at(&notices[1]["limited_until"]), second_lift);

    w.limit(&login, -time::Duration::minutes(1)).await;
    w.fire_timers(&issue).await;
    w.pass().await;
    assert_eq!(w.placed_on(&issue), Some(shared.id));
    assert_eq!(
        w.last_triggers(),
        vec![
            TriggerKind::Assignment,
            TriggerKind::Timer,
            TriggerKind::Timer
        ],
        "the lead sees its assignment and both waits"
    );
    w.test.drop().await;
}

/// US-23.1, from the limit error itself: an attempt that ends at its login's limit with no
/// reset named marks the login limited for a backoff of 30 seconds, doubling while the errors
/// follow one another. The run ends as waiting, the issue waits on a timer until the login
/// lifts with a notice naming that time, the timer starts a new run of the same issue by
/// itself, and the team takes other work on another login meanwhile.
#[tokio::test]
async fn us_23_1_a_limit_error_without_a_reset_waits_out_a_doubling_backoff() {
    let Some(w) = world(None, false).await else {
        return;
    };
    let team = w.team(json!({})).await;
    let first = w.worker("first", None).await;
    w.offer(&first, &["0.9.0"], Some(4)).await;
    let login = w.login(&w.admin(), &first).await;
    w.signed_in(&first, &[&login]).await;
    let account: AccountId = login["id"].as_str().unwrap().parse().unwrap();
    let near = |span: time::Duration, seconds: i64| {
        (span - time::Duration::seconds(seconds)).abs() < time::Duration::seconds(2)
    };

    let issue = w.issue(&w.admin(), &team).await;
    w.dispatch().await;
    assert_eq!(w.attempt(&issue).await.map(|a| a.2), Some(first.id.uuid()));
    let span = w.end_at_limit(&first, &issue, account).await;
    assert!(near(span, 30), "the first backoff is 30 seconds: {span}");
    let runs = w.runs(&issue).await;
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["state"], "ended", "{runs:?}");
    assert_eq!(runs[0]["outcome"], "waiting", "{runs:?}");
    let timers = w.timers(&issue).await;
    assert_eq!(timers.len(), 1);
    let notices = w.limit_notices(&issue).await;
    assert_eq!(notices.len(), 1);
    assert_eq!(at(&notices[0]["limited_until"]), timers[0]);

    w.sql(
        "UPDATE account_limit SET limited_until = limited_until - interval '31 seconds', \
         observed_at = observed_at - interval '31 seconds' WHERE account_id = $1",
        account.uuid(),
    )
    .await;
    w.fire_timers(&issue).await;
    w.dispatch().await;
    assert_eq!(w.runs(&issue).await.len(), 2, "the timer starts a new run");
    assert_eq!(w.attempt(&issue).await.map(|a| a.2), Some(first.id.uuid()));
    let span = w.end_at_limit(&first, &issue, account).await;
    assert!(near(span, 60), "the backoff doubles: {span}");
    let runs = w.runs(&issue).await;
    assert!(
        runs.iter()
            .all(|run| run["state"] == "ended" && run["outcome"] == "waiting"),
        "{runs:?}"
    );
    assert_eq!(w.limit_notices(&issue).await.len(), 2);

    let second = w.worker("second", None).await;
    w.offer(&second, &["0.9.0"], Some(4)).await;
    let other_login = w.login(&w.admin(), &second).await;
    w.signed_in(&second, &[&other_login]).await;
    let other = w.issue(&w.admin(), &team).await;
    w.dispatch().await;
    assert_eq!(
        w.attempt(&other).await.map(|a| a.2),
        Some(second.id.uuid()),
        "the team takes other work"
    );
    assert_eq!(
        w.runs(&issue).await.len(),
        2,
        "the waiting issue starts only at its timer"
    );
    w.test.drop().await;
}

/// US-25.5: a queued run that a hold stops before any attempt hands its triggers to the run
/// after the release, so the lead sees its assignment and not only the resume.
#[tokio::test]
async fn us_25_5_a_queued_run_a_hold_stops_hands_its_triggers_to_the_run_after_the_release() {
    let Some(w) = world(None, false).await else {
        return;
    };
    let team = w.team(json!({})).await;
    let issue = w.issue(&w.admin(), &team).await;
    assert_eq!(w.blocked(&issue).await.as_deref(), Some("no_worker"));

    let hold = w
        .call(&w.admin(), "hold.place", json!({ "issue": issue }))
        .await;
    w.pass().await;
    let runs = w.runs(&issue).await;
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["state"], "ended", "{runs:?}");
    assert_eq!(runs[0]["stop_reason"], "held");

    w.call(&w.admin(), "hold.release", json!({ "hold_id": hold["id"] }))
        .await;
    let shared = w.worker("shared", None).await;
    w.offer(&shared, &["0.9.0"], Some(4)).await;
    let login = w.login(&w.admin(), &shared).await;
    w.signed_in(&shared, &[&login]).await;
    w.pass().await;
    assert_eq!(w.placed_on(&issue), Some(shared.id));
    assert_eq!(
        w.last_triggers(),
        vec![TriggerKind::Assignment, TriggerKind::Resume]
    );
    w.test.drop().await;
}

#[tokio::test]
async fn a_run_waits_with_one_cause_until_a_worker_qualifies_and_then_starts_by_itself() {
    let Some(w) = world(Some("linux"), false).await else {
        return;
    };
    let team = w.team(json!({})).await;
    let issue = w.issue(&w.admin(), &team).await;
    assert_eq!(w.blocked(&issue).await.as_deref(), Some("no_worker"));

    let mac = w.worker("mac", Some("mac")).await;
    w.offer(&mac, &["0.9.0"], Some(4)).await;
    let mac_login = w.login(&w.admin(), &mac).await;
    w.signed_in(&mac, &[&mac_login]).await;
    assert_eq!(
        w.blocked(&issue).await.as_deref(),
        Some("no_worker"),
        "a worker of another pool never takes the project's runs"
    );

    let linux = w.worker("linux", Some("linux")).await;
    assert_eq!(w.blocked(&issue).await.as_deref(), Some("harness_missing"));
    w.offer(&linux, &["0.9.0"], Some(4)).await;
    assert_eq!(w.blocked(&issue).await.as_deref(), Some("account_missing"));
    let linux_login = w.login(&w.admin(), &linux).await;
    assert_eq!(
        w.blocked(&issue).await.as_deref(),
        Some("account_missing"),
        "a login counts only once the worker reports it signed in"
    );
    w.signed_in(&linux, &[&linux_login]).await;
    w.offer(&linux, &["0.9.0"], Some(0)).await;
    assert_eq!(w.blocked(&issue).await.as_deref(), Some("capacity"));
    w.offer(&linux, &["0.9.0"], Some(4)).await;
    w.pass().await;
    assert_eq!(w.placed_on(&issue), Some(linux.id));
    assert_eq!(w.run(&issue).await["state"], "starting");
    assert!(
        w.channel
            .assignments()
            .iter()
            .all(|a| a.worker_id != mac.id)
    );

    // US-06.4: a worker set for two runs takes two teams' runs at once, a third waits with
    // capacity, and it starts as soon as one of the two ends and frees its slot.
    w.offer(&linux, &["0.9.0"], Some(2)).await;
    let mut queued = Vec::new();
    for name in ["Writers", "Reviewers", "Auditors"] {
        let team = w.team(json!({ "name": name })).await;
        queued.push(w.issue(&w.admin(), &team).await);
    }
    w.dispatch().await;
    for issue in &queued[..2] {
        assert_eq!(
            w.attempt(issue).await.map(|a| a.2),
            Some(linux.id.uuid()),
            "two of the worker's two slots are taken"
        );
    }
    let waiting = w.run(&queued[2]).await;
    assert_eq!(
        waiting["blocked_reason"].as_str(),
        Some("capacity"),
        "the third team's run has no slot: {waiting}"
    );
    assert_eq!(w.attempt(&queued[2]).await, None, "so it starts nothing");

    w.end_run(&linux, &queued[0]).await;
    w.dispatch().await;
    assert_eq!(
        w.attempt(&queued[2]).await.map(|a| a.2),
        Some(linux.id.uuid()),
        "it starts once a slot frees"
    );
}

#[tokio::test]
async fn the_team_target_its_version_pin_and_availability_decide() {
    let Some(w) = world(Some("linux"), false).await else {
        return;
    };
    w.api_key().await;
    let gpu = w.worker("gpu", Some("gpu")).await;
    let linux = w.worker("linux", Some("linux")).await;
    w.offer(&gpu, &["1.20.0"], Some(2)).await;
    w.offer(&linux, &["1.2.3"], Some(2)).await;

    let pinned = w
        .team(json!({ "name": "Pinned", "target_pool": "gpu", "harness_version_pin": "1.2" }))
        .await;
    let issue = w.issue(&w.admin(), &pinned).await;
    assert_eq!(
        w.blocked(&issue).await.as_deref(),
        Some("harness_missing"),
        "1.2 does not accept 1.20.0, and the team's pool wins over the project's"
    );
    w.offer(&gpu, &["1.20.0", "1.2.9"], Some(2)).await;
    w.pass().await;
    assert_eq!(w.placed_on(&issue), Some(gpu.id));

    let on_worker = w
        .team(json!({ "name": "On one worker", "target_worker_id": linux.id }))
        .await;
    w.sql(
        "UPDATE worker SET status = 'offline' WHERE id = $1",
        linux.id.uuid(),
    )
    .await;
    let second = w.issue(&w.admin(), &on_worker).await;
    assert_eq!(w.blocked(&second).await.as_deref(), Some("worker_offline"));
    w.sql(
        "UPDATE worker SET status = 'online' WHERE id = $1",
        linux.id.uuid(),
    )
    .await;
    w.pass().await;
    assert_eq!(w.placed_on(&second), Some(linux.id));
    w.test.drop().await;
}

/// US-07.3 (D67): a member's login on their own worker serves only their own runs. Another
/// member's run never goes there, even when it is the only worker with a login; it waits, and
/// goes to a shared worker once the organization's key can pay for it.
#[tokio::test]
async fn us_07_3_a_personal_workers_login_serves_only_its_owners_runs() {
    let Some(w) = world(None, false).await else {
        return;
    };
    let team = w.team(json!({})).await;
    let b = w.member("b@acme.example").await;
    let laptop = w.worker("a-laptop", None).await;
    w.sql(
        &format!(
            "UPDATE worker SET owner_member_id = '{}' WHERE id = $1",
            member_uuid(&w.admin())
        ),
        laptop.id.uuid(),
    )
    .await;
    let shared = w.worker("shared", None).await;
    for worker in [&laptop, &shared] {
        w.offer(worker, &["0.9.0"], Some(4)).await;
    }
    let a_login = w.login(&w.admin(), &laptop).await;
    w.signed_in(&laptop, &[&a_login]).await;

    let b_issue = w.issue(&b, &team).await;
    assert_eq!(
        w.blocked(&b_issue).await.as_deref(),
        Some("account_missing"),
        "A's login on A's laptop is the only one, and B's run may not use it"
    );
    assert_eq!(w.placed_on(&b_issue), None);

    let a_team = w.team(json!({ "name": "A's team" })).await;
    let a_issue = w.issue(&w.admin(), &a_team).await;
    w.pass().await;
    assert_eq!(
        w.placed_on(&a_issue),
        Some(laptop.id),
        "A's own run uses A's login"
    );

    w.api_key().await;
    w.pass().await;
    assert_eq!(
        w.placed_on(&b_issue),
        Some(shared.id),
        "B's run goes to the shared worker, paid by the organization's key"
    );
    let assignment = w.channel.assignments().last().unwrap().clone();
    assert_eq!(assignment.responsible_member_id.uuid(), member_uuid(&b));
    w.test.drop().await;
}

/// D70: a login the worker reports but nobody has acknowledged is listed as present on the
/// machine and never pays for a run; acknowledging it starts using it under the same id.
#[tokio::test]
async fn us_07_5_a_worker_without_a_login_in_use_runs_on_the_organizations_key_else_waits() {
    let Some(w) = world(None, false).await else {
        return;
    };
    let team = w.team(json!({})).await;
    let shared = w.worker("shared", None).await;
    w.offer(&shared, &["0.9.0"], Some(4)).await;
    w.signed_in(&shared, &[&json!({ "harness": "codex" })])
        .await;
    let listed = w
        .call(
            &w.admin(),
            "worker_login.list",
            json!({ "worker_id": shared.id }),
        )
        .await;
    let present = listed["items"][0].clone();
    assert_eq!(listed["items"].as_array().unwrap().len(), 1, "{listed}");
    assert_eq!(present["harness"], "codex");
    assert_eq!(present["state"], "signed_in");
    assert_eq!(present["acknowledged"], false);
    assert_eq!(present["blocked"], "needs_acknowledgement");
    assert_eq!(present["provider"], "openai");
    assert!(present["notice"]["version"].is_number(), "{present}");

    let issue = w.issue(&w.admin(), &team).await;
    assert_eq!(
        w.blocked(&issue).await.as_deref(),
        Some("account_missing"),
        "a login present on the machine is not used until its notice is acknowledged"
    );
    assert_eq!(w.placed_on(&issue), None);

    w.api_key().await;
    w.pass().await;
    assert_eq!(
        w.placed_on(&issue),
        Some(shared.id),
        "the organization's key pays for the run, since the present login is not in use"
    );

    let login = w.login(&w.admin(), &shared).await;
    assert_eq!(
        login["id"], present["id"],
        "acknowledging keeps the login's id"
    );
    assert_eq!(login["acknowledged"], true);
    assert_eq!(login["state"], "signed_in");
    w.test.drop().await;
}

#[tokio::test]
async fn us_05_4_a_personal_worker_takes_only_its_owners_runs() {
    let Some(w) = world(None, false).await else {
        return;
    };
    let team = w.team(json!({})).await;
    let b = w.member("b@acme.example").await;
    let laptop = w.worker("a-laptop", None).await;
    w.sql(
        &format!(
            "UPDATE worker SET owner_member_id = '{}' WHERE id = $1",
            member_uuid(&w.admin())
        ),
        laptop.id.uuid(),
    )
    .await;
    w.offer(&laptop, &["0.9.0"], Some(4)).await;
    w.api_key().await;

    let b_issue = w.issue(&b, &team).await;
    assert_eq!(w.blocked(&b_issue).await.as_deref(), Some("no_worker"));
    assert_eq!(w.placed_on(&b_issue), None);

    let a_team = w.team(json!({ "name": "A's team" })).await;
    let a_issue = w.issue(&w.admin(), &a_team).await;
    w.pass().await;
    assert_eq!(w.placed_on(&a_issue), Some(laptop.id));
    w.test.drop().await;
}

#[tokio::test]
async fn a_personal_worker_whose_owner_is_deactivated_takes_no_run_and_is_not_authenticated() {
    let Some(w) = world(None, false).await else {
        return;
    };
    let team = w.team(json!({})).await;
    let b = w.member("b@acme.example").await;
    let laptop = w.worker("b-laptop", None).await;
    w.sql(
        &format!(
            "UPDATE worker SET owner_member_id = '{}' WHERE id = $1",
            member_uuid(&b)
        ),
        laptop.id.uuid(),
    )
    .await;
    w.offer(&laptop, &["0.9.0"], Some(4)).await;
    w.api_key().await;

    // The only worker that may take b's runs is b's own, and it is paused while the run is
    // queued.
    w.sql(
        "UPDATE worker SET availability = 'paused' WHERE id = $1",
        laptop.id.uuid(),
    )
    .await;
    let issue = w.issue(&b, &team).await;
    assert_eq!(w.blocked(&issue).await.as_deref(), Some("no_worker"));
    assert_eq!(w.placed_on(&issue), None);

    w.call(
        &w.admin(),
        "member.deactivate",
        json!({ "member_id": b.member_id() }),
    )
    .await;
    w.sql(
        "UPDATE worker SET availability = 'accepting' WHERE id = $1",
        laptop.id.uuid(),
    )
    .await;
    let credential = w
        .test
        .database()
        .credential(laptop.id)
        .await
        .unwrap()
        .unwrap();
    assert!(
        credential.owner_deactivated,
        "the worker knows its owner is gone"
    );
    w.pass().await;
    assert_eq!(
        w.placed_on(&issue),
        None,
        "a deactivated member's laptop takes no run, even though it is the only one that may"
    );
    let refused = w
        .test
        .platform
        .runs()
        .outbox(&credential)
        .await
        .expect_err("its authentication is refused");
    assert_eq!(refused.code, gremlet_core::ErrorCode::Forbidden);
    assert!(refused.to_string().contains("deactivated"), "{refused}");

    w.call(
        &w.admin(),
        "member.reactivate",
        json!({ "member_id": b.member_id() }),
    )
    .await;
    w.pass().await;
    assert_eq!(
        w.placed_on(&issue),
        Some(laptop.id),
        "reactivating the owner puts its laptop back to work"
    );
    w.test.drop().await;
}

#[tokio::test]
async fn a_worker_that_holds_the_repository_is_preferred_and_a_cold_one_waits_its_turn() {
    let Some(w) = world(None, true).await else {
        return;
    };
    let team = w.team(json!({})).await;
    w.api_key().await;
    let warm = w.worker("warm", None).await;
    let cold = w.worker("cold", None).await;
    w.offer(&warm, &["0.9.0"], Some(0)).await;
    w.offer(&cold, &["0.9.0"], Some(4)).await;
    w.holds(&warm, None).await;

    let issue = w.issue(&w.admin(), &team).await;
    assert_eq!(
        w.blocked(&issue).await.as_deref(),
        Some("capacity"),
        "the warm worker is busy, and the cold one waits for it up to max_cold_wait"
    );
    let run: Uuid = w.run(&issue).await["id"]
        .as_str()
        .unwrap()
        .parse::<gremlet_core::id::RunId>()
        .unwrap()
        .uuid();
    w.sql(
        "UPDATE run SET started_at = started_at - interval '11 minutes' WHERE id = $1",
        run,
    )
    .await;
    w.pass().await;
    assert_eq!(w.placed_on(&issue), Some(cold.id));

    let next = w.team(json!({ "name": "Second" })).await;
    w.offer(&warm, &["0.9.0"], Some(4)).await;
    let second = w.issue(&w.admin(), &next).await;
    w.pass().await;
    assert_eq!(
        w.placed_on(&second),
        Some(warm.id),
        "a free warm worker wins"
    );
    w.test.drop().await;
}

#[tokio::test]
async fn the_existing_checkout_mode_runs_only_on_the_responsible_members_own_worker() {
    let Some(w) = world(None, true).await else {
        return;
    };
    w.call(
        &w.admin(),
        "workspace_policy.set",
        json!({ "project_id": w.project, "mode": "existing" }),
    )
    .await;
    let team = w.team(json!({})).await;
    w.api_key().await;
    let server = w.worker("server", None).await;
    w.offer(&server, &["0.9.0"], Some(4)).await;
    let issue = w.issue(&w.admin(), &team).await;
    assert_eq!(w.blocked(&issue).await.as_deref(), Some("no_worker"));

    let laptop = w.worker("laptop", None).await;
    w.sql(
        &format!(
            "UPDATE worker SET owner_member_id = '{}' WHERE id = $1",
            member_uuid(&w.admin())
        ),
        laptop.id.uuid(),
    )
    .await;
    w.offer(&laptop, &["0.9.0"], Some(4)).await;
    assert_eq!(
        w.blocked(&issue).await.as_deref(),
        Some("no_worker"),
        "a worker that does not announce existing checkouts never takes one"
    );
    w.sql(
        "UPDATE worker SET features = '{workspace.existing.v1}' WHERE id = $1",
        laptop.id.uuid(),
    )
    .await;
    assert_eq!(
        w.blocked(&issue).await.as_deref(),
        Some("no_worker"),
        "the member's worker serves an existing checkout only once it reports one"
    );
    w.holds(&laptop, Some("/Users/owner/src/core")).await;
    w.pass().await;
    assert_eq!(w.placed_on(&issue), Some(laptop.id));
    w.test.drop().await;
}

/// Architecture section 7.7: in the shared mode the checkout is one slot per project and
/// worker, so the scheduler prefers a worker whose checkout no other issue holds; placement, not
/// the scheduler, takes the lease.
#[tokio::test]
async fn a_shared_checkout_run_prefers_a_worker_whose_lease_is_free() {
    let Some(w) = world(None, true).await else {
        return;
    };
    w.call(
        &w.admin(),
        "workspace_policy.set",
        json!({ "project_id": w.project, "mode": "shared" }),
    )
    .await;
    let first_team = w
        .team(json!({ "name": "First", "repo_access": "write" }))
        .await;
    let second_team = w
        .team(json!({ "name": "Second", "repo_access": "write" }))
        .await;
    w.api_key().await;
    let plain = w.worker("plain", None).await;
    w.offer(&plain, &["0.9.0"], Some(4)).await;
    let first_issue = w.issue(&w.admin(), &first_team).await;
    assert_eq!(
        w.blocked(&first_issue).await.as_deref(),
        Some("no_worker"),
        "a worker that does not announce the shared mode never takes a shared checkout"
    );
    let mut shared = Vec::new();
    for name in ["one", "two"] {
        let worker = w.worker(name, None).await;
        w.offer(&worker, &["0.9.0"], Some(4)).await;
        w.sql(
            "UPDATE worker SET features = '{workspace.shared.v1,runtime.container.v1}' WHERE id = $1",
            worker.id.uuid(),
        )
        .await;
        shared.push(worker.id);
    }
    w.pass().await;
    let first = w.placed_on(&first_issue).unwrap();
    assert!(shared.contains(&first));

    let second_issue = w.issue(&w.admin(), &second_team).await;
    w.pass().await;
    let second = w.placed_on(&second_issue).unwrap();
    assert!(shared.contains(&second));
    assert_ne!(
        first, second,
        "the second issue goes where the checkout is free"
    );
    assert_eq!(w.run(&second_issue).await["state"], "starting");
    w.test.drop().await;
}

#[test]
fn a_version_pin_accepts_itself_and_versions_under_it() {
    assert!(accepts(None, "0.1.0"));
    assert!(accepts(Some("2.1"), "2.1"));
    assert!(accepts(Some("2.1"), "2.1.4"));
    assert!(!accepts(Some("2.1"), "2.10.0"));
    assert!(!accepts(Some("2.1.4"), "2.1"));
}

#[tokio::test]
async fn worker_list_shows_each_workers_harness_versions_and_attempt_limit() {
    let Some(world) = world(Some("linux"), false).await else {
        return;
    };
    let offering = world.worker("offering", Some("linux")).await;
    let silent = world.worker("silent", Some("linux")).await;
    world.offer(&offering, &["0.9.1", "0.10.0"], Some(3)).await;

    let listed = world.call(&world.admin(), "worker.list", json!({})).await["items"].clone();
    let find = |id: WorkerId| {
        listed
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["id"] == id.to_string())
            .unwrap()
            .clone()
    };
    let offering = find(offering.id);
    assert_eq!(
        offering["harnesses"],
        json!([{ "harness": "codex", "versions": ["0.10.0", "0.9.1"] }])
    );
    assert_eq!(offering["max_attempts"], 3);
    let silent = find(silent.id);
    assert_eq!(silent["harnesses"], json!([]));
    assert_eq!(silent["max_attempts"], Value::Null);
}

/// Architecture section 7.3: the worker's view says whether it runs attempts in containers, so
/// a client can say that a login which cannot serve a container is not used there.
#[tokio::test]
async fn worker_list_says_which_workers_run_attempts_in_containers() {
    let Some(w) = world(None, false).await else {
        return;
    };
    let server = w.worker("server", None).await;
    let laptop = w.worker("laptop", None).await;
    w.sql(
        "UPDATE worker SET features = '{workspace.shared.v1,runtime.container.v1}' WHERE id = $1",
        server.id.uuid(),
    )
    .await;
    w.sql(
        "UPDATE worker SET features = '{workspace.shared.v1}' WHERE id = $1",
        laptop.id.uuid(),
    )
    .await;
    let listed = w.call(&w.admin(), "worker.list", json!({})).await["items"].clone();
    let container_runtime = |id: WorkerId| {
        listed
            .as_array()
            .unwrap()
            .iter()
            .find(|worker| worker["id"] == id.to_string())
            .unwrap()["container_runtime"]
            .clone()
    };
    assert_eq!(container_runtime(server.id), true);
    assert_eq!(container_runtime(laptop.id), false);
    w.test.drop().await;
}

#[tokio::test]
async fn us_06_3_a_shared_worker_takes_runs_only_when_it_runs_attempts_in_containers() {
    let Some(w) = world(None, false).await else {
        return;
    };
    let team = w.team(json!({})).await;
    w.api_key().await;
    let server = w.worker("server", None).await;
    w.offer(&server, &["0.9.0"], Some(4)).await;
    w.sql(
        "UPDATE worker SET features = '{}' WHERE id = $1",
        server.id.uuid(),
    )
    .await;
    let issue = w.issue(&w.admin(), &team).await;
    assert_eq!(
        w.blocked(&issue).await.as_deref(),
        Some("container_runtime_missing"),
        "a shared worker never runs an attempt on the host"
    );
    w.sql(
        "UPDATE worker SET features = '{runtime.container.v1}' WHERE id = $1",
        server.id.uuid(),
    )
    .await;
    w.pass().await;
    assert_eq!(w.placed_on(&issue), Some(server.id));

    let laptop = w.worker("laptop", None).await;
    w.offer(&laptop, &["0.9.0"], Some(4)).await;
    w.sql(
        &format!(
            "UPDATE worker SET owner_member_id = '{}', features = '{{}}' WHERE id = $1",
            member_uuid(&w.admin())
        ),
        laptop.id.uuid(),
    )
    .await;
    w.sql(
        "UPDATE worker SET status = 'offline' WHERE id = $1",
        server.id.uuid(),
    )
    .await;
    let other_team = w.team(json!({ "name": "Laptop team" })).await;
    let second = w.issue(&w.admin(), &other_team).await;
    w.pass().await;
    assert_eq!(
        w.placed_on(&second),
        Some(laptop.id),
        "a personal worker runs its owner's attempts on the host"
    );
    w.test.drop().await;
}

/// TMW-99 (D67, AGT-4; section 10.4): an oh-my-pi run on a worker without a login takes the
/// organization's key for the provider of its lead's model. Without that key it waits and names
/// the provider; a subscription's provider, such as openai-codex, takes no key, so it waits as
/// login-only even though an openai key is there.
#[tokio::test]
async fn an_oh_my_pi_run_takes_the_key_of_its_leads_provider_or_names_the_provider_it_waits_for() {
    let Some(w) = world(None, false).await else {
        return;
    };
    let server = w.worker("server", None).await;
    w.offer_harness(&server, Harness::OhMyPi, &["14.2.0"], Some(8))
        .await;
    for provider in ["anthropic", "openai"] {
        w.call(
            &w.admin(),
            "organization_key.set",
            json!({ "harness": "oh_my_pi", "provider": provider, "api_key": FAKE_KEY }),
        )
        .await;
    }
    let cases = [
        ("openai/gpt-6-luna", None),
        ("anthropic/claude-haiku-5-5", None),
        (
            "google/gemini-4-carbon",
            Some(("provider_key_missing", "google")),
        ),
        (
            "openai-codex/gpt-6-luna",
            Some(("provider_login_only", "openai-codex")),
        ),
    ];
    for (n, (model, waits)) in cases.into_iter().enumerate() {
        let team = w
            .team(
                json!({ "name": format!("Pi team {n}"), "harness": "oh_my_pi",
                "lead": { "name": "Lead", "model": model } }),
            )
            .await;
        let issue = w.issue(&w.admin(), &team).await;
        let blocked = w.blocked(&issue).await;
        match waits {
            None => {
                assert_eq!(blocked, None, "{model}");
                assert_eq!(w.placed_on(&issue), Some(server.id), "{model}");
            }
            Some((reason, provider)) => {
                assert_eq!(blocked.as_deref(), Some(reason), "{model}");
                assert_eq!(w.placed_on(&issue), None, "{model}");
                assert_eq!(w.run(&issue).await["blocked_provider"], provider, "{model}");
            }
        }
    }
    w.test.drop().await;
}

/// TMW-97 (D28 with D67; section 10.4): a worker's oh-my-pi holds a login per provider and
/// Gremlet uses the chosen one. A team whose models are all of that provider runs on it; a team
/// that names a model of another provider waits with login_provider_mismatch and a notice that
/// names both providers, unless the organization's key for its lead's model serves it instead.
/// Nothing switches the chosen login: a person chooses another, and the run starts.
#[tokio::test]
async fn an_oh_my_pi_team_of_another_provider_than_the_chosen_login_waits_or_takes_the_key() {
    let Some(w) = world(None, false).await else {
        return;
    };
    let server = w.worker("server", None).await;
    w.offer_harness(&server, Harness::OhMyPi, &["19.2.1"], Some(8))
        .await;
    w.sql(
        &format!(
            "UPDATE worker SET owner_member_id = '{}', features = '{{}}' WHERE id = $1",
            member_uuid(&w.admin())
        ),
        server.id.uuid(),
    )
    .await;
    let mut logins = Vec::new();
    for provider in ["openai-codex", "xai-oauth"] {
        logins.push(
            w.call(
                &w.admin(),
                "worker_login.acknowledge",
                json!({ "worker_id": server.id, "harness": "oh_my_pi", "provider": provider,
                    "notice_version": 1, "confirmation": provider }),
            )
            .await,
        );
    }
    assert_eq!(
        (&logins[0]["chosen"], &logins[1]["chosen"]),
        (&json!(true), &json!(false))
    );
    w.signed_in(&server, &logins.iter().collect::<Vec<_>>())
        .await;

    let codex = w
        .team(json!({ "name": "Codex team", "harness": "oh_my_pi",
            "lead": { "name": "Lead", "model": "openai-codex/gpt-6.1-terra" } }))
        .await;
    let issue = w.issue(&w.admin(), &codex).await;
    assert_eq!(w.blocked(&issue).await, None);
    assert_eq!(
        w.placed_on(&issue),
        Some(server.id),
        "the chosen login's provider"
    );

    let grok = w
        .team(json!({ "name": "Grok team", "harness": "oh_my_pi",
            "lead": { "name": "Lead", "model": "xai-oauth/grok-4.7" } }))
        .await;
    let waiting = w.issue(&w.admin(), &grok).await;
    assert_eq!(
        w.blocked(&waiting).await.as_deref(),
        Some("login_provider_mismatch"),
        "the worker has an xai-oauth login, but it is not the chosen one"
    );
    assert_eq!(w.placed_on(&waiting), None);
    let notices = w.notices(&waiting, "login_provider_mismatch").await;
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert_eq!(
        notices[0]["text"],
        "This team's model uses xai-oauth; this worker's oh-my-pi login is openai-codex. \
         Choose xai-oauth as the worker's login, or change the team's models."
    );
    // Two reads of the same state, one story: the page's cause is the reason the scheduler
    // blocked the run with, and the action it names is the one that clears it.
    let line = &w
        .call(&w.admin(), "issue.get", json!({ "issue": waiting }))
        .await["cannot_run"];
    assert_eq!(line["cause"], "login_provider_mismatch");
    assert_eq!(line["detail"], "login_provider_mismatch");
    assert_eq!(line["action"], "worker_login.choose");
    assert!(
        line["text"]
            .as_str()
            .unwrap_or_default()
            .contains("Choose a login of that provider, or change the team's models."),
        "{line}"
    );
    w.pass().await;
    assert_eq!(
        w.notices(&waiting, "login_provider_mismatch").await.len(),
        1,
        "the notice is given once while the run waits"
    );

    let claude = w
        .team(json!({ "name": "Claude team", "harness": "oh_my_pi",
            "lead": { "name": "Lead", "model": "anthropic/claude-haiku-5-5" } }))
        .await;
    let keyed = w.issue(&w.admin(), &claude).await;
    assert_eq!(
        w.blocked(&keyed).await.as_deref(),
        Some("login_provider_mismatch")
    );
    w.call(
        &w.admin(),
        "organization_key.set",
        json!({ "harness": "oh_my_pi", "provider": "anthropic", "api_key": FAKE_KEY }),
    )
    .await;
    w.pass().await;
    assert_eq!(
        w.placed_on(&keyed),
        Some(server.id),
        "the organization's anthropic key serves the run the chosen login cannot"
    );
    assert_eq!(
        w.blocked(&waiting).await.as_deref(),
        Some("login_provider_mismatch"),
        "no key serves xai-oauth, and the chosen login stays as it is"
    );

    w.call(
        &w.admin(),
        "worker_login.choose",
        json!({ "worker_id": server.id, "harness": "oh_my_pi", "provider": "xai-oauth" }),
    )
    .await;
    w.pass().await;
    assert_eq!(
        w.placed_on(&waiting),
        Some(server.id),
        "a person chose the xai-oauth login"
    );
    w.test.drop().await;
}

/// US-13.5, architecture section 10.4: the team's credential read answers with the decision the
/// team's next run would meet, in each of its states, and never with a secret. A login at its
/// limit stays the credential named even when a key is present, because the run waits for that
/// login and the key never takes over from it.
#[tokio::test]
async fn us_13_5_the_team_credential_read_names_what_the_next_run_would_pay_with() {
    let Some(w) = world(None, false).await else {
        return;
    };
    let alone = w.team(json!({})).await;
    let empty = w.credential_of(&alone).await;
    assert_eq!(empty["credential"], Value::Null);
    assert_eq!(empty["blocked"], "no_worker");
    assert_eq!(empty["harness"], "codex");
    assert_eq!(empty["worker"], Value::Null);

    let signed_in = w.worker("signed-in", None).await;
    let keyed = w.worker("keyed", None).await;
    let bare = w.worker("bare", None).await;
    for worker in [&signed_in, &keyed, &bare] {
        w.offer(worker, &["0.9.0"], Some(4)).await;
    }
    let team = w
        .team(json!({ "name": "Signed in", "target_worker_id": signed_in.id }))
        .await;
    let on_keyed = w
        .team(json!({ "name": "Keyed", "target_worker_id": keyed.id }))
        .await;
    let on_bare = w
        .team(json!({ "name": "Bare", "target_worker_id": bare.id }))
        .await;

    let login = w.login(&w.admin(), &signed_in).await;
    let missing = w.credential_of(&on_keyed).await;
    assert_eq!(missing["blocked"], "account_missing");
    assert_eq!(missing["credential"], Value::Null);
    assert_eq!(
        missing["worker"],
        Value::Null,
        "a run with no credential is blocked before a worker is chosen"
    );

    w.signed_in(&signed_in, &[&login]).await;
    let usable = w.credential_of(&team).await;
    assert_eq!(usable["blocked"], Value::Null);
    assert_eq!(usable["limited_until"], Value::Null);
    assert_eq!(
        usable["worker"],
        json!({ "id": signed_in.id, "name": Value::Null })
    );
    assert_eq!(usable["credential"]["kind"], "login");
    assert_eq!(usable["credential"]["account_id"], login["id"]);
    assert_eq!(usable["credential"]["provider"], login["provider"]);
    assert_eq!(usable["credential"]["key_id"], Value::Null);

    let key = w.api_key().await;
    let by_key = w.credential_of(&on_keyed).await;
    assert_eq!(by_key["blocked"], Value::Null);
    assert_eq!(by_key["credential"]["kind"], "organization_key");
    assert_eq!(by_key["credential"]["key_id"], key["id"]);
    assert_eq!(by_key["credential"]["account_id"], Value::Null);
    let on_the_bare_worker = w.credential_of(&on_bare).await;
    assert_eq!(
        on_the_bare_worker["credential"]["kind"], "organization_key",
        "the key is the organization's, so every worker of the harness pays with it"
    );

    let until = w.limit(&login, time::Duration::seconds(600)).await;
    let limited = w.credential_of(&team).await;
    assert_eq!(limited["blocked"], "account_limited");
    assert_eq!(limited["worker"]["id"], signed_in.id.to_string());
    assert_eq!(
        limited["credential"]["kind"], "login",
        "the key never takes over from a limited login on the same worker"
    );
    assert_eq!(limited["credential"]["account_id"], login["id"]);
    assert_eq!(at(&limited["limited_until"]), until);
    assert_eq!(
        w.credential_of(&on_keyed).await["credential"]["kind"],
        "organization_key"
    );
    w.test.drop().await;
}

/// US-13.5 with D67: a worker that runs attempts in containers cannot serve an oh-my-pi login,
/// so without a key the team's read says the credential is missing for that reason and names
/// nothing as usable.
#[tokio::test]
async fn us_13_5_a_login_that_cannot_serve_a_container_run_is_not_the_credential() {
    let Some(w) = world(None, false).await else {
        return;
    };
    let server = w.worker("server", None).await;
    w.offer_harness(&server, Harness::OhMyPi, &["19.2.1"], Some(8))
        .await;
    w.sql(
        "UPDATE worker SET features = '{workspace.shared.v1,runtime.container.v1}' WHERE id = $1",
        server.id.uuid(),
    )
    .await;
    let login = w
        .call(
            &w.admin(),
            "worker_login.acknowledge",
            json!({ "worker_id": server.id, "harness": "oh_my_pi", "provider": "openai",
                "notice_version": 1, "confirmation": "openai" }),
        )
        .await;
    w.signed_in(&server, &[&login]).await;
    let team = w
        .team(json!({ "name": "Container", "harness": "oh_my_pi" }))
        .await;

    let unsupported = w.credential_of(&team).await;
    assert_eq!(unsupported["blocked"], "container_login_unsupported");
    assert_eq!(unsupported["credential"], Value::Null);

    let key = w
        .call(
            &w.admin(),
            "organization_key.set",
            json!({ "harness": "oh_my_pi", "provider": "openai", "api_key": FAKE_KEY }),
        )
        .await;
    let by_key = w.credential_of(&team).await;
    assert_eq!(by_key["blocked"], Value::Null);
    assert_eq!(by_key["credential"]["kind"], "organization_key");
    assert_eq!(by_key["credential"]["key_id"], key["id"]);
    w.test.drop().await;
}

/// Every new operation gets its cross-tenant test: another organization reads no team it does
/// not own, and cannot tell it apart from a team that does not exist.
#[tokio::test]
async fn team_credential_reads_only_the_callers_own_teams() {
    let Some(w) = world(None, false).await else {
        return;
    };
    let team = w.team(json!({})).await;
    let other = w.test.organization("other", "OTH").await;
    let refused = w
        .test
        .platform
        .call(
            other.principal.clone(),
            Via::Api,
            "team.credential",
            json!({ "team_id": team }),
        )
        .await
        .expect_err("another organization's team is not readable");
    assert_eq!(refused.code, gremlet_core::ErrorCode::NotFound);
    w.test.drop().await;
}

/// AGT-17 with D29: a shared worker's login serves the runs of every member whose teams run
/// there, and a run's responsible member moves only by an explicit handover — another member
/// commenting on the issue moves nothing.
#[tokio::test]
async fn agt_17_a_shared_login_serves_every_members_runs_and_responsibility_moves_explicitly() {
    let Some(w) = world(None, false).await else {
        return;
    };
    let a_team = w.team(json!({ "name": "A's team" })).await;
    let b_team = w.team(json!({ "name": "B's team" })).await;
    let a = w.admin();
    let b = w.member("b@acme.example").await;
    let shared = w.worker("shared", None).await;
    w.offer(&shared, &["0.9.0"], Some(8)).await;
    let login = w.login(&w.admin(), &shared).await;
    w.signed_in(&shared, &[&login]).await;

    let a_issue = w.issue(&a, &a_team).await;
    w.pass().await;
    assert_eq!(w.placed_on(&a_issue), Some(shared.id));
    assert_eq!(
        w.run(&a_issue).await["responsible_member_id"],
        a.member_id().to_string(),
        "A's run is charged to A"
    );

    let b_issue = w.issue(&b, &b_team).await;
    w.pass().await;
    assert_eq!(
        w.placed_on(&b_issue),
        Some(shared.id),
        "the one shared login pays for B's run as well as A's: {}",
        w.run(&b_issue).await
    );
    assert_eq!(
        w.run(&b_issue).await["responsible_member_id"],
        b.member_id().to_string(),
        "though the usage is still B's"
    );

    w.call(
        &b,
        "comment.add",
        json!({ "issue": a_issue, "body": "B has an opinion" }),
    )
    .await;
    assert_eq!(
        w.call(&a, "issue.get", json!({ "issue": a_issue })).await["responsible_member_id"],
        a.member_id().to_string(),
        "a comment by another member moves no responsibility"
    );

    let handed = w
        .call(
            &a,
            "issue.update",
            json!({ "issue": a_issue, "responsible_member_id": b.member_id() }),
        )
        .await;
    assert_eq!(
        handed["responsible_member_id"],
        b.member_id().to_string(),
        "an explicit handover moves it"
    );
    w.test.drop().await;
}

/// AGT-10 (D31): a rate-limited organization key is recorded where the attempt ends, posts the
/// notice a person reads, and the next run waits for the reset instead of charging the same key;
/// when the limit lifts, the issue starts again by itself.
#[tokio::test]
async fn agt_10_a_rate_limited_organization_key_waits_notifies_and_recovers() {
    let Some(w) = world(None, false).await else {
        return;
    };
    w.api_key().await;
    let team = w.team(json!({})).await;
    let worker = w.worker("shared", None).await;
    w.offer(&worker, &["0.9.0"], Some(4)).await;

    let issue = w.issue(&w.admin(), &team).await;
    w.dispatch().await;
    assert_eq!(
        w.attempt(&issue).await.map(|attempt| attempt.2),
        Some(worker.id.uuid())
    );
    let span = w.end_key_at_limit(&worker, &issue).await;
    assert!(
        span > time::Duration::seconds(25) && span < time::Duration::seconds(35),
        "the first backoff is 30 seconds: {span}"
    );

    let runs = w.runs(&issue).await;
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_eq!(runs[0]["state"], "ended", "the team is not held: {runs:?}");
    assert_eq!(runs[0]["outcome"], "waiting");
    let notices = w.notices(&issue, "account_limited").await;
    assert_eq!(notices.len(), 1, "{notices:?}");
    let text = notices[0]["text"].as_str().expect("text");
    assert!(
        text.starts_with("The organization's codex key reached its limit"),
        "{text}"
    );
    // The timer's lift is stored to the microsecond and the notice's copy keeps the
    // nanoseconds it was written with, so the two agree within a second rather than exactly.
    let lifts = at(&notices[0]["limited_until"]);
    let timers = w.timers(&issue).await;
    assert_eq!(timers.len(), 1, "the issue waits for the lift: {timers:?}");
    assert!(
        (timers[0] - lifts).abs() < time::Duration::seconds(1),
        "the timer is the lift the notice names: {} against {lifts}",
        timers[0]
    );

    w.dispatch().await;
    assert_eq!(
        w.runs(&issue).await.len(),
        1,
        "no run charges a key inside its limit window"
    );

    w.sql(
        "UPDATE organization_harness_key SET limited_until = now() - interval '1 second' \
         WHERE harness = 'codex'",
        Uuid::nil(),
    )
    .await;
    w.fire_timers(&issue).await;
    w.dispatch().await;
    let runs = w.runs(&issue).await;
    assert_eq!(
        runs.len(),
        2,
        "the issue starts again once the key's limit lifts: {runs:?}"
    );
    assert_eq!(
        w.attempt(&issue).await.map(|attempt| attempt.2),
        Some(worker.id.uuid())
    );
    w.test.drop().await;
}
