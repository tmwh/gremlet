//! The guards on wakes and retries, and the one answer to whether a team can run (US-25 and
//! US-12; architecture section 5.9, RUN-16 and ISS-15): a team that wakes itself without
//! progress is held, the run caps keep a loop from starting runs while a person's own message
//! always gets through, a failed start is retried with backoff up to the attempt limit, and an
//! assignment says at once why its team cannot start it.

#![allow(clippy::unwrap_used)]

use std::time::SystemTime;

use gremlet_core::ErrorCode;
use gremlet_core::id::{CheckpointId, IssueId, MemberId, RunId, UserId, WorkerId};
use gremlet_core::model::{Harness, Role, Via, WaitKind};
use gremlet_core::principal::Principal;
use gremlet_core::worker::{Capabilities, HarnessInstallation, WorkerCredential, WorkerStore};
use gremlet_ops::credentials::{Audience, Caller, Grant, required_scope};
use gremlet_ops::isolation::Step;
use gremlet_ops::orchestration::WaitSpec;
use gremlet_ops::runs::{EndReport, ReportedPhase, StatusReport};
use gremlet_ops::scheduler::Scheduler;
use gremlet_ops::testing::{TestOrganization, TestPlatform};
use gremlet_ops::{Platform, Retention};
use serde_json::{Value, json};
use time::OffsetDateTime;
use uuid::Uuid;

const FAKE_KEY: &str = "[redacted]";
const POOL: &str = "linux";

struct World {
    test: TestPlatform,
    org: TestOrganization,
    project: String,
}

async fn world() -> Option<World> {
    let test = TestPlatform::new().await?;
    let org = test.organization("acme", "ACME").await;
    let project = test
        .platform
        .call(
            org.principal.clone(),
            Via::Api,
            "project.create",
            json!({ "name": "Core", "key": "CORE", "default_pool": POOL,
                "repository": { "provider": "git", "remote_url": "https://example.test/acme/core.git",
                    "default_branch": "main" } }),
        )
        .await
        .unwrap();
    let w = World {
        project: project["id"].as_str().unwrap().to_owned(),
        test,
        org,
    };
    w.call(
        "organization_key.set",
        json!({ "harness": "codex", "api_key": FAKE_KEY }),
    )
    .await;
    Some(w)
}

impl World {
    fn platform(&self) -> &Platform {
        &self.test.platform
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        self.call_as(self.org.principal.clone(), name, input).await
    }

    async fn call_as(&self, principal: Principal, name: &str, input: Value) -> Value {
        self.platform()
            .call(principal, Via::Api, name, input)
            .await
            .unwrap_or_else(|error| panic!("{name}: {error}"))
    }

    /// The owner as a plain member: the same person without the owner's rights.
    fn member(&self) -> Principal {
        let Principal::Member {
            org_id,
            member_id,
            user_id,
            ..
        } = self.org.principal.clone()
        else {
            unreachable!()
        };
        Principal::Member {
            org_id,
            member_id,
            user_id,
            role: Role::Member,
        }
    }

