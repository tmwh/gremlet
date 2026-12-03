//! Usage and budgets (US-09, US-23, US-24; architecture section 13, GOV-1, GOV-2, AGT-9): every
//! usage report becomes a row of the ledger with its attribution and its cost or estimate; a
//! budget counts what the runs it covers use, tells the people who can raise it at each
//! threshold, and at its limit holds its scope, stops the runs inside it, and dispatches nothing
//! there until it is raised or its period ends.

#![allow(clippy::unwrap_used, clippy::float_cmp)]

use std::time::SystemTime;

use gremlet_core::id::{AccountId, ApiTokenId, BudgetId, MemberId, RunId, UserId, WorkerId};
use gremlet_core::model::{Harness, Role, Via};
use gremlet_core::principal::Principal;
use gremlet_core::worker::{Capabilities, HarnessInstallation, WorkerCredential, WorkerStore};
use gremlet_ops::credentials::{Audience, Caller, Grant};
use gremlet_ops::isolation::Step;
use gremlet_ops::runs::{
    BatchOutcome, Command, EndReport, IncomingEvent, ReportedPhase, StatusReport,
};
use gremlet_ops::scheduler::Scheduler;
use gremlet_ops::testing::{TestOrganization, TestPlatform};
use gremlet_ops::{Allowance, Platform};
use serde_json::{Value, json};
use uuid::Uuid;

const FAKE_KEY: &str = "[redacted]";
const POOL: &str = "linux";

struct World {
    test: TestPlatform,
    org: TestOrganization,
    project: String,
}

struct Worker {
    id: WorkerId,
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
        self.platform()
            .call(self.org.principal.clone(), Via::Api, name, input)
            .await
            .unwrap_or_else(|error| panic!("{name}: {error}"))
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

    async fn issue(&self, team: &str) -> String {
        self.call(
            "issue.create",
            json!({ "title": "Do the thing", "assignee_team_id": team, "project_id": self.project }),
        )
        .await["id"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    async fn worker(&self, name: &str) -> Worker {
        let (id, connection) = self
            .test
            .enrolled_worker(self.org.id, name, Some(POOL))
            .await;
        let worker = Worker { id };
        let credential = self.credential(&worker).await;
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
        worker
    }

    async fn credential(&self, worker: &Worker) -> WorkerCredential {
        self.test
            .database()
            .credential(worker.id)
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

    async fn run_id(&self, issue: &str) -> RunId {
        self.runs_of(issue).await[0]["id"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap()
    }

    async fn status(&self, worker: &Worker, run: RunId, attempt: u32, end: Option<EndReport>) {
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

    /// The harness started on the worker.
    async fn running(&self, worker: &Worker, run: RunId) {
        self.status(worker, run, 1, None).await;
    }

    /// The attempt ended, with the totals of its end report.
    async fn end(&self, worker: &Worker, run: RunId, attempt: u32, reason: &str, usage: Value) {
        let end = EndReport {
            reason: reason.to_owned(),
            usage,
            ..EndReport::default()
        };
        self.status(worker, run, attempt, Some(end)).await;
        self.pass().await;
    }

    /// The worker sends one usage event of the run's lead.
    async fn usage(&self, worker: &Worker, run: RunId, attempt: u32, seq: u64, usage: Value) {
        let credential = self.credential(worker).await;
        let outcome = self
            .platform()
            .runs()
            .store_events(
                &credential,
                &run.to_string(),
                attempt,
                &[IncomingEvent {
                    seq,
                    agent: "lead".to_owned(),
                    kind: "usage".to_owned(),
                    item_id: String::new(),
                    occurred_at: None,
                    payload: usage,
                    backfilled: false,
                }],
            )
            .await
            .unwrap();
        assert!(
            matches!(outcome, BatchOutcome::Stored { .. }),
            "the usage event is stored: {outcome:?}"
        );
    }

    async fn budget(&self, input: Value) -> Value {
        self.call("budget.set", input).await
    }

    async fn budgets(&self) -> Vec<Value> {
        self.call("budget.list", json!({})).await["items"]
            .as_array()
            .unwrap()
            .clone()
    }

    /// The thresholds each budget alert crossed, in order.
    async fn alerts(&self) -> Vec<Vec<i64>> {
        sqlx::query_scalar::<_, Value>(
            "SELECT data FROM change_event WHERE org_id = $1 AND entity_type = 'budget'
               AND data ? 'crossed_thresholds' ORDER BY id",
        )
        .bind(self.org.id.uuid())
        .fetch_all(self.test.database().pool())
        .await
        .unwrap()
        .into_iter()
        .map(|data| {
            data["crossed_thresholds"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| t.as_i64().unwrap())
                .collect()
        })
        .collect()
    }

    /// Why the run was asked to stop, and which hold stopped it.
    async fn stopped(&self, run: RunId) -> (Option<String>, Option<Uuid>) {
        sqlx::query_as("SELECT stop_reason, stopped_by_hold_id FROM run WHERE id = $1")
            .bind(run.uuid())
            .fetch_one(self.test.database().pool())
            .await
            .unwrap()
    }

    async fn active_budget_holds(&self) -> i64 {
        sqlx::query_scalar(
            "SELECT count(*) FROM hold WHERE org_id = $1 AND reason = 'budget' AND released_at IS NULL",
        )
        .bind(self.org.id.uuid())
        .fetch_one(self.test.database().pool())
        .await
        .unwrap()
    }

    /// The allowance the run's latest assignment carried to the worker.
    async fn allowance(&self, worker: &Worker) -> Allowance {
        let credential = self.credential(worker).await;
        self.platform()
            .runs()
            .outbox(&credential)
            .await
            .unwrap()
            .into_iter()
            .rev()
            .find_map(|command| match command.command {
                Command::Assign(assign) => Some(assign.allowance),
                _ => None,
            })
            .expect("an assignment")
    }

    /// A new member of the organization with this role.
    async fn member(&self, name: &str, role: Role) -> Principal {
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
                role.as_str(),
            )
            .await
            .unwrap();
        Principal::Member {
            org_id: self.org.id,
            member_id,
            user_id,
            role,
        }
    }

    /// The inbox of `who`, oldest first.
    async fn inbox(&self, who: &Principal) -> Vec<Value> {
        let mut items = self
            .platform()
            .call(who.clone(), Via::Api, "notification.list", json!({}))
            .await
            .unwrap()["items"]
            .as_array()
            .unwrap()
            .clone();
        items.reverse();
        items
    }

    async fn sql(&self, sql: &str, id: Uuid) {
        sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()))
            .bind(id)
            .execute(self.test.database().pool())
            .await
            .unwrap();
    }
}

fn tokens(input: u64, output: u64) -> Value {
    json!({ "model": "gpt-test", "input_tokens": input, "output_tokens": output,
        "cached_input_tokens": 0 })
}

/// US-24.1: the people who can raise a budget are told at 50 and 80 percent; at 100 percent the
/// scope is held, its runs stop, and nothing new is dispatched in it. The assignment carries
/// what the run may still use, for the worker to enforce while it is disconnected.
#[tokio::test]
async fn us_24_1_a_team_that_spends_its_budget_is_held_and_its_runs_stop() {
    let Some(w) = world().await else {
        return;
    };
    let team = w.team("Builders").await;
    let worker = w.worker("builder").await;
    w.budget(json!({ "team_id": team, "metric": "tokens", "period": "day", "limit": 1000 }))
        .await;
    let issue = w.issue(&team).await;
    w.pass().await;
    let run = w.run_id(&issue).await;
    assert_eq!(
        w.allowance(&worker).await,
        Allowance {
            tokens: Some(1000),
            run_seconds: None
        }
    );
    w.running(&worker, run).await;

    w.usage(&worker, run, 1, 1, tokens(400, 100)).await;
    assert_eq!(w.alerts().await, vec![vec![50]]);
    w.usage(&worker, run, 1, 2, tokens(250, 100)).await;
    assert_eq!(w.alerts().await, vec![vec![50], vec![80]]);
    assert_eq!(
        w.stopped(run).await,
        (None, None),
        "below the limit the run goes on"
    );
    let budget = &w.budgets().await[0];
    assert_eq!(budget["used"], 850.0);
    assert_eq!(budget["held"], false);

    w.usage(&worker, run, 1, 3, tokens(100, 100)).await;
    assert_eq!(w.alerts().await, vec![vec![50], vec![80], vec![100]]);
    assert_eq!(w.budgets().await[0]["held"], true);
    let (reason, hold) = w.stopped(run).await;
    assert_eq!(reason.as_deref(), Some("held"));
    assert!(hold.is_some(), "the budget's hold stopped the run");
    assert_eq!(w.active_budget_holds().await, 1);

    w.end(&worker, run, 1, "interrupted", tokens(750, 300))
        .await;
    let other = w.issue(&team).await;
    w.pass().await;
    assert!(
        w.runs_of(&other).await.is_empty(),
        "nothing new is dispatched in a held scope"
    );
    assert_eq!(w.runs_of(&issue).await.len(), 1);
    assert_eq!(
        w.budgets().await[0]["used"],
        1050.0,
        "the end report adds nothing the usage events already counted"
    );
}

/// US-24.1: a budget on the number of runs keeps new runs from starting once they are used up,
/// without stopping the runs that started within it.
#[tokio::test]
async fn us_24_1_a_run_count_budget_keeps_new_runs_from_starting() {
    let Some(w) = world().await else {
        return;
    };
    let team = w.team("Builders").await;
    let worker = w.worker("builder").await;
    w.budget(json!({ "team_id": team, "metric": "runs", "period": "total", "limit": 1 }))
        .await;
    let first = w.issue(&team).await;
    w.pass().await;
    let run = w.run_id(&first).await;
    assert_eq!(w.stopped(run).await, (None, None));
    assert_eq!(w.budgets().await[0]["held"], true);
    w.running(&worker, run).await;
    w.end(&worker, run, 1, "completed", tokens(1, 1)).await;
    let second = w.issue(&team).await;
    w.pass().await;
    assert!(w.runs_of(&second).await.is_empty());
}

/// US-24.2: raising the limit above what was used releases the hold and resumes each issue it
/// stopped.
#[tokio::test]
async fn us_24_2_raising_the_limit_releases_the_hold_and_resumes_each_stopped_issue() {
    let Some(w) = world().await else {
        return;
    };
    let team = w.team("Builders").await;
    let worker = w.worker("builder").await;
    w.budget(json!({ "team_id": team, "metric": "tokens", "period": "month", "limit": 100 }))
        .await;
    let issue = w.issue(&team).await;
    w.pass().await;
    let run = w.run_id(&issue).await;
    w.running(&worker, run).await;
    w.usage(&worker, run, 1, 1, tokens(100, 50)).await;
    assert_eq!(w.stopped(run).await.0.as_deref(), Some("held"));
    w.end(&worker, run, 1, "interrupted", tokens(100, 50)).await;
    assert_eq!(w.runs_of(&issue).await.len(), 1);

    let raised = w
        .budget(json!({ "team_id": team, "metric": "tokens", "period": "month", "limit": 120 }))
        .await;
    assert_eq!(
        raised["held"], true,
        "a raise that leaves the budget used up keeps the hold"
    );
    let raised = w
        .budget(json!({ "team_id": team, "metric": "tokens", "period": "month", "limit": 10000 }))
        .await;
    assert_eq!(raised["held"], false);
    assert_eq!(raised["used"], 150.0);
    assert_eq!(w.active_budget_holds().await, 0);
    w.pass().await;
    let runs = w.runs_of(&issue).await;
    assert_eq!(runs.len(), 2, "the stopped issue resumed with a new run");
    assert_eq!(
        w.allowance(&worker).await.tokens,
        Some(9850),
        "the new run may use what is left"
    );
}

/// US-24.1, US-24.2: owners and admins, who may raise a budget, get a card at each threshold
/// short of the limit and one asking them to raise it when it runs out; raising it settles that
/// card. A member who may not raise it is not told.
#[tokio::test]
async fn us_24_1_the_people_who_can_raise_a_budget_get_its_cards() {
    let Some(w) = world().await else {
        return;
    };
    let admin = w.member("ada", Role::Admin).await;
    let member = w.member("mia", Role::Member).await;
    let team = w.team("Builders").await;
    let worker = w.worker("builder").await;
    w.budget(json!({ "team_id": team, "metric": "tokens", "period": "day", "limit": 1000 }))
        .await;
    let issue = w.issue(&team).await;
    w.pass().await;
    let run = w.run_id(&issue).await;
    w.running(&worker, run).await;

    w.usage(&worker, run, 1, 1, tokens(400, 100)).await;
    w.usage(&worker, run, 1, 2, tokens(250, 100)).await;
    for who in [&w.org.principal, &admin] {
        let inbox = w.inbox(who).await;
        let titles: Vec<&str> = inbox.iter().map(|n| n["title"].as_str().unwrap()).collect();
        assert_eq!(
            titles,
            [
                "Budget of team Builders at 50% of its daily tokens limit",
                "Budget of team Builders at 80% of its daily tokens limit",
            ]
        );
        assert!(inbox.iter().all(|n| n["kind"] == "budget_threshold"
            && n["action_required"] == false
            && n["url"] == "/usage"));
        assert_eq!(inbox[1]["excerpt"], "Used 850 of 1000.");
        let parts = &inbox[1]["parts"];
        assert_eq!(parts["kind"], "budget_threshold");
        assert_eq!(parts["threshold"], 80);
        assert_eq!(parts["used"], 850.0);
        assert_eq!(parts["budget"]["scope"], "team");
        assert_eq!(parts["budget"]["scope_name"], "Builders");
        assert_eq!(parts["budget"]["metric"], "tokens");
        assert_eq!(parts["budget"]["period"], "day");
        assert_eq!(parts["budget"]["limit"], 1000.0);
        assert_eq!(inbox[1]["reference"]["kind"], "budget");
        assert_eq!(inbox[1]["reference"]["id"], parts["budget"]["id"]);
    }
    assert!(w.inbox(&member).await.is_empty());

    w.usage(&worker, run, 1, 3, tokens(100, 100)).await;
    w.usage(&worker, run, 1, 4, tokens(100, 100)).await;
    for who in [&w.org.principal, &admin] {
        let inbox = w.inbox(who).await;
        assert_eq!(inbox.len(), 3, "the limit is one card, not a 100% one too");
        let card = &inbox[2];
        assert_eq!(card["kind"], "budget_exhausted");
        assert_eq!(
            card["title"],
            "Raise the budget of team Builders: its daily tokens limit is used up"
        );
        assert_eq!(card["action_required"], true);
        assert_eq!(card["resolved_at"], Value::Null);
        assert_eq!(card["parts"]["kind"], "budget_exhausted");
        assert_eq!(card["parts"]["budget"]["scope_name"], "Builders");
        assert_eq!(card["reference"]["kind"], "hold");
    }
    assert!(w.inbox(&member).await.is_empty());

    w.end(&worker, run, 1, "interrupted", tokens(850, 400))
        .await;
    w.budget(json!({ "team_id": team, "metric": "tokens", "period": "day", "limit": 10000 }))
        .await;
    for who in [&w.org.principal, &admin] {
        let card = &w.inbox(who).await[2];
        assert_ne!(
            card["resolved_at"],
            Value::Null,
            "raising the budget settles its card"
        );
        assert_eq!(
            card["resolved_by_member_id"],
            json!(w.org.principal.member_id()),
            "the owner raised it"
        );
    }
    w.test.drop().await;
}

/// A budget whose period rolled over releases its hold and resumes what it stopped.
#[tokio::test]
async fn a_new_period_releases_a_budget_hold() {
    let Some(w) = world().await else {
        return;
    };
    let team = w.team("Builders").await;
    let worker = w.worker("builder").await;
    let budget = w
        .budget(json!({ "team_id": team, "metric": "tokens", "period": "day", "limit": 10 }))
        .await;
    let issue = w.issue(&team).await;
    w.pass().await;
    let run = w.run_id(&issue).await;
    w.running(&worker, run).await;
    w.usage(&worker, run, 1, 1, tokens(10, 10)).await;
    w.end(&worker, run, 1, "interrupted", tokens(10, 10)).await;
    assert_eq!(w.active_budget_holds().await, 1);

    let id: BudgetId = budget["id"].as_str().unwrap().parse().unwrap();
    w.sql(
        "UPDATE budget_usage SET period_start = period_start - interval '1 day' WHERE budget_id = $1",
        id.uuid(),
    )
    .await;
    w.pass().await;
    assert_eq!(w.active_budget_holds().await, 0);
    w.pass().await;
    assert_eq!(w.runs_of(&issue).await.len(), 2);
}

/// US-24.2: one hold can stop several issues, and raising the limit resumes every one of them:
/// a project's budget stops a running issue on each of its two teams, and the raise gives each
/// stopped issue a new run.
#[tokio::test]
async fn us_24_2_raising_the_limit_resumes_every_issue_the_hold_stopped() {
    let Some(w) = world().await else {
        return;
    };
    let managers = w.team("Managers").await;
    let builders = w.team("Builders").await;
    let worker = w.worker("builder").await;
    w.budget(
        json!({ "project_id": w.project, "metric": "tokens", "period": "month", "limit": 100 }),
    )
    .await;
    let first = w.issue(&builders).await;
    let second = w.issue(&managers).await;
    w.pass().await;
    let (a, b) = (w.run_id(&first).await, w.run_id(&second).await);
    w.running(&worker, a).await;
    w.running(&worker, b).await;
    w.usage(&worker, a, 1, 1, tokens(100, 50)).await;
    let (stopped_a, stopped_b) = (w.stopped(a).await, w.stopped(b).await);
    assert_eq!(stopped_a.0.as_deref(), Some("held"));
    assert_eq!(stopped_b.0.as_deref(), Some("held"));
    assert!(stopped_a.1.is_some());
    assert_eq!(stopped_a.1, stopped_b.1, "one hold stopped both issues");
    w.end(&worker, a, 1, "interrupted", tokens(100, 50)).await;
    w.end(&worker, b, 1, "interrupted", tokens(0, 0)).await;
    for issue in [&first, &second] {
        assert_eq!(
            w.runs_of(issue).await.len(),
            1,
            "nothing restarts while held"
        );
    }

    let raised = w
        .budget(
            json!({ "project_id": w.project, "metric": "tokens", "period": "month",
            "limit": 10000 }),
        )
        .await;
    assert_eq!(raised["held"], false);
    assert_eq!(w.active_budget_holds().await, 0);
    w.pass().await;
    for issue in [&first, &second] {
        let runs = w.runs_of(issue).await;
        assert_eq!(runs.len(), 2, "{issue} resumed with a new run: {runs:?}");
    }
}

/// US-24.3, the part a budget owns: no hold, dispatch, or resume waits for a usage report, and a
/// report that arrives after its attempt ended is counted then.
#[tokio::test]
async fn no_budget_waits_for_a_usage_report_and_a_late_one_is_counted() {
    let Some(w) = world().await else {
        return;
    };
    let team = w.team("Builders").await;
    let worker = w.worker("builder").await;
    w.budget(json!({ "team_id": team, "metric": "tokens", "period": "day", "limit": 100 }))
        .await;
    let issue = w.issue(&team).await;
    w.pass().await;
    let run = w.run_id(&issue).await;
    w.running(&worker, run).await;
    w.end(&worker, run, 1, "completed", Value::Null).await;
    let next = w.issue(&team).await;
    w.pass().await;
    assert_eq!(
        w.runs_of(&next).await.len(),
        1,
        "a run without usage holds nothing"
    );

    w.usage(&worker, run, 1, 1, tokens(60, 60)).await;
    assert_eq!(w.budgets().await[0]["used"], 120.0);
    assert_eq!(w.budgets().await[0]["held"], true);
}

/// US-23.3: usage is recorded per run with tokens, run time, and cost or an estimate, attributed
/// to issue, agent, team, project, member, and organization, and the credential that paid.
#[tokio::test]
async fn us_23_3_usage_is_recorded_per_run_with_its_attribution_and_cost() {
    let Some(w) = world().await else {
        return;
    };
    w.call(
        "model_price.set",
        json!({ "provider": "openai", "model": "gpt-test", "input_per_mtok": 2.0,
            "cached_input_per_mtok": 0.5, "output_per_mtok": 8.0 }),
    )
    .await;
    let team = w.team("Builders").await;
    let worker = w.worker("builder").await;
    let issue = w.issue(&team).await;
    w.pass().await;
    let run = w.run_id(&issue).await;
    w.running(&worker, run).await;
    w.usage(
        &worker,
        run,
        1,
        1,
        json!({ "model": "gpt-test", "input_tokens": 1_000_000, "cached_input_tokens": 2_000_000,
            "output_tokens": 500_000 }),
    )
    .await;
    w.usage(
        &worker,
        run,
        1,
        2,
        json!({ "model": "gpt-other", "input_tokens": 10, "output_tokens": 5, "cost_usd": 0.25 }),
    )
    .await;
    w.end(
        &worker,
        run,
        1,
        "completed",
        json!({ "model_requests": 2, "input_tokens": 1_000_010, "cached_input_tokens": 2_000_000,
            "output_tokens": 500_005, "cost_usd": 0.25 }),
    )
    .await;

    let by = |dimension: &str| {
        let w = &w;
        let dimension = dimension.to_owned();
        let issue = issue.clone();
        async move {
            w.call(
                "usage.summary",
                json!({ "group_by": dimension, "issue": issue }),
            )
            .await["items"]
                .as_array()
                .unwrap()
                .clone()
        }
    };
    let per_run = by("run").await;
    assert_eq!(per_run.len(), 1);
    let row = &per_run[0];
    assert_eq!(row["key"], run.to_string());
    assert_eq!(row["input_tokens"], 1_000_010);
    assert_eq!(row["cached_input_tokens"], 2_000_000);
    assert_eq!(row["output_tokens"], 500_005);
    assert_eq!(row["cost_reported"], 0.25);
    assert_eq!(
        row["cost_estimated"],
        2.0 + 1.0 + 4.0,
        "the estimate uses the price table"
    );
    assert_eq!(row["unpriced_records"], 0);
    assert!(row["duration_ms"].as_i64().unwrap() >= 0);
    assert_eq!(row["records"], 3, "two usage events and the attempt's end");

    let run_view = &w.runs_of(&issue).await[0];
    for (dimension, expected) in [
        ("issue", json!(issue)),
        ("team", json!(team)),
        ("project", json!(w.project)),
        ("member", run_view["responsible_member_id"].clone()),
        ("organization", json!(w.org.id.to_string())),
    ] {
        let keys: Vec<Value> = by(dimension)
            .await
            .iter()
            .map(|row| row["key"].clone())
            .collect();
        assert_eq!(keys, vec![expected], "usage by {dimension}");
    }
    let agents: Vec<Value> = by("agent")
        .await
        .iter()
        .map(|row| row["key"].clone())
        .collect();
    let lead = w.call("team.get", json!({ "team_id": team })).await["agents"][0]["id"].clone();
    assert_eq!(agents, vec![lead]);
    let key = w.call("organization_key.list", json!({})).await["items"][0]["id"].clone();
    let accounts: Vec<Value> = by("account")
        .await
        .iter()
        .map(|row| row["key"].clone())
        .collect();
    assert_eq!(accounts, vec![key], "the organization's key paid");
    let models: Vec<Value> = by("model")
        .await
        .iter()
        .map(|row| row["key"].clone())
        .collect();
    assert!(models.contains(&json!("gpt-test")) && models.contains(&json!("gpt-other")));
}

/// US-09.5: a budget on the project, in run time per week, applies to every team of the
/// project: when one team's runs use it up, neither team starts another run.
#[tokio::test]
async fn us_09_5_a_budget_on_the_project_applies_to_both_teams() {
    let Some(w) = world().await else {
        return;
    };
    let managers = w.team("Managers").await;
    let builders = w.team("Builders").await;
    let worker = w.worker("builder").await;
    w.budget(
        json!({ "project_id": w.project, "metric": "run_seconds", "period": "week",
        "limit": 3600 }),
    )
    .await;
    let issue = w.issue(&builders).await;
    w.pass().await;
    let run = w.run_id(&issue).await;
    assert_eq!(w.allowance(&worker).await.run_seconds, Some(3600));
    w.running(&worker, run).await;
    w.sql(
        "UPDATE run_attempt SET created_at = now() - interval '2 hours' WHERE run_id = $1",
        run.uuid(),
    )
    .await;
    w.end(&worker, run, 1, "completed", tokens(1, 1)).await;
    let budget = &w.budgets().await[0];
    assert!(budget["used"].as_f64().unwrap() >= 7200.0);
    assert_eq!(budget["held"], true);

    let for_managers = w.issue(&managers).await;
    let for_builders = w.issue(&builders).await;
    w.pass().await;
    assert!(w.runs_of(&for_managers).await.is_empty());
    assert!(w.runs_of(&for_builders).await.is_empty());
}

/// GOV-1, US-24.1: a ceiling is one metric on one scope for one period. Every metric can be set
/// on a project and on a team for the same period, the team's carved from the project's, and a
/// ceiling that is used up refuses the next run of its team whatever it counts, a currency
/// ceiling included.
#[tokio::test]
async fn us_24_1_each_metric_ceilings_a_project_and_a_team_for_a_period() {
    let Some(w) = world().await else {
        return;
    };
    w.call(
        "model_price.set",
        json!({ "provider": "openai", "model": "gpt-test", "input_per_mtok": 2.0,
            "cached_input_per_mtok": 0.5, "output_per_mtok": 8.0 }),
    )
    .await;
    let worker = w.worker("builder").await;
    // The metric, its ceiling on the project and on the team, the usage that passes the team's,
    // and how many hours back the attempt is dated so that its run time counts.
    let cases = [
        ("tokens", 1_000.0, 100.0, tokens(200, 0), 0),
        ("run_seconds", 600.0, 60.0, tokens(1, 1), 2),
        ("runs", 4.0, 1.0, tokens(1, 1), 0),
        ("cost", 10.0, 1.0, tokens(1, 1), 0),
    ];
    for (metric, project_limit, team_limit, usage, hours) in cases {
        let team = w.team(&format!("Team {metric}")).await;
        let on_project = w
            .budget(
                json!({ "project_id": w.project, "metric": metric, "period": "week",
                "limit": project_limit }),
            )
            .await;
        let on_team = w
            .budget(json!({ "team_id": team, "metric": metric, "period": "week",
                "limit": team_limit, "carve": true }))
            .await;
        assert_eq!(on_team["metric"], json!(metric));
        assert_eq!(on_team["period"], "week");
        assert_eq!(on_team["scope_id"], json!(team));
        assert_eq!(
            on_team["carved_from_budget_id"], on_project["id"],
            "{metric}: {on_team}"
        );

        let issue = w.issue(&team).await;
        w.pass().await;
        let runs = w.runs_of(&issue).await;
        assert!(
            !runs.is_empty(),
            "{metric}: a run starts under a fresh ceiling: {runs:?}"
        );
        let run = w.run_id(&issue).await;
        w.running(&worker, run).await;
        if hours > 0 {
            w.sql(
                "UPDATE run_attempt SET created_at = now() - interval '2 hours' WHERE run_id = $1",
                run.uuid(),
            )
            .await;
        }
        if metric == "cost" {
            w.usage(
                &worker,
                run,
                1,
                1,
                json!({ "model": "gpt-test", "input_tokens": 1_000_000,
                    "cached_input_tokens": 0, "output_tokens": 0 }),
            )
            .await;
        }
        w.end(&worker, run, 1, "completed", usage).await;

        let held = w
            .budgets()
            .await
            .into_iter()
            .find(|budget| budget["id"] == on_team["id"])
            .expect("the team's budget");
        assert_eq!(held["held"], true, "{metric}: {held}");
        let next = w.issue(&team).await;
        w.pass().await;
        assert!(
            w.runs_of(&next).await.is_empty(),
            "{metric}: a used-up ceiling starts nothing"
        );

        w.budget(
            json!({ "project_id": w.project, "metric": metric, "period": "week",
            "limit": 1_000_000.0 }),
        )
        .await;
    }
}

/// Only owners and admins set budgets and prices; every member reads them.
#[tokio::test]
async fn only_owners_and_admins_set_budgets_and_prices() {
    let Some(w) = world().await else {
        return;
    };
    let (user_id, member_id) = (UserId::new(), MemberId::new());
    let system = w.test.database().system();
    system
        .create_user(user_id.uuid(), "mia@example.com", "mia", None)
        .await
        .unwrap();
    system
        .add_member(
            member_id.uuid(),
            w.org.id.uuid(),
            user_id.uuid(),
            Role::Member.as_str(),
        )
        .await
        .unwrap();
    let member = Principal::Member {
        org_id: w.org.id,
        member_id,
        user_id,
        role: Role::Member,
    };
    let set = w
        .platform()
        .call(
            member.clone(),
            Via::Api,
            "budget.set",
            json!({ "metric": "cost", "period": "month", "limit": 100 }),
        )
        .await;
    assert!(set.is_err());
    let price = w
        .platform()
        .call(
            member.clone(),
            Via::Api,
            "model_price.set",
            json!({ "provider": "openai", "model": "gpt-test", "input_per_mtok": 1,
                "output_per_mtok": 1 }),
        )
        .await;
    assert!(price.is_err());
    w.budget(json!({ "metric": "cost", "period": "month", "limit": 100 }))
        .await;
    let listed = w
        .platform()
        .call(member, Via::Api, "budget.list", json!({}))
        .await
        .unwrap();
    assert_eq!(listed["items"][0]["scope"], "organization");
    let invalid = w
        .platform()
        .call(
            w.org.principal.clone(),
            Via::Api,
            "budget.set",
            json!({ "metric": "cost", "period": "month", "limit": 0 }),
        )
        .await;
    assert!(invalid.is_err());
}

/// An event as a worker sends it in a batch.
fn event(seq: u64, kind: &str, payload: Value) -> IncomingEvent {
    IncomingEvent {
        seq,
        agent: "lead".to_owned(),
        kind: kind.to_owned(),
        item_id: String::new(),
        occurred_at: None,
        payload,
        backfilled: false,
    }
}

/// US-24.3 and G6: a run that ends without a usage report shows its usage as unknown and holds
/// nothing; a late report is counted when it arrives, and raising the budget it exhausts
/// resumes work at once. After a forced end, the fenced attempt's usage events still count,
/// each once, within the window after the run ended; its other events, its usage after the
/// window, and a batch for a run the worker never held are refused.
#[tokio::test]
async fn us_24_3_unknown_usage_holds_nothing_and_a_late_report_is_counted_once() {
    let Some(w) = world().await else {
        return;
    };
    let team = w.team("Builders").await;
    let worker = w.worker("builder").await;
    w.budget(json!({ "team_id": team, "metric": "tokens", "period": "day", "limit": 100 }))
        .await;
    let first = w.issue(&team).await;
    w.pass().await;
    let run = w.run_id(&first).await;
    w.running(&worker, run).await;
    assert_eq!(w.runs_of(&first).await[0]["usage_state"], "pending");
    w.end(&worker, run, 1, "completed", Value::Null).await;
    assert_eq!(w.runs_of(&first).await[0]["usage_state"], "unknown");

    let second = w.issue(&team).await;
    w.pass().await;
    let forced = w.run_id(&second).await;
    w.running(&worker, forced).await;
    w.call(
        "run.force_end",
        json!({ "run_id": forced, "note": "Gone." }),
    )
    .await;
    assert_eq!(w.runs_of(&second).await[0]["usage_state"], "unknown");
    let credential = w.credential(&worker).await;
    let send = async |run: RunId, events: Vec<IncomingEvent>| {
        w.platform()
            .runs()
            .store_events(&credential, &run.to_string(), 1, &events)
            .await
            .unwrap()
    };
    let late = send(
        forced,
        vec![
            event(1, "usage", tokens(30, 30)),
            event(2, "message", json!({ "text": "Still here." })),
        ],
    )
    .await;
    assert!(matches!(late, BatchOutcome::Fenced), "{late:?}");
    assert_eq!(
        w.budgets().await[0]["used"],
        60.0,
        "the fenced attempt's usage counts"
    );
    assert_eq!(w.runs_of(&second).await[0]["usage_state"], "reported");
    let messages: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM transcript_event WHERE run_id = $1 AND kind = 'message'",
    )
    .bind(forced.uuid())
    .fetch_one(w.test.database().pool())
    .await
    .unwrap();
    assert_eq!(messages, 0, "nothing else from a fenced attempt is taken");
    send(forced, vec![event(1, "usage", tokens(30, 30))]).await;
    assert_eq!(w.budgets().await[0]["used"], 60.0, "a report counts once");
    w.sql(
        "UPDATE run SET ended_at = now() - interval '8 days' WHERE id = $1",
        forced.uuid(),
    )
    .await;
    send(forced, vec![event(3, "usage", tokens(30, 30))]).await;
    assert_eq!(
        w.budgets().await[0]["used"],
        60.0,
        "nothing counts past the window"
    );
    let stranger = w.worker("stranger").await;
    let foreign = w
        .platform()
        .runs()
        .store_events(
            &w.credential(&stranger).await,
            &forced.to_string(),
            1,
            &[event(4, "usage", tokens(30, 30))],
        )
        .await
        .unwrap();
    assert!(matches!(foreign, BatchOutcome::Unknown), "{foreign:?}");
    assert_eq!(
        w.budgets().await[0]["used"],
        60.0,
        "only the attempt's own worker reports"
    );

    w.usage(&worker, run, 1, 1, tokens(30, 30)).await;
    assert_eq!(w.runs_of(&first).await[0]["usage_state"], "reported");
    assert_eq!(w.budgets().await[0]["used"], 120.0);
    assert_eq!(w.budgets().await[0]["held"], true);
    let raised = w
        .budget(json!({ "team_id": team, "metric": "tokens", "period": "day", "limit": 10000 }))
        .await;
    assert_eq!(raised["held"], false);
    let third = w.issue(&team).await;
    w.pass().await;
    assert_eq!(
        w.runs_of(&third).await.len(),
        1,
        "work resumes at once, whatever any report's state"
    );
}

/// The codex login of `worker`, its notice acknowledged by `who`.
async fn codex_login(w: &World, who: &Principal, worker: WorkerId) -> AccountId {
    let login = json!({ "worker_id": worker, "harness": "codex" });
    let notice = w
        .platform()
        .call(who.clone(), Via::Api, "worker_login.notice", login.clone())
        .await
        .unwrap();
    let mut acknowledge = login;
    acknowledge["notice_version"] = notice["version"].clone();
    let login = w
        .platform()
        .call(
            who.clone(),
            Via::Api,
            "worker_login.acknowledge",
            acknowledge,
        )
        .await
        .unwrap();
    login["id"].as_str().unwrap().parse().unwrap()
}

/// A personal worker of `who`, paired with `code` (eight letters and digits).
async fn personal_worker(w: &World, who: &Principal, code: &str) -> WorkerId {
    w.test
        .open_worker_pairing(code, &format!("{code}-laptop"))
        .await;
    let worker = w
        .platform()
        .call(
            who.clone(),
            Via::Api,
            "worker_pairing.confirm",
            json!({ "code": format!("{}-{}", &code[..4], &code[4..]), "owner": "me" }),
        )
        .await
        .unwrap();
    worker["id"].as_str().unwrap().parse().unwrap()
}

/// By account, a member who is not an owner or admin sees a row for each login they may list,
/// their own workers' and the shared workers', and everything else summed in one row without a
/// key, so the totals still add up; owners and admins see every login and the organization's
/// key. A token of the member's sees exactly what the member sees.
#[tokio::test]
async fn usage_by_account_names_only_the_logins_a_member_may_list() {
    let Some(w) = world().await else {
        return;
    };
    let team = w.team("Builders").await;
    let worker = w.worker("builder").await;
    let issue = w.issue(&team).await;
    w.pass().await;
    let run = w.run_id(&issue).await;
    w.running(&worker, run).await;
    w.usage(
        &worker,
        run,
        1,
        1,
        json!({ "model": "gpt-test", "input_tokens": 1000, "output_tokens": 10 }),
    )
    .await;
    let admin = w.member("ada", Role::Admin).await;
    let mia = w.member("mia", Role::Member).await;
    let bo = w.member("bo", Role::Member).await;
    let shared = codex_login(&w, &w.org.principal, worker.id).await;
    let mias_worker = personal_worker(&w, &mia, "MXAW2345").await;
    let mias = codex_login(&w, &mia, mias_worker).await;
    let bos_worker = personal_worker(&w, &bo, "BXWK2345").await;
    let bos = codex_login(&w, &bo, bos_worker).await;
    for (seq, account, tokens) in [(2_i64, shared, 300_i64), (3, mias, 200), (4, bos, 100)] {
        sqlx::query(
            "INSERT INTO usage_record (id, org_id, run_id, attempt, seq, issue_id, team_id,
                project_id, member_id, account_id, harness, provider, model, input_tokens,
                price_source, occurred_at)
            SELECT $1, org_id, run_id, attempt, $2, issue_id, team_id, project_id, member_id,
                $3, harness, provider, model, $4, 'unknown', occurred_at
            FROM usage_record WHERE run_id = $5 AND seq = 1",
        )
        .bind(Uuid::now_v7())
        .bind(seq)
        .bind(account.uuid())
        .bind(tokens)
        .bind(run.uuid())
        .execute(w.test.database().pool())
        .await
        .unwrap();
    }