    /// Another member of the organization, with a member's rights.
    async fn colleague(&self, name: &str) -> Principal {
        let (user_id, member_id) = (UserId::new(), MemberId::new());
        let system = self.test.database().system();
        system
            .create_user(user_id.uuid(), &format!("{name}@example.com"), name, None)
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

    async fn team(&self, name: &str) -> String {
        self.call(
            "team.create",
            json!({ "project_id": self.project, "name": name, "harness": "codex",
                "repo_access": "write", "lead": { "name": "Lead" } }),
        )
        .await["id"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    async fn issue(&self, team: &str) -> Value {
        self.call(
            "issue.create",
            json!({ "title": "Do the thing", "assignee_team_id": team, "project_id": self.project }),
        )
        .await
    }

    async fn worker(&self, name: &str) -> WorkerId {
        let (id, connection) = self
            .test
            .enrolled_worker(self.org.id, name, Some(POOL))
            .await;
        let credential = self.credential(id).await;
        self.test
            .database()
            .set_capabilities(
                &credential,
                connection,
                Capabilities {
                    harnesses: vec![HarnessInstallation {
                        harness: Harness::Codex,
                        version: "0.9.0".to_owned(),
                    }],
                    max_attempts: Some(8),
                },
                SystemTime::now(),
            )
            .await
            .unwrap();
        id
    }

    async fn credential(&self, worker: WorkerId) -> WorkerCredential {
        self.test
            .database()
            .credential(worker)
            .await
            .unwrap()
            .unwrap()
    }

    async fn pass(&self) {
        self.platform()
            .orchestrate(self.org.id, &Scheduler, self.platform().runs())
            .await
            .unwrap();
    }

    async fn runs_of(&self, issue: &str) -> Vec<Value> {
        self.call("run.list", json!({ "issue": issue })).await["items"]
            .as_array()
            .unwrap()
            .clone()
    }

    /// The issue's run that has not ended.
    async fn active(&self, issue: &str) -> Option<Value> {
        self.runs_of(issue)
            .await
            .into_iter()
            .find(|run| run["state"] != "ended")
    }

    async fn run(&self, run: RunId) -> Value {
        self.call("run.get", json!({ "run_id": run })).await
    }

    async fn status(&self, worker: WorkerId, run: RunId, attempt: u32, end: Option<EndReport>) {
        let credential = self.credential(worker).await;
        self.platform()
            .worker_status(
                &credential,
                &StatusReport {
                    run_id: run.to_string(),
                    attempt,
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

    /// One run the team wakes itself for: it starts, sets a timer that is already due, and
    /// ends having changed nothing. The next pass wakes the issue again.
    async fn idle_run(&self, worker: WorkerId, issue: &str) -> RunId {
        self.pass().await;
        let run = self.active(issue).await.expect("a run started");
        let id: RunId = run["id"].as_str().unwrap().parse().unwrap();
        let attempt = u32::try_from(run["attempt"].as_u64().unwrap()).unwrap();
        self.status(worker, id, attempt, None).await;
        self.platform()
            .add_wait(
                self.org.id,
                WaitSpec {
                    issue_id: issue.parse::<IssueId>().unwrap(),
                    kind: WaitKind::Timer,
                    created_by_run_id: Some(id),
                    waited_issue_id: None,
                    reference: None,
                    note: None,
                    due_at: Some(OffsetDateTime::now_utc()),
                    max_age: None,
                },
            )
            .await
            .unwrap();
        self.end(worker, id, attempt, "completed", false).await;
        id
    }

    async fn end(&self, worker: WorkerId, run: RunId, attempt: u32, reason: &str, retryable: bool) {
        let end = EndReport {
            reason: reason.to_owned(),
            retryable,
            ..EndReport::default()
        };
        self.status(worker, run, attempt, Some(end)).await;
    }

    async fn holds(&self, issue: &str) -> Vec<Value> {
        self.call(
            "hold.list",
            json!({ "issue": issue, "include_released": true }),
        )
        .await["items"]
            .as_array()
            .unwrap()
            .clone()
    }

    /// The owner's cards about the orchestrator holding an issue, oldest first.
    async fn hold_cards(&self) -> Vec<Value> {
        self.cards("hold").await
    }

    /// The owner's cards of this kind, oldest first.
    async fn cards(&self, kind: &str) -> Vec<Value> {
        let mut cards: Vec<Value> = self.call("notification.list", json!({})).await["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|card| card["kind"] == kind)
            .cloned()
            .collect();
        cards.reverse();
        cards
    }

    async fn notices(&self, issue: &str, code: &str) -> i64 {
        sqlx::query_scalar(
            "SELECT count(*) FROM transcript_event
             WHERE issue_id = $1 AND kind = 'notice' AND payload ->> 'code' = $2",
        )
        .bind(issue.parse::<IssueId>().unwrap().uuid())
        .bind(code)
        .fetch_one(self.test.database().pool())
        .await
        .unwrap()
    }

    async fn sql(&self, sql: &str, id: Uuid) {
        sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()))
            .bind(id)
            .execute(self.test.database().pool())
            .await
            .unwrap();
    }
}

impl World {
    /// The checkpoints `worker` was told to restore, oldest first.
    async fn restores(&self, worker: WorkerId) -> Vec<String> {
        sqlx::query_scalar(
            "SELECT payload->>'checkpoint_id' FROM worker_command
            WHERE worker_id = $1 AND payload->>'kind' = 'restore_workspace' ORDER BY created_at",
        )
        .bind(worker.uuid())
        .fetch_all(self.test.database().pool())
        .await
        .unwrap()
    }

    /// How many leftover checkpoints the issue offers.
    async fn leftovers(&self, issue: &str) -> usize {
        self.call("issue.session", json!({ "issue": issue })).await["leftovers"]
            .as_array()
            .unwrap()
            .len()
    }
}

fn id(value: &Value) -> String {
    value["id"].as_str().unwrap().to_owned()
}

/// US-25.1: a team that wakes itself without progress is held after five runs, with one notice
/// on the issue and the hold as its status line. Releasing the hold starts the count again, and
/// a release with a higher count is kept to. A run a person woke is not counted.
#[tokio::test]
async fn us_25_1_a_team_that_wakes_itself_without_progress_is_held_after_five_runs() {
    let Some(w) = world().await else {
        return;
    };
    let team = w.team("Builders").await;
    let worker = w.worker("builder").await;
    let issue = id(&w.issue(&team).await);

    for _ in 0..6 {
        w.idle_run(worker, &issue).await;
    }
    w.pass().await;
    assert!(
        w.active(&issue).await.is_none(),
        "the sixth wake starts nothing"
    );
    assert_eq!(
        w.runs_of(&issue).await.len(),
        6,
        "the assignment's run and five wakes"
    );
    let holds = w.holds(&issue).await;
    assert_eq!(holds.len(), 1);
    assert_eq!(holds[0]["reason"], "no_progress");
    assert!(
        holds[0]["set_by_member_id"].is_null(),
        "the platform placed it"
    );
    assert_eq!(w.notices(&issue, "no_progress").await, 1, "one card");
    let cards = w.hold_cards().await;
    assert_eq!(cards.len(), 1, "one card in the responsible member's inbox");
    assert_eq!(cards[0]["issue"]["id"], issue.as_str());
    assert_eq!(cards[0]["action_required"], true);
    assert_eq!(cards[0]["excerpt"], "5 runs in a row changed nothing.");
    assert_eq!(cards[0]["resolved_at"], Value::Null);
    let line = &w.call("issue.get", json!({ "issue": issue })).await["cannot_run"];
    assert_eq!(line["cause"], "scope_held");
    assert_eq!(line["scope"], "issue");
    assert_eq!(line["hold_reason"], "no_progress");
    assert_eq!(line["action"], "hold.release");
    assert_eq!(line["may_act"], true);
    assert_eq!(
        w.run(
            w.runs_of(&issue).await[0]["id"]
                .as_str()
                .unwrap()
                .parse()
                .unwrap()
        )
        .await["made_progress"],
        false
    );

    w.call(
        "hold.release",
        json!({ "hold_id": holds[0]["id"], "no_progress_runs": 2 }),
    )
    .await;
    assert_ne!(
        w.hold_cards().await[0]["resolved_at"],
        Value::Null,
        "releasing the hold settles its card"
    );
    for _ in 0..3 {
        w.idle_run(worker, &issue).await;
    }
    w.pass().await;
    assert!(
        w.active(&issue).await.is_none(),
        "held again after two more"
    );
    assert_eq!(w.runs_of(&issue).await.len(), 9);
    let active: Vec<Value> = w
        .holds(&issue)
        .await
        .into_iter()
        .filter(|hold| hold["released_at"].is_null())
        .collect();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0]["reason"], "no_progress");
    let cards = w.hold_cards().await;
    assert_eq!(cards.len(), 2, "the new hold raises a new card");
    assert_eq!(cards[1]["resolved_at"], Value::Null);
}

/// US-25.1: a run that wrote a comment made progress, and resets the count.
#[tokio::test]
async fn us_25_1_a_run_that_changes_something_made_progress() {
    let Some(w) = world().await else {
        return;
    };
    let team = w.team("Builders").await;
    let worker = w.worker("builder").await;
    let issue = id(&w.issue(&team).await);
    w.pass().await;
    let run = w.active(&issue).await.unwrap();
    let run_id: RunId = run["id"].as_str().unwrap().parse().unwrap();
    w.status(worker, run_id, 1, None).await;
    w.sql(
        "INSERT INTO tool_write (org_id, run_id, call_id, team_id, operation)
         SELECT org_id, id, 'call-1', team_id, 'comment.add' FROM run WHERE id = $1",
        run_id.uuid(),
    )
    .await;
    w.end(worker, run_id, 1, "completed", false).await;
    assert_eq!(w.run(run_id).await["made_progress"], true);
}

/// US-25.1: the run caps hold an issue and a team that wake themselves, and say when the window
/// allows the next start; a person's own message is never held by them.
#[tokio::test]
async fn us_25_1_the_run_caps_hold_per_issue_and_per_team_but_never_a_persons_message() {
    let Some(w) = world().await else {
        return;
    };
    let guards = w
        .call(
            "organization_settings.update",
            json!({ "guards": { "issue_runs_per_hour": 2 } }),
        )
        .await["guards"]
        .clone();
    assert_eq!(guards["issue_runs_per_hour"], 2);
    assert_eq!(
        guards["team_runs_per_hour"], 60,
        "the defaults hold for the rest"
    );
    let team = w.team("Builders").await;
    w.call(
        "team.update",
        json!({ "team_id": team, "settings": { "guards": { "team_runs_per_hour": 3 } } }),
    )
    .await;
    let worker = w.worker("builder").await;
    let issue = id(&w.issue(&team).await);

    w.idle_run(worker, &issue).await;
    w.idle_run(worker, &issue).await;
    w.pass().await;
    assert!(w.active(&issue).await.is_none(), "the issue is at its cap");
    let line = &w.call("issue.get", json!({ "issue": issue })).await["cannot_run"];
    assert_eq!(line["cause"], "capped");
    assert!(
        line["until"].is_string(),
        "it says when the window allows a start"
    );
    assert!(line["action"].is_null(), "time clears it");

    w.call(
        "comment.add",
        json!({ "issue": issue, "body": "Please look at the failing test." }),
    )
    .await;
    w.pass().await;
    let run = w
        .active(&issue)
        .await
        .expect("a person's message is never held by a cap");
    let run_id: RunId = run["id"].as_str().unwrap().parse().unwrap();
    w.status(worker, run_id, 1, None).await;
    w.end(worker, run_id, 1, "completed", false).await;

    let other = id(&w.issue(&team).await);
    w.sql(
        "DELETE FROM trigger WHERE issue_id = $1 AND consumed_by_run_id IS NULL",
        other.parse::<IssueId>().unwrap().uuid(),
    )
    .await;
    w.platform()
        .add_wait(
            w.org.id,
            WaitSpec {
                issue_id: other.parse().unwrap(),
                kind: WaitKind::Timer,
                created_by_run_id: None,
                waited_issue_id: None,
                reference: None,
                note: None,
                due_at: Some(OffsetDateTime::now_utc()),
                max_age: None,
            },
        )
        .await
        .unwrap();
    w.pass().await;
    assert!(
        w.runs_of(&other).await.is_empty(),
        "the team started three runs this hour, its own cap"
    );
    assert_eq!(
        w.call("issue.get", json!({ "issue": other })).await["cannot_run"]["cause"],
        "capped"
    );
}

/// US-25.2: a failed start is retried after a doubling backoff up to the attempt limit, and then
/// the run ends failed.
#[tokio::test]
async fn us_25_2_a_failed_start_is_retried_with_backoff_then_the_run_ends_failed() {
    let Some(w) = world().await else {
        return;
    };
    w.call(
        "organization_settings.update",
        json!({ "guards": { "attempt_limit": 3, "retry_initial_seconds": 30 } }),
    )
    .await;
    let team = w.team("Builders").await;
    let worker = w.worker("builder").await;
    let issue = id(&w.issue(&team).await);
    w.pass().await;
    let run_id: RunId = w.active(&issue).await.unwrap()["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();

    w.end(worker, run_id, 1, "harness_error", false).await;
    let run = w.run(run_id).await;
    assert_eq!(run["state"], "queued", "a failed start is tried again");
    assert_eq!(run["blocked_reason"], "backoff");
    assert_eq!(run["failed_attempts"], 1);
    let wait = |run: &Value| {
        let at = OffsetDateTime::parse(
            run["not_before"].as_str().unwrap(),
            &time::format_description::well_known::Rfc3339,
        )
        .unwrap();
        (at - OffsetDateTime::now_utc()).whole_seconds()
    };
    assert!(
        (25..=30).contains(&wait(&run)),
        "the first wait is 30 seconds"
    );
    w.pass().await;
    assert_eq!(
        w.run(run_id).await["attempt"],
        1,
        "nothing starts before the backoff"
    );

    w.sql(
        "UPDATE run SET not_before = now() - interval '1 second' WHERE id = $1",
        run_id.uuid(),
    )
    .await;
    w.pass().await;
    assert_eq!(w.run(run_id).await["attempt"], 2);
    w.status(worker, run_id, 2, None).await;
    w.end(worker, run_id, 2, "harness_error", true).await;
    let run = w.run(run_id).await;
    assert_eq!(run["state"], "queued", "a transient error is tried again");
    assert!((55..=60).contains(&wait(&run)), "the wait doubles");

    w.sql(
        "UPDATE run SET not_before = now() - interval '1 second' WHERE id = $1",
        run_id.uuid(),
    )
    .await;
    w.pass().await;
    w.end(worker, run_id, 3, "harness_error", false).await;
    let run = w.run(run_id).await;
    assert_eq!(run["state"], "ended", "the attempt limit is reached");
    assert_eq!(run["outcome"], "failed");
    assert!(
        run["outcome_detail"]
            .as_str()
            .unwrap()
            .contains("failed 3 attempts")
    );
    assert_eq!(w.notices(&issue, "attempt_failed").await, 2);
}

/// ISS-15: the assignment says at once why its team cannot start the issue, with the action
/// that clears it for whoever may take it; the issue shows the same until the cause clears.
#[tokio::test]
async fn us_12_the_assignment_says_why_the_team_cannot_start() {
    let Some(w) = world().await else {
        return;
    };
    let team = w.team("Builders").await;
    let issue = w.issue(&team).await;
    let line = &issue["cannot_run"];
    assert_eq!(
        line["cause"], "no_worker",
        "no worker offers the team's harness"
    );
    assert_eq!(line["action"], "worker_pairing.confirm");

    let worker = w.worker("builder").await;
    let first = id(&issue);
    assert!(
        w.call("issue.get", json!({ "issue": first })).await["cannot_run"].is_null(),
        "the cause cleared"
    );
    w.pass().await;
    let run_id: RunId = w.active(&first).await.unwrap()["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    w.status(worker, run_id, 1, None).await;
    let second = w.issue(&team).await;
    assert_eq!(second["cannot_run"]["cause"], "busy");
    assert_eq!(second["cannot_run"]["queue_position"], 1);

    let hold = w
        .call(
            "hold.place",
            json!({ "organization": true, "note": "Freeze." }),
        )
        .await;
    let other = w.team("Writers").await;
    let assigned = w
        .call_as(
            w.member(),
            "issue.assign",
            json!({ "issue": id(&second), "team_id": other }),
        )
        .await;
    let line = &assigned["cannot_run"];
    assert_eq!(line["cause"], "scope_held");
    assert_eq!(line["scope"], "organization");
    assert_eq!(line["hold_id"], hold["id"]);
    assert_eq!(line["action"], "hold.release");
    assert_eq!(
        line["may_act"], false,
        "a member does not lift the global stop"
    );
    assert_eq!(line["actors"], "owners and admins");
    let owner = w.call("issue.get", json!({ "issue": id(&second) })).await;
    assert_eq!(owner["cannot_run"]["may_act"], true);
}

/// ISS-15, US-12.4: the cause matrix as one answer. Each reason a run cannot start arrives as the
/// same statement — the cause, plain words, what clears it and who may — so a person reading the
/// issue learns the same thing wherever the issue is shown.
#[tokio::test]
async fn us_12_4_each_cause_of_a_run_that_cannot_start_is_one_statement() {
    let Some(w) = world().await else {
        return;
    };
    let team_with = |name: &'static str, fields: Value| {
        let w = &w;
        async move {
            let mut input = json!({ "project_id": w.project, "name": name, "harness": "codex",
                "repo_access": "write", "lead": { "name": "Lead" } });
            for (key, value) in fields.as_object().expect("fields") {
                input[key] = value.clone();
            }
            w.call("team.create", input).await["id"]
                .as_str()
                .unwrap()
                .to_owned()
        }
    };

    // No credential: a worker offers claude_code, the organization's key pays for codex only,
    // and no worker is signed in to claude_code.
    let (claude, connection) = w.test.enrolled_worker(w.org.id, "claude", Some(POOL)).await;
    let credential = w.credential(claude).await;
    w.test
        .database()
        .set_capabilities(
            &credential,
            connection,
            Capabilities {
                harnesses: vec![HarnessInstallation {
                    harness: Harness::ClaudeCode,
                    version: "0.9.0".to_owned(),
                }],
                max_attempts: Some(8),
            },
            SystemTime::now(),
        )
        .await
        .unwrap();
    let unfunded = w
        .call(
            "team.create",
            json!({ "project_id": w.project, "name": "Unfunded", "harness": "claude_code",
                "lead": { "name": "Lead" } }),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let created = w.issue(&unfunded).await;
    let line = &created["cannot_run"];
    assert_eq!(line["cause"], "account_missing", "{line}");
    assert_eq!(line["detail"], "account_missing", "{line}");
    assert_eq!(line["action"], "organization_key.set", "{line}");
    assert_eq!(line["actors"], "owners and admins", "{line}");
    assert_eq!(line["may_act"], true, "{line}");
    assert!(
        line["text"].as_str().unwrap().contains("claude_code"),
        "{line}"
    );

    // A limited credential: a run ended because the organization's key was at its limit, so the
    // next issue of the same harness waits for the reset rather than charging the key again.
    let spender = w.worker("spender").await;
    let spending = team_with("Spending", json!({})).await;
    let spent = w.issue(&spending).await;
    w.pass().await;
    let run: RunId = w.active(&id(&spent)).await.expect("a run")["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    w.status(
        spender,
        run,
        1,
        Some(EndReport {
            reason: "limit".to_owned(),
            ..EndReport::default()
        }),
    )
    .await;
    w.pass().await;
    let waiting = team_with("Waiting", json!({})).await;
    let created = w.issue(&waiting).await;
    let line = &created["cannot_run"];
    assert_eq!(line["cause"], "account_limited", "{line}");
    assert_eq!(line["detail"], "account_limited", "{line}");
    assert!(
        line["until"].is_string(),
        "the limit says when it resets: {line}"
    );

    // No worker: nothing offers the harness the way the team needs it.
    let empty = team_with("Empty", json!({ "harness": "oh_my_pi" })).await;
    let created = w.issue(&empty).await;
    let line = &created["cannot_run"];
    assert_eq!(line["cause"], "no_worker", "{line}");
    assert_eq!(line["action"], "worker_pairing.confirm", "{line}");
    assert!(
        line["text"].as_str().unwrap().contains("oh_my_pi"),
        "{line}"
    );

    // An exhausted budget: the team's own ceiling, with the hold and the budget named.
    let budgeted = team_with("Budgeted", json!({})).await;
    let ceiling = w
        .call(
            "budget.set",
            json!({ "team_id": budgeted, "metric": "runs", "period": "total", "limit": 1 }),
        )
        .await;
    let first = w.issue(&budgeted).await;
    w.pass().await;
    let run: RunId = w.active(&id(&first)).await.expect("a run")["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    w.status(w.worker("budgeted").await, run, 1, None).await;
    w.pass().await;
    let created = w.issue(&budgeted).await;
    let line = &created["cannot_run"];
    assert_eq!(line["cause"], "budget_exhausted", "{line}");
    assert_eq!(line["budget_id"], ceiling["id"], "{line}");
    assert_eq!(line["action"], "budget.set", "{line}");
    assert_eq!(line["actors"], "owners and admins", "{line}");

    // A worker away: the team is pinned to one, and it is not connected.
    let gone = w.worker("gone").await;
    let pinned = team_with("Pinned", json!({ "target_worker_id": gone })).await;
    w.sql(
        "UPDATE worker SET status = 'offline' WHERE id = $1",
        gone.uuid(),
    )
    .await;
    let created = w.issue(&pinned).await;
    let line = &created["cannot_run"];
    assert_eq!(line["cause"], "worker_offline", "{line}");
    assert_eq!(line["detail"], "worker_offline", "{line}");
    let who = "owners and admins, and the member responsible for the team";
    assert_eq!(
        line["action"], "relocation.start",
        "moving the team clears it without waiting for the worker: {line}"
    );
    assert_eq!(line["actors"], who, "{line}");
    assert_eq!(line["may_act"], true, "{line}");
    let text = line["text"].as_str().unwrap();
    assert!(
        text.contains("pinned") && text.contains(", gone,") && text.contains("away"),
        "the statement names the worker: {line}"
    );
    let get = json!({ "issue": id(&created) });
    let seen = w.call_as(w.member(), "issue.get", get.clone()).await;
    assert_eq!(
        seen["cannot_run"]["may_act"], true,
        "the member responsible for the team moves it without an owner's rights: {seen}"
    );
    let colleague = w.colleague("ines").await;
    let seen = w.call_as(colleague, "issue.get", get).await;
    let line = &seen["cannot_run"];
    assert_eq!(line["action"], "relocation.start", "{line}");
    assert_eq!(
        line["may_act"], false,
        "another member does not move the team: {line}"
    );
    assert_eq!(line["actors"], who, "and reads who can: {line}");
}

/// US-25.4: with the worker gone, the run is marked as needing recovery once, and "end the run
/// now" ends it, frees the team and the issue, and fences the old attempt: a report the old
/// attempt sends later changes nothing.
#[tokio::test]
async fn us_25_4_with_the_worker_gone_ending_the_run_frees_the_team_and_fences_the_attempt() {
    let Some(w) = world().await else {
        return;
    };
    let team = w.team("Builders").await;
    let worker = w.worker("builder").await;
    let issue = id(&w.issue(&team).await);
    let next = id(&w.issue(&team).await);
    w.pass().await;
    let run_id: RunId = w.active(&issue).await.unwrap()["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    w.status(worker, run_id, 1, None).await;

    w.sql(
        "UPDATE run_attempt SET worker_link = 'offline',
             worker_offline_since = now() - interval '1 hour'
         WHERE run_id = $1",
        run_id.uuid(),
    )
    .await;
    w.pass().await;
    w.pass().await;
    assert!(w.run(run_id).await["needs_recovery_since"].is_string());
    let listed = w.call("issue.list", json!({})).await["items"]
        .as_array()
        .unwrap()
        .clone();
    let row = listed
        .iter()
        .find(|item| item["id"] == issue.as_str())
        .unwrap();
    assert_eq!(row["needs_recovery"], true, "issue lists show it");
    assert_eq!(w.notices(&issue, "needs_recovery").await, 1, "one card");

    // One read gives a card every surface shows: the run, its issue, and the platform's words.
    let shown = w.call("issue.get", json!({ "issue": issue })).await;
    let key = shown["key"].as_str().unwrap().to_owned();
    let title = shown["title"].as_str().unwrap().to_owned();
    let waiting = w.call("recovery.list", json!({})).await["items"]
        .as_array()
        .unwrap()
        .clone();
    let entry = waiting
        .iter()
        .find(|item| item["run_id"] == run_id.to_string())
        .unwrap_or_else(|| panic!("the run is listed: {waiting:?}"));
    assert_eq!(entry["issue_id"], issue.as_str());
    assert_eq!(entry["key"], key.as_str());
    assert_eq!(entry["state"], "running");
    assert_eq!(entry["title"], title.as_str());
    assert!(
        entry["said"].as_str().unwrap().contains("grace period"),
        "{entry}"
    );

    let forced = w
        .call_as(
            w.member(),
            "run.force_end",
            json!({ "run_id": run_id, "note": "The worker is gone." }),
        )
        .await;
    assert_eq!(forced["run"]["state"], "ended");
    assert_eq!(forced["run"]["outcome"], "stopped");
    assert_eq!(forced["run"]["outcome_detail"], "forced");
    assert_eq!(forced["run"]["attempt"], 2);
    assert!(forced["run"]["needs_recovery_since"].is_null());
    assert_eq!(forced["hold"]["reason"], "stopped");
    assert!(
        !w.call("recovery.list", json!({})).await["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["run_id"] == run_id.to_string()),
        "an ended run is no longer listed"
    );
    let phase: String =
        sqlx::query_scalar("SELECT phase FROM run_attempt WHERE run_id = $1 AND attempt = 1")
            .bind(run_id.uuid())
            .fetch_one(w.test.database().pool())
            .await
            .unwrap();
    assert_eq!(phase, "lost");

    w.pass().await;
    assert!(
        w.active(&next).await.is_some(),
        "the team is free and takes its next issue"
    );
    w.end(worker, run_id, 1, "completed", false).await;
    let after = w.run(run_id).await;
    assert_eq!(
        after["outcome_detail"], "forced",
        "the old attempt's end is fenced"
    );
    assert!(
        !w.call("issue.get", json!({ "issue": issue })).await["needs_recovery"]
            .as_bool()
            .unwrap()
    );
}

/// RUN-17 with RUN-11, for US-25.4 by token: whoever may stop a run may end it without its
/// worker. The two operations need one scope, so a token that stops a run ends it too, on a run
/// the platform has not marked as needing recovery as on one it has, and a token that may not
/// stop it is refused both with the same scope named.
#[tokio::test]
async fn us_25_4_a_token_that_may_stop_a_run_may_end_it_without_its_worker() {
    let Some(w) = world().await else {
        return;
    };
    let registry = gremlet_ops::Registry::standard();
    let scope_of = |name: &str| required_scope(&registry.definition(name).expect(name));
    assert_eq!(
        scope_of("run.force_end"),
        scope_of("run.stop"),
        "ending a run without its worker needs the scope stopping it needs"
    );

    let team = w.team("Builders").await;
    let worker = w.worker("builder").await;
    let issue = id(&w.issue(&team).await);
    w.pass().await;
    let run_id: RunId = w.active(&issue).await.unwrap()["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    w.status(worker, run_id, 1, None).await;
    assert!(
        w.run(run_id).await["needs_recovery_since"].is_null(),
        "the run is healthy: nothing marked it as needing recovery"
    );
    let token = |scopes: &[&str]| Caller {
        principal: w.org.principal.clone(),
        grant: Grant::Token {
            id: gremlet_core::id::ApiTokenId::new(),
            audiences: vec![Audience::Api],
            scopes: scopes.iter().map(|scope| (*scope).to_owned()).collect(),
            expires_at: (OffsetDateTime::now_utc() + time::Duration::days(1)).into(),
        },
    };
    let input = json!({ "run_id": run_id });

    let reads = token(&["read"]);
    for name in ["run.stop", "run.force_end"] {
        let error = w
            .platform()
            .call_as(&reads, Via::Api, name, input.clone())
            .await
            .expect_err(name);
        assert_eq!(error.code, ErrorCode::Forbidden, "{name}: {error}");
        assert!(
            error.message.contains(scope_of("run.stop")),
            "{name} names the scope a stop needs: {error}"
        );
    }

    let stops = token(&[scope_of("run.stop")]);
    w.platform()
        .call_as(&stops, Via::Api, "run.stop", input.clone())
        .await
        .expect("the token stops the run");
    assert_ne!(
        w.run(run_id).await["state"],
        "ended",
        "a stop waits for the worker, which never answers"
    );
    let forced = w
        .platform()
        .call_as(&stops, Via::Api, "run.force_end", input)
        .await
        .expect("the token that stopped the run ends it without its worker");
    assert_eq!(forced["run"]["state"], "ended", "{forced}");
    assert_eq!(forced["run"]["outcome_detail"], "forced", "{forced}");
    w.test.drop().await;
}

/// US-25.4, the offer: what the fenced attempt's worker still held when it came back is listed on
/// the issue as a leftover checkpoint, with the worker, the attempt and the time. A person
/// discards it, and the worker that stored it is told to restore the latest checkpoint, or takes
/// it as the workspace's next base, and the worker holding the workspace is told to restore it.
/// Neither is allowed while the issue has a run under way.
#[tokio::test]
async fn us_25_4_a_person_takes_or_discards_a_returning_worker_s_leftover() {
    let Some(w) = world().await else {
        return;
    };
    let team = w.team("Builders").await;
    let worker = w.worker("builder").await;
    let issue = id(&w.issue(&team).await);
    w.pass().await;
    let run_id: RunId = w.active(&issue).await.unwrap()["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    w.status(worker, run_id, 1, None).await;
    let issue_id: IssueId = issue.parse().unwrap();
    let base = w
        .test
        .checkpoint_fixture(&w.org, issue_id, worker, None)
        .await;
    let early = w
        .test
        .leftover_fixture(&w.org, issue_id, worker, (run_id, 1))
        .await;
    let decide = |name: &'static str, checkpoint: CheckpointId| {
        w.platform().call(
            w.member(),
            Via::Api,
            name,
            json!({ "issue": issue, "checkpoint": checkpoint }),
        )
    };
    let refused = decide("issue.take_leftover", early).await.unwrap_err();
    assert_eq!(
        refused.code,
        ErrorCode::Conflict,
        "not while the run is under way"
    );
    w.call_as(
        w.member(),
        "run.force_end",
        json!({ "run_id": run_id, "note": "The worker is gone." }),
    )
    .await;

    let session = w.call("issue.session", json!({ "issue": issue })).await;
    let offered = session["leftovers"].as_array().unwrap();
    assert_eq!(offered.len(), 1, "{session}");
    assert_eq!(offered[0]["id"], early.to_string());
    assert_eq!(offered[0]["worker_id"], worker.to_string());
    assert_eq!(offered[0]["run_id"], run_id.to_string());
    assert_eq!(offered[0]["attempt"], 1);
    assert!(offered[0]["created_at"].is_string());
    assert_eq!(offered[0]["superseded"], false);

    let waiting = w.call("leftover.list", json!({})).await;
    let listed: Vec<&Value> = waiting["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["issue_id"].as_str() == Some(issue.as_str()))
        .collect();
    assert_eq!(listed.len(), 1, "the issue is listed once: {waiting}");
    assert_eq!(listed[0]["count"], 1, "{waiting}");
    assert!(
        listed[0]["title"]
            .as_str()
            .is_some_and(|title| !title.is_empty())
    );

    let discarded = decide("issue.discard_leftover", early).await.unwrap();
    assert_eq!(discarded["latest_checkpoint_id"], base.to_string());
    assert_eq!(discarded["restored_on"], worker.to_string());
    assert_eq!(w.restores(worker).await, [base.to_string()]);
    assert_eq!(w.leftovers(&issue).await, 0);
    assert!(
        !w.call("leftover.list", json!({})).await["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["issue_id"].as_str() == Some(issue.as_str())),
        "a discarded leftover is no longer listed"
    );

    let late = w
        .test
        .leftover_fixture(&w.org, issue_id, worker, (run_id, 1))
        .await;
    w.test
        .checkpoint_fixture(&w.org, issue_id, worker, None)
        .await;
    let session = w.call("issue.session", json!({ "issue": issue })).await;
    assert_eq!(
        session["leftovers"][0]["superseded"], true,
        "a later checkpoint holds newer work"
    );
    let taken = decide("issue.take_leftover", late).await.unwrap();
    let latest = taken["latest_checkpoint_id"].as_str().unwrap();
    assert_ne!(
        latest,
        late.to_string(),
        "stored again as a person's checkpoint"
    );
    assert_eq!(taken["restored_on"], worker.to_string());
    assert_eq!(
        w.restores(worker).await,
        [base.to_string(), latest.to_owned()]
    );
    let (kind, run, attempt): (String, Option<Uuid>, Option<i32>) =
        sqlx::query_as("SELECT kind, run_id, attempt FROM workspace_checkpoint WHERE id = $1")
            .bind(latest.parse::<CheckpointId>().unwrap().uuid())
            .fetch_one(w.test.database().pool())
            .await
            .unwrap();
    assert_eq!(
        (kind.as_str(), run, attempt),
        ("manual", Some(run_id.uuid()), Some(1))
    );
    assert_eq!(
        w.leftovers(&issue).await,
        0,
        "it is the workspace's own now"
    );
    let gone = decide("issue.discard_leftover", late).await.unwrap_err();
    assert_eq!(gone.code, ErrorCode::NotFound);

    let pool = w.test.database().pool();
    let built_on = |leftover: CheckpointId| async move {
        sqlx::query(
            "INSERT INTO workspace_checkpoint
                (id, org_id, workspace_id, seq, kind, worker_id, run_id, attempt, base_ref,
                 tree_id, bundle_hash, chunks, size, skipped, base_id)
             SELECT gen_random_uuid(), org_id, workspace_id,
                 (SELECT max(seq) + 1 FROM workspace_checkpoint w WHERE w.workspace_id = c.workspace_id),
                 'run_end', worker_id, run_id, attempt, base_ref, tree_id, bundle_hash, chunks,
                 size, skipped, id
             FROM workspace_checkpoint c WHERE id = $1",
        )
        .bind(leftover.uuid())
        .execute(pool)
        .await
        .unwrap();
    };
    let decided = |leftover: CheckpointId| async move {
        sqlx::query_scalar::<_, bool>(
            "SELECT decided_at IS NOT NULL FROM workspace_checkpoint WHERE id = $1",
        )
        .bind(leftover.uuid())
        .fetch_optional(pool)
        .await
        .unwrap()
    };
    let to_take = w
        .test
        .leftover_fixture(&w.org, issue_id, worker, (run_id, 1))
        .await;
    built_on(to_take).await;
    let to_discard = w
        .test
        .leftover_fixture(&w.org, issue_id, worker, (run_id, 1))
        .await;
    built_on(to_discard).await;
    assert_eq!(w.leftovers(&issue).await, 2, "both are still offered");
    let taken = decide("issue.take_leftover", to_take).await.unwrap();
    assert_ne!(taken["latest_checkpoint_id"], to_take.to_string());
    decide("issue.discard_leftover", to_discard).await.unwrap();
    assert_eq!(w.leftovers(&issue).await, 0, "the offer is cleared");
    for leftover in [to_take, to_discard] {
        assert_eq!(
            decided(leftover).await,
            Some(true),
            "a checkpoint builds on it, so it stays"
        );
    }
    let undecided = w
        .test
        .leftover_fixture(&w.org, issue_id, worker, (run_id, 1))
        .await;
    w.test
        .platform
        .sessions()
        .expect("a session service")
        .apply_retention(
            w.org.id,
            time::OffsetDateTime::now_utc(),
            &Retention::default(),
        )
        .await
        .unwrap();
    assert_eq!(
        decided(early).await,
        None,
        "retention removes a decided leftover nothing builds on"
    );
    assert_eq!(
        decided(to_take).await,
        Some(true),
        "and keeps one a run builds on"
    );
    assert_eq!(decided(to_discard).await, Some(true));
    assert_eq!(
        decided(undecided).await,
        Some(false),
        "and one still offered"
    );
}

/// US-25.3 (the cause; the card follows with the notifications): a parent issue waiting on a
/// sub-issue whose team is paused shows that cause and the sub-issue it is on, and so does an
/// issue that waits on the parent in turn, in issue.get, the issue list, and the waiting team's
/// queue. Releasing the hold clears it on every issue at the next pass.
#[tokio::test]
async fn an_issue_whose_responsible_member_is_deactivated_starts_no_run_until_that_changes() {
    let Some(w) = world().await else {
        return;
    };
    let team = w.team("Builders").await;
    w.worker("builder").await;
    let bea = w.colleague("bea").await;
    let first = id(&w.issue(&team).await);
    let second = id(&w.issue(&team).await);
    for issue in [&first, &second] {
        w.call(
            "issue.update",
            json!({ "issue": issue, "responsible_member_id": bea.member_id() }),
        )
        .await;
    }
    w.call("member.deactivate", json!({ "member_id": bea.member_id() }))
        .await;
    w.pass().await;
    for issue in [&first, &second] {
        assert!(
            w.runs_of(issue).await.is_empty(),
            "no run starts on {issue}"
        );
    }
    let held = w.call("issue.get", json!({ "issue": first })).await;
    assert_eq!(
        held["cannot_run"]["cause"], "responsible_deactivated",
        "{held}"
    );
    assert_eq!(
        held["cannot_run"]["action"],
        "issue.update with responsible_member_id"
    );
    assert_eq!(held["cannot_run"]["may_act"], true);

    w.call(
        "issue.update",
        json!({ "issue": second, "responsible_member_id": w.org.principal.member_id() }),
    )
    .await;
    w.pass().await;
    assert!(
        w.active(&second).await.is_some(),
        "the issue given to someone else starts"
    );
    assert!(w.runs_of(&first).await.is_empty(), "the other stays held");

    w.call("member.reactivate", json!({ "member_id": bea.member_id() }))
        .await;
    let free = w.call("issue.get", json!({ "issue": first })).await;
    assert_eq!(
        free["cannot_run"]["cause"], "busy",
        "reactivating bea lifts the hold; only the team's other run is ahead: {free}"
    );
    w.test.drop().await;
}

#[tokio::test]
async fn us_25_3_an_issue_waiting_on_a_paused_team_s_sub_issue_shows_that_cause() {
    let Some(w) = world().await else {
        return;
    };
    let leads = w.team("Leads").await;
    let builders = w.team("Builders").await;
    w.worker("builder").await;
    let parent = id(&w.issue(&leads).await);
    let sibling = id(&w.issue(&leads).await);
    let top = id(&w.issue(&leads).await);
    let sub = w.issue(&builders).await;
    let wait = |issue: &str, waited: &str| WaitSpec {
        issue_id: issue.parse::<IssueId>().unwrap(),
        kind: WaitKind::Issue,
        created_by_run_id: None,
        waited_issue_id: Some(waited.parse::<IssueId>().unwrap()),
        reference: None,
        note: None,
        due_at: None,
        max_age: None,
    };
    for (issue, waited) in [
        (&parent, id(&sub)),
        (&sibling, id(&sub)),
        (&top, parent.clone()),
    ] {
        w.platform()
            .add_wait(w.org.id, wait(issue, &waited))
            .await
            .unwrap();
    }
    w.pass().await;
    assert!(
        w.call("issue.get", json!({ "issue": parent })).await["stuck"].is_null(),
        "nothing is stuck while the sub-issue's team can run"
    );

    let hold = w
        .call(
            "hold.place",
            json!({ "team_id": builders, "note": "Paused for review." }),
        )
        .await;
    w.pass().await;
    let got = w.call("issue.get", json!({ "issue": parent })).await;
    let stuck = &got["stuck"];
    assert_eq!(stuck["issue_id"], id(&sub));
    assert_eq!(stuck["issue_key"], sub["key"]);
    assert_eq!(stuck["cause"]["cause"], "team_held");
    assert_eq!(stuck["cause"]["hold_id"], hold["id"]);
    assert_eq!(stuck["cause"]["action"], "hold.release");
    assert_eq!(stuck["cause"]["may_act"], true);
    let through = w.call("issue.get", json!({ "issue": top })).await;
    assert_eq!(
        through["stuck"]["issue_key"], sub["key"],
        "the cause passes up the chain"
    );
    assert_eq!(through["stuck"]["cause"]["cause"], "team_held");
    let listed = w.call("issue.list", json!({})).await["items"]
        .as_array()
        .unwrap()
        .clone();
    let row = listed
        .iter()
        .find(|item| item["id"] == parent.as_str())
        .unwrap();
    assert_eq!(row["stuck"]["cause"]["cause"], "team_held", "lists show it");
    let queue = w.call("team.queue", json!({ "team_id": leads })).await;
    let shown: Vec<&str> = queue["stuck"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["issue_id"].as_str().unwrap())
        .collect();
    assert_eq!(shown, [parent.as_str(), sibling.as_str(), top.as_str()]);
    assert_eq!(queue["stuck"][0]["stuck"]["issue_key"], sub["key"]);

    let cards = w.cards("stuck").await;
    assert_eq!(
        cards.len(),
        1,
        "one card for the cause and its member, however many of the member's issues wait: \
         {cards:?}"
    );
    let card = &cards[0];
    assert_eq!(card["reference"]["kind"], "issue");
    assert_eq!(card["reference"]["id"], id(&sub));
    assert_eq!(card["parts"]["cause"], "team_held");
    assert_eq!(card["parts"]["issue"], sub["key"]);
    assert!(
        card["title"]
            .as_str()
            .unwrap()
            .starts_with(&format!("{} cannot run", sub["key"].as_str().unwrap())),
        "{card}"
    );
    assert_eq!(card["action_required"], true);
    assert!(card["resolved_at"].is_null());
    w.pass().await;
    assert_eq!(
        w.cards("stuck").await.len(),
        1,
        "raised once while it lasts"
    );

    w.call("hold.release", json!({ "hold_id": hold["id"] }))
        .await;
    w.pass().await;
    for issue in [&parent, &sibling, &top] {
        assert!(
            w.call("issue.get", json!({ "issue": issue })).await["stuck"].is_null(),
            "{issue}: released"
        );
    }
    assert_eq!(
        w.call("team.queue", json!({ "team_id": leads })).await["stuck"],
        json!([])
    );
    let cards = w.cards("stuck").await;
    assert_eq!(cards.len(), 1);
    assert!(
        cards[0]["resolved_at"].is_string(),
        "the card is resolved once no issue shows its cause: {cards:?}"
    );

    w.call("hold.place", json!({ "team_id": builders })).await;
    w.pass().await;
    let cards = w.cards("stuck").await;
    assert_eq!(cards.len(), 2, "the same cause again raises a new card");
    assert!(cards[1]["resolved_at"].is_null());
}

/// US-25.3: a stuck card names the issue the cause is on, and that issue's statement, only to a
/// member who may read it. The member responsible for a waiting issue whose sub-issue is in a
/// private project gets the cause alone, as an issue they cannot see; the owner's card for the
/// same cause names it. When the waiting issue gets another responsible member, the card is
/// settled for the one who had it.
#[tokio::test]
async fn us_25_3_a_stuck_card_names_the_issue_only_to_a_member_who_may_read_it() {
    let Some(w) = world().await else {
        return;
    };
    let mia = w.colleague("mia").await;
    let vault = w
        .call(
            "project.create",
            json!({ "name": "Vault", "key": "VAULT", "visibility": "private" }),
        )
        .await["id"]
        .clone();
    let leads = w.team("Leads").await;
    let builders = w
        .call(
            "team.create",
            json!({ "project_id": vault, "name": "Builders", "harness": "codex",
                "repo_access": "write", "lead": { "name": "Lead" } }),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    w.worker("builder").await;
    let hidden = id(&w.issue(&leads).await);
    w.call(
        "issue.update",
        json!({ "issue": hidden, "responsible_member_id": mia.member_id() }),
    )
    .await;
    let seen = id(&w.issue(&leads).await);
    let sub = w
        .call(
            "issue.create",
            json!({ "title": "Inside", "assignee_team_id": builders, "project_id": vault }),
        )
        .await;
    for issue in [&hidden, &seen] {
        w.platform()
            .add_wait(
                w.org.id,
                WaitSpec {
                    issue_id: issue.parse::<IssueId>().unwrap(),
                    kind: WaitKind::Issue,
                    created_by_run_id: None,
                    waited_issue_id: Some(id(&sub).parse::<IssueId>().unwrap()),
                    reference: None,
                    note: None,
                    due_at: None,
                    max_age: None,
                },
            )
            .await
            .unwrap();
    }
    w.call("hold.place", json!({ "team_id": builders })).await;
    w.pass().await;

    let mias = |items: Value| -> Vec<Value> {
        items["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|card| card["kind"] == "stuck")
            .cloned()
            .collect()
    };
    let cards = mias(w.call_as(mia.clone(), "notification.list", json!({})).await);
    assert_eq!(cards.len(), 1, "{cards:?}");
    let card = &cards[0];
    assert_eq!(card["parts"]["cause"], "team_held");
    assert!(card["parts"]["issue"].is_null(), "{card}");
    assert!(card["parts"]["text"].is_null(), "{card}");
    assert_eq!(
        card["title"],
        "An issue you cannot see cannot run, and your issue waits on it"
    );
    assert_eq!(card["reference"]["kind"], "issue");
    assert_eq!(card["reference"]["id"], "", "{card}");
    assert!(
        !card.to_string().contains(sub["key"].as_str().unwrap()),
        "{card}"
    );

    let owners = w.cards("stuck").await;
    assert_eq!(owners.len(), 1, "{owners:?}");
    assert_eq!(owners[0]["parts"]["issue"], sub["key"]);
    assert!(owners[0]["parts"]["text"].is_string());
    assert_eq!(owners[0]["reference"]["id"], id(&sub));

    w.call(
        "issue.update",
        json!({ "issue": hidden, "responsible_member_id": w.org.principal.member_id() }),
    )
    .await;
    let cards = mias(
        w.call_as(mia.clone(), "notification.list", json!({ "filter": "all" }))
            .await,
    );
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert!(
        cards[0]["resolved_at"].is_string(),
        "settled for the member who is no longer responsible: {cards:?}"
    );
}

/// TMW-172: an issue whose stuck cause fails to be kept is skipped; the other waiting issues show
/// theirs, the teams are dispatched, and the issue shows its cause once it can.
#[tokio::test]
async fn an_issue_that_fails_to_be_marked_stuck_does_not_keep_the_others_from_it() {
    let Some(w) = world().await else {
        return;
    };
    let leads = w.team("Leads").await;
    let builders = w.team("Builders").await;
    w.worker("builder").await;
    let broken = id(&w.issue(&leads).await);
    let fine = id(&w.issue(&leads).await);
    let sub = id(&w.issue(&builders).await);
    for issue in [&broken, &fine] {
        w.platform()
            .add_wait(
                w.org.id,
                WaitSpec {
                    issue_id: issue.parse::<IssueId>().unwrap(),
                    kind: WaitKind::Issue,
                    created_by_run_id: None,
                    waited_issue_id: Some(sub.parse::<IssueId>().unwrap()),
                    reference: None,
                    note: None,
                    due_at: None,
                    max_age: None,
                },
            )
            .await
            .unwrap();
    }
    w.call(
        "hold.place",
        json!({ "team_id": builders, "note": "Paused for review." }),
    )
    .await;
    let issue: IssueId = broken.parse().unwrap();
    w.platform().fail_item(Step::Stuck, issue.uuid());
    let writers = w.team("Writers").await;
    let queued = id(&w.issue(&writers).await);
    w.pass().await;
    let sub_id: IssueId = sub.parse().unwrap();
    let kept = async |issue: &str| -> Option<Uuid> {
        let issue: IssueId = issue.parse().unwrap();
        sqlx::query_scalar("SELECT stuck_source_issue_id FROM issue WHERE id = $1")
            .bind(issue.uuid())
            .fetch_one(w.test.database().pool())
            .await
            .unwrap()
    };
    assert_eq!(kept(&fine).await, Some(sub_id.uuid()));
    assert_eq!(kept(&broken).await, None, "the failing issue is skipped");
    assert!(w.active(&queued).await.is_some(), "dispatch ran");

    w.platform().heal_item(Step::Stuck, issue.uuid());
    w.pass().await;
    assert_eq!(kept(&broken).await, Some(sub_id.uuid()));
}

/// AGT-6: a model the organization denies after a team was set to it stops the run and names the
/// model, with the action that clears it, instead of falling back to another; lifting the denial
/// starts the run.
#[tokio::test]
async fn agt_6_a_run_whose_model_the_organization_denies_waits_and_names_it() {
    let Some(w) = world().await else {
        return;
    };
    let team = w
        .call(
            "team.create",
            json!({ "project_id": w.project, "name": "Builders", "harness": "codex",
                "repo_access": "write", "lead": { "name": "Lead", "model": "gpt-6-luna" } }),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let issue = id(&w.issue(&team).await);
    w.test.platform.stop_backoff_clock();

    w.call(
        "organization_settings.update",
        json!({ "models": { "deny": ["gpt-6-luna"] } }),
    )
    .await;
    w.worker("builder").await;
    w.pass().await;
    let queued = w.runs_of(&issue).await;
    assert_eq!(queued.len(), 1, "{queued:?}");
    assert_ne!(
        queued[0]["state"], "running",
        "a denied model holds the run rather than falling back"
    );
    let line = &w.call("issue.get", json!({ "issue": issue })).await["cannot_run"];
    assert_eq!(line["cause"], "model_denied");
    assert!(
        line["text"].as_str().unwrap().contains("gpt-6-luna"),
        "{line}"
    );
    assert_eq!(line["action"], "organization_settings.update");
    assert_eq!(line["may_act"], true);
    assert!(line["until"].is_null(), "a person clears it, not time");

    w.call(
        "organization_settings.update",
        json!({ "models": { "deny": null } }),
    )
    .await;
    w.test
        .platform
        .advance_backoff_clock(std::time::Duration::from_secs(600));
    w.pass().await;
    let running = w.active(&issue).await.expect("the run starts once allowed");
    assert_ne!(running["state"], "queued", "{running}");
    w.test.drop().await;
}