    let by_account = |who: &Principal| {
        let (w, who) = (&w, who.clone());
        async move {
            w.platform()
                .call(
                    who,
                    Via::Api,
                    "usage.summary",
                    json!({ "group_by": "account" }),
                )
                .await
                .unwrap()["items"]
                .as_array()
                .unwrap()
                .clone()
        }
    };
    let sum = |rows: &[Value], field: &str| -> i64 {
        rows.iter().map(|row| row[field].as_i64().unwrap()).sum()
    };
    let everything = by_account(&w.org.principal).await;
    assert_eq!(sum(&everything, "input_tokens"), 1600);
    for manager in [&w.org.principal, &admin] {
        let rows = by_account(manager).await;
        let keys: Vec<&str> = rows
            .iter()
            .map(|row| row["key"].as_str().unwrap())
            .collect();
        assert_eq!(rows.len(), 4, "{rows:?}");
        assert!(
            keys[0].starts_with("okey_"),
            "the key's row is the largest: {keys:?}"
        );
        for account in [shared, mias, bos] {
            assert!(
                keys.contains(&account.to_string().as_str()),
                "{account}: {keys:?}"
            );
        }
    }

    let rows = by_account(&mia).await;
    let keys: Vec<Value> = rows.iter().map(|row| row["key"].clone()).collect();
    assert_eq!(
        keys,
        [Value::Null, json!(shared), json!(mias)],
        "the rest first, as the largest: {rows:?}"
    );
    assert_eq!(rows[0]["input_tokens"], 1100, "the key's 1000 and bo's 100");
    assert_eq!(rows[0]["output_tokens"], 10);
    for field in [
        "records",
        "input_tokens",
        "cached_input_tokens",
        "output_tokens",
    ] {
        assert_eq!(
            sum(&rows, field),
            sum(&everything, field),
            "{field} adds up"
        );
    }
    assert!(!Value::Array(rows.clone()).to_string().contains("okey_"));

    for scope in ["usage.read", "read"] {
        let token = Caller {
            principal: mia.clone(),
            grant: Grant::Token {
                id: ApiTokenId::new(),
                audiences: vec![Audience::Api],
                scopes: vec![scope.to_owned()],
                expires_at: (time::OffsetDateTime::now_utc() + time::Duration::days(1)).into(),
            },
        };
        let through_token = w
            .platform()
            .call_as(
                &token,
                Via::Api,
                "usage.summary",
                json!({ "group_by": "account" }),
            )
            .await
            .unwrap()["items"]
            .clone();
        assert_eq!(
            through_token,
            Value::Array(rows.clone()),
            "a token of mia's under {scope} names the logins she may list and no more"
        );
    }
}

/// An attempt names the login it used only to a caller who may list that login, and the
/// organization's key only to owners and admins; the change feed names neither, so nobody can
/// rebuild another credential's usage from runs.
#[tokio::test]
async fn a_run_names_its_credential_only_to_who_may_read_it() {
    let Some(w) = world().await else {
        return;
    };
    let team = w.team("Builders").await;
    let worker = w.worker("builder").await;
    let issue = w.issue(&team).await;
    w.pass().await;
    let run = w.run_id(&issue).await;
    w.running(&worker, run).await;
    let mia = w.member("mia", Role::Member).await;
    let bo = w.member("bo", Role::Member).await;
    let shared = codex_login(&w, &w.org.principal, worker.id).await;
    let bos_worker = personal_worker(&w, &bo, "BXWK2345").await;
    let bos = codex_login(&w, &bo, bos_worker).await;

    let credential = |who: &Principal| {
        let (w, who, issue) = (&w, who.clone(), issue.clone());
        async move {
            let session = w
                .platform()
                .call(who, Via::Api, "issue.session", json!({ "issue": issue }))
                .await
                .unwrap();
            let attempt = &session["runs"][0]["attempts"][0];
            (
                attempt["account_id"].clone(),
                attempt["organization_key_id"].clone(),
            )
        }
    };
    let (account, key) = credential(&w.org.principal).await;
    assert!(account.is_null());
    assert!(key.as_str().unwrap().starts_with("okey_"), "{key}");
    assert_eq!(credential(&mia).await, (Value::Null, Value::Null));

    let used = |account: AccountId| {
        let w = &w;
        async move {
            sqlx::query(
                "UPDATE run_attempt SET organization_key_id = NULL, account_id = $1 WHERE run_id = $2",
            )
            .bind(account.uuid())
            .bind(run.uuid())
            .execute(w.test.database().pool())
            .await
            .unwrap();
        }
    };
    used(bos).await;
    assert_eq!(credential(&mia).await, (Value::Null, Value::Null));
    assert_eq!(credential(&bo).await, (json!(bos), Value::Null));
    assert_eq!(
        credential(&w.org.principal).await,
        (json!(bos), Value::Null)
    );
    used(shared).await;
    assert_eq!(credential(&mia).await, (json!(shared), Value::Null));

    let session_runs: i64 =
        sqlx::query_scalar("SELECT count(*) FROM change_event WHERE entity_type = 'session_run'")
            .fetch_one(w.test.database().pool())
            .await
            .unwrap();
    assert!(session_runs > 0, "the run's attempts were published");
    let named: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM change_event c, jsonb_array_elements(c.data->'attempts') a
        WHERE c.entity_type = 'session_run'
          AND (a->>'account_id' IS NOT NULL OR a->>'organization_key_id' IS NOT NULL)",
    )
    .fetch_one(w.test.database().pool())
    .await
    .unwrap();
    assert_eq!(named, 0, "the feed names no credential");
}

/// US-24.3: a withheld usage report never holds a resume: an issue the hold stopped, whose run
/// ended without its report, resumes as soon as the limit is raised, and the report is counted
/// once when it arrives.
#[tokio::test]
async fn us_24_3_a_stopped_issue_resumes_while_its_usage_report_is_withheld() {
    let Some(w) = world().await else {
        return;
    };
    let managers = w.team("Managers").await;
    let builders = w.team("Builders").await;
    let worker = w.worker("builder").await;
    w.budget(
        json!({ "project_id": w.project, "metric": "tokens", "period": "month", "limit": 100 }),
    )
    .await;
    let spender = w.issue(&builders).await;
    let withheld = w.issue(&managers).await;
    w.pass().await;
    let (a, b) = (w.run_id(&spender).await, w.run_id(&withheld).await);
    w.running(&worker, a).await;
    w.running(&worker, b).await;
    w.usage(&worker, a, 1, 1, tokens(100, 50)).await;
    assert_eq!(w.stopped(b).await.0.as_deref(), Some("held"));
    w.end(&worker, a, 1, "interrupted", tokens(100, 50)).await;
    w.end(&worker, b, 1, "interrupted", Value::Null).await;
    assert_eq!(w.runs_of(&withheld).await[0]["usage_state"], "unknown");

    let raised = w
        .budget(
            json!({ "project_id": w.project, "metric": "tokens", "period": "month",
            "limit": 10000 }),
        )
        .await;
    assert_eq!(raised["held"], false);
    w.pass().await;
    let runs = w.runs_of(&withheld).await;
    assert_eq!(runs.len(), 2, "the stopped issue resumed: {runs:?}");
    let stopped = runs
        .iter()
        .find(|run| run["id"] == json!(b))
        .expect("the stopped run");
    assert_eq!(
        stopped["usage_state"], "unknown",
        "its report is still withheld"
    );

    w.usage(&worker, b, 1, 1, tokens(30, 30)).await;
    assert_eq!(
        w.budgets().await[0]["used"],
        210.0,
        "the late report counts"
    );
    w.usage(&worker, b, 1, 1, tokens(30, 30)).await;
    assert_eq!(w.budgets().await[0]["used"], 210.0, "once");
}

/// TMW-172: a budget hold that fails to be released is skipped; the other holds whose period
/// rolled over are released, the teams are dispatched, and the hold is released once it can be.
#[tokio::test]
async fn a_budget_hold_that_fails_to_release_does_not_keep_the_others() {
    let Some(w) = world().await else {
        return;
    };
    let worker = w.worker("builder").await;
    let mut budgets = Vec::new();
    for name in ["Builders", "Testers"] {
        let team = w.team(name).await;
        let budget = w
            .budget(json!({ "team_id": team, "metric": "tokens", "period": "day", "limit": 10 }))
            .await;
        let issue = w.issue(&team).await;
        w.pass().await;
        let run = w.run_id(&issue).await;
        w.running(&worker, run).await;
        w.usage(&worker, run, 1, 1, tokens(10, 10)).await;
        w.end(&worker, run, 1, "interrupted", tokens(10, 10)).await;
        let id: BudgetId = budget["id"].as_str().unwrap().parse().unwrap();
        budgets.push(id);
    }
    assert_eq!(w.active_budget_holds().await, 2);
    for budget in &budgets {
        w.sql(
            "UPDATE budget_usage SET period_start = period_start - interval '1 day' WHERE budget_id = $1",
            budget.uuid(),
        )
        .await;
    }
    let hold: Uuid =
        sqlx::query_scalar("SELECT id FROM hold WHERE scope_id = $1 AND released_at IS NULL")
            .bind(budgets[0].uuid())
            .fetch_one(w.test.database().pool())
            .await
            .unwrap();
    w.platform().fail_item(Step::Budgets, hold);
    let writers = w.team("Writers").await;
    let queued = w.issue(&writers).await;
    w.pass().await;
    assert_eq!(w.active_budget_holds().await, 1, "the failing hold stays");
    assert_eq!(w.runs_of(&queued).await.len(), 1, "dispatch ran");

    w.platform().heal_item(Step::Budgets, hold);
    w.pass().await;
    assert_eq!(w.active_budget_holds().await, 0);
}
