//! Leases, fencing and worker loss (US-26; architecture sections 5.5 and 5.6, WRK-10): an
//! attempt lives as long as its worker's lease; a worker that loses it can no longer report,
//! signal, stream, or receive the attempt's assignment; a run whose worker is gone longer than
//! its replaceable pool allows starts again elsewhere only after the old attempt is fenced, and
//! every other run waits for its worker. Several scheduler replicas never run one run twice and
//! never lose one.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use gremlet_core::id::{IssueId, RunId, WorkerId};
use gremlet_core::model::{Harness, Via};
use gremlet_core::worker::{Capabilities, HarnessInstallation, WorkerCredential, WorkerStore};
use gremlet_ops::isolation::Step;
use gremlet_ops::runs::{BatchOutcome, Command, IncomingDelta, IncomingEvent, SignalReport};
use gremlet_ops::scheduler::Scheduler;
use gremlet_ops::testing::{TestOrganization, TestPlatform};
use gremlet_ops::{Platform, WorkspaceMode};
use serde_json::{Value, json};
use uuid::Uuid;

const FAKE_KEY: &str = "[redacted]";
const REPO: &str = "https://example.test/acme/core.git";
const POOL: &str = "linux";

struct World {
    test: TestPlatform,
    org: TestOrganization,
    project: String,
}

struct Worker {
    id: WorkerId,
    connection: Uuid,
}

#[derive(Debug, PartialEq, Eq)]
struct Attempt {
    attempt: i32,
    worker_id: Uuid,
    phase: String,
    end_reason: Option<String>,
}

fn attempt(attempt: i32, worker: &Worker, phase: &str, end_reason: Option<&str>) -> Attempt {
    Attempt {
        attempt,
        worker_id: worker.id.uuid(),
        phase: phase.to_owned(),
        end_reason: end_reason.map(str::to_owned),
    }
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
                "repository": { "provider": "git", "remote_url": REPO, "default_branch": "main" } }),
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
    async fn call(&self, name: &str, input: Value) -> Value {
        self.test
            .platform
            .call(self.org.principal.clone(), Via::Api, name, input)
            .await
            .unwrap_or_else(|error| panic!("{name}: {error}"))
    }

    async fn pool(&self, replaceable: bool, grace_seconds: u32) {
        self.call(
            "worker_pool.set",
            json!({ "name": POOL, "replaceable": replaceable, "grace_seconds": grace_seconds }),
        )
        .await;
    }

    async fn team(&self, name: &str, extra: Value) -> String {
        let mut input = json!({ "project_id": self.project, "name": name, "harness": "codex",
            "repo_access": "write", "lead": { "name": "Lead" } });
        for (key, value) in extra.as_object().unwrap() {
            input[key] = value.clone();
        }
        self.call("team.create", input).await["id"]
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
        let worker = Worker { id, connection };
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

    /// The worker's connection closes, as the gateway reports it.
    async fn disconnect(&self, worker: &Worker) {
        let credential = self.credential(worker).await;
        self.test
            .database()
            .disconnected(&credential, worker.connection, SystemTime::now())
            .await
            .unwrap();
        self.test
            .platform
            .runs()
            .disconnected(&credential)
            .await
            .unwrap();
    }

    async fn pass(&self) {
        self.test
            .platform
            .orchestrate(self.org.id, &Scheduler, self.test.platform.runs())
            .await
            .unwrap();
    }

    async fn run(&self, issue: &str) -> Value {
        self.call("run.list", json!({ "issue": issue })).await["items"][0].clone()
    }

    async fn run_id(&self, issue: &str) -> RunId {
        self.run(issue).await["id"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap()
    }

    async fn attempts(&self, run: RunId) -> Vec<Attempt> {
        sqlx::query_as::<_, (i32, Uuid, String, Option<String>)>(
            "SELECT attempt, worker_id, phase, end_reason FROM run_attempt WHERE run_id = $1 ORDER BY attempt",
        )
        .bind(run.uuid())
        .fetch_all(self.test.database().pool())
        .await
        .unwrap()
        .into_iter()
        .map(|(attempt, worker_id, phase, end_reason)| Attempt {
            attempt,
            worker_id,
            phase,
            end_reason,
        })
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

fn event(seq: u64) -> IncomingEvent {
    IncomingEvent {
        seq,
        agent: "lead".to_owned(),
        kind: "message".to_owned(),
        item_id: format!("item-{seq}"),
        occurred_at: None,
        payload: json!({ "text": "late" }),
        backfilled: false,
    }
}

/// US-26: a run whose worker in a replaceable pool has been gone longer than the grace period
/// starts again on another worker of the pool, and the old attempt is fenced first: its worker
/// can no longer report, signal, stream, or receive its assignment and the key it carries.
#[tokio::test]
async fn us_26_a_run_whose_worker_is_lost_in_a_replaceable_pool_moves_after_the_old_attempt_is_fenced()
 {
    let Some(w) = world().await else {
        return;
    };
    w.pool(true, 0).await;
    let team = w.team("Builders", json!({})).await;
    let lost = w.worker("lost").await;
    let issue = w.issue(&team).await;
    w.pass().await;
    let run = w.run_id(&issue).await;
    assert_eq!(
        w.attempts(run).await,
        vec![attempt(1, &lost, "assigned", None)]
    );

    let other = w.worker("other").await;
    w.pass().await;
    assert_eq!(
        w.attempts(run).await,
        vec![attempt(1, &lost, "assigned", None)],
        "a connected worker keeps its attempt"
    );

    w.disconnect(&lost).await;
    w.pass().await;
    assert_eq!(
        w.attempts(run).await,
        vec![
            attempt(1, &lost, "lost", Some("worker_lost")),
            attempt(2, &other, "assigned", None),
        ]
    );
    assert_eq!(w.run(&issue).await["state"], "starting");

    let old = w.credential(&lost).await;
    let runs = w.test.platform.runs();
    let outbox = runs.outbox(&old).await.unwrap();
    assert!(
        outbox
            .iter()
            .all(|c| !matches!(c.command, Command::Assign(_))),
        "the lost attempt's assignment is withdrawn, so its key never reaches the old worker"
    );
    assert!(matches!(
        runs.store_events(&old, &run.to_string(), 1, &[event(1)])
            .await
            .unwrap(),
        BatchOutcome::Fenced
    ));
    runs.deltas(
        &old,
        &run.to_string(),
        1,
        &[IncomingDelta {
            agent: "lead".to_owned(),
            item_id: "late".to_owned(),
            kind: "message".to_owned(),
            text: "late".to_owned(),
        }],
    )
    .await
    .unwrap();
    let issue_id: IssueId = issue.parse().unwrap();
    assert!(runs.live_items(w.org.id, issue_id).is_empty());
    let signal = w
        .test
        .platform
        .worker_signal(
            &old,
            &SignalReport {
                run_id: run.to_string(),
                attempt: 1,
                signal_id: "exit-1".to_owned(),
                kind: "command_exit".to_owned(),
                occurred_at: None,
                payload: json!({ "command_id": "build", "exit_code": 0 }),
            },
        )
        .await;
    assert!(signal.is_ok());
    let signals: i64 = sqlx::query_scalar("SELECT count(*) FROM run_signal WHERE run_id = $1")
        .bind(run.uuid())
        .fetch_one(w.test.database().pool())
        .await
        .unwrap();
    assert_eq!(signals, 0, "a fenced attempt's signal is stored nowhere");
    assert!(
        runs.outbox(&old)
            .await
            .unwrap()
            .iter()
            .any(|c| matches!(&c.command, Command::Cancel(cancel) if cancel.attempt == 1)),
        "the old worker is told to stop when it returns"
    );
    w.test.drop().await;
}

/// US-26, WRK-10: everywhere else a run waits for its worker: in a pool that is not
/// replaceable, within the grace period, on a member's personal worker, and on a worker the
/// team targets.
#[tokio::test]
async fn us_26_a_run_waits_for_its_worker_outside_a_replaceable_pool_or_within_its_grace() {
    for case in ["not_replaceable", "within_grace", "personal", "targeted"] {
        let Some(w) = world().await else {
            return;
        };
        let away = w.worker("away").await;
        match case {
            "not_replaceable" => {}
            "within_grace" => w.pool(true, 600).await,
            _ => w.pool(true, 0).await,
        }
        if case == "personal" {
            let member_id = w.org.principal.member_id();
            w.sql(
                &format!(
                    "UPDATE worker SET owner_member_id = '{}' WHERE id = $1",
                    member_id.uuid()
                ),
                away.id.uuid(),
            )
            .await;
        }
        let extra = if case == "targeted" {
            json!({ "target_worker_id": away.id })
        } else {
            json!({})
        };
        let team = w.team("Builders", extra).await;
        let issue = w.issue(&team).await;
        w.pass().await;
        let run = w.run_id(&issue).await;
        let _other = w.worker("other").await;
        w.disconnect(&away).await;
        w.pass().await;
        assert_eq!(
            w.attempts(run).await,
            vec![attempt(1, &away, "assigned", None)],
            "{case}: the run waits for its worker"
        );
        assert_eq!(w.run(&issue).await["state"], "starting", "{case}");
        w.test.drop().await;
    }
}

/// An attempt's lease is its worker's heartbeat: a worker not heard from for longer than the
/// lease is offline even when no gateway said so, and its runs move by the pool's rules.
#[tokio::test]
async fn a_worker_that_stops_heartbeating_loses_its_lease_without_a_disconnect() {
    let Some(w) = world().await else {
        return;
    };
    w.pool(true, 0).await;
    let team = w.team("Builders", json!({})).await;
    let silent = w.worker("silent").await;
    let issue = w.issue(&team).await;
    w.pass().await;
    let run = w.run_id(&issue).await;
    let other = w.worker("other").await;
    w.sql(
        "UPDATE worker SET last_seen_at = now() - interval '30 seconds' WHERE id = $1",
        silent.id.uuid(),
    )
    .await;
    w.pass().await;
    assert_eq!(
        w.attempts(run).await,
        vec![attempt(1, &silent, "assigned", None)],
        "a worker heard within the lease keeps it"
    );
    w.sql(
        "UPDATE worker SET last_seen_at = now() - interval '2 minutes' WHERE id = $1",
        silent.id.uuid(),
    )
    .await;
    w.pass().await;
    assert_eq!(
        w.attempts(run).await,
        vec![
            attempt(1, &silent, "lost", Some("worker_lost")),
            attempt(2, &other, "assigned", None),
        ]
    );
    let status: String = sqlx::query_scalar("SELECT status FROM worker WHERE id = $1")
        .bind(silent.id.uuid())
        .fetch_one(w.test.database().pool())
        .await
        .unwrap();
    assert_eq!(status, "offline");
    w.test.drop().await;
}

/// Architecture section 7.7: until workspace checkpoints are uploaded, an issue in the shared
/// mode comes back only on the worker that holds its work, so a run whose worker is lost waits
/// for that worker with the cause shown instead of starting without its work elsewhere.
#[tokio::test]
async fn a_shared_checkout_issue_waits_for_the_worker_that_holds_its_work() {
    let Some(w) = world().await else {
        return;
    };
    w.call(
        "workspace_policy.set",
        json!({ "project_id": w.project, "mode": "shared" }),
    )
    .await;
    w.pool(true, 0).await;
    let team = w.team("Builders", json!({})).await;
    let first = w.worker("first").await;
    w.sql(
        "UPDATE worker SET features = '{workspace.shared.v1,runtime.container.v1}' WHERE id = $1",
        first.id.uuid(),
    )
    .await;
    let issue = w.issue(&team).await;
    w.pass().await;
    let run = w.run_id(&issue).await;
    assert_eq!(
        w.attempts(run).await,
        vec![attempt(1, &first, "assigned", None)]
    );

    let second = w.worker("second").await;
    w.sql(
        "UPDATE worker SET features = '{workspace.shared.v1,runtime.container.v1}' WHERE id = $1",
        second.id.uuid(),
    )
    .await;
    w.disconnect(&first).await;
    w.pass().await;
    assert_eq!(
        w.attempts(run).await,
        vec![attempt(1, &first, "lost", Some("worker_lost"))]
    );
    let run_view = w.run(&issue).await;
    assert_eq!(run_view["state"], "queued");
    assert_eq!(run_view["blocked_reason"], "worker_offline");
    w.test.drop().await;
}

/// W3 (US-06.3, section 7.7): a worker that runs its workspaces in containers is sent the clone
/// mode where the policy resolves to a worktree, because a worktree's git directory is in the
/// worker's mirror, which a container does not see.
#[tokio::test]
async fn a_worker_that_runs_containers_is_sent_a_clone_instead_of_a_worktree() {
    let Some(w) = world().await else {
        return;
    };
    w.pool(true, 0).await;
    let team = w.team("Builders", json!({})).await;
    let server = w.worker("server").await;
    w.sql(
        "UPDATE worker SET features = '{workspace.clone.v1,runtime.container.v1}' WHERE id = $1",
        server.id.uuid(),
    )
    .await;
    w.issue(&team).await;
    w.pass().await;
    let outbox = w
        .test
        .platform
        .runs()
        .outbox(&w.credential(&server).await)
        .await
        .unwrap();
    let modes: Vec<WorkspaceMode> = outbox
        .iter()
        .filter_map(|c| match &c.command {
            Command::Assign(assign) => Some(assign.workspace.mode),
            _ => None,
        })
        .collect();
    assert_eq!(modes, [WorkspaceMode::Clone]);
    w.test.drop().await;
}

async fn orchestrate_until(
    replicas: &[Arc<Platform>],
    org: gremlet_core::id::OrganizationId,
    pool: &sqlx::PgPool,
    done: impl AsyncFn() -> bool,
) {
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        sqlx::query("UPDATE orchestration_due SET due_at = now() WHERE org_id = $1")
            .bind(org.uuid())
            .execute(pool)
            .await
            .unwrap();
        let mut passes = tokio::task::JoinSet::new();
        for platform in replicas {
            let platform = platform.clone();
            passes.spawn(async move {
                platform
                    .orchestrate_due(&Scheduler, platform.runs())
                    .await
                    .unwrap()
            });
        }
        passes.join_all().await;
        let doubled: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM (SELECT run_id FROM run_attempt
             WHERE phase NOT IN ('ended', 'rejected', 'fenced', 'lost')
             GROUP BY run_id HAVING count(*) > 1) d",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        assert_eq!(doubled, 0, "no run ever has two live attempts");
        if done().await {
            return;
        }
        if std::time::Instant::now() >= deadline {
            let runs: Vec<(Uuid, String, Option<String>, i32)> = sqlx::query_as(
                "SELECT id, state, blocked_reason, current_attempt FROM run ORDER BY id",
            )
            .fetch_all(pool)
            .await
            .unwrap();
            let attempts: Vec<(Uuid, i32, Uuid, String, String)> = sqlx::query_as(
                "SELECT run_id, attempt, worker_id, phase, worker_link FROM run_attempt ORDER BY run_id, attempt",
            )
            .fetch_all(pool)
            .await
            .unwrap();
            panic!("the replicas did not settle: {runs:#?} {attempts:#?}");
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// US-26: with three scheduler replicas orchestrating at once, every run gets exactly one live
/// attempt, and when a worker is lost each of its runs moves exactly once: none runs twice and
/// none is lost.
#[tokio::test]
async fn us_26_several_scheduler_replicas_never_run_one_run_twice_or_lose_one() {
    let Some(w) = world().await else {
        return;
    };
    w.pool(true, 0).await;
    let first = w.worker("first").await;
    let second = w.worker("second").await;
    let mut issues = Vec::new();
    for n in 0..6 {
        let team = w.team(&format!("Builders {n}"), json!({})).await;
        issues.push(w.issue(&team).await);
    }
    let replicas = vec![
        w.test.platform.clone(),
        Arc::new(w.test.replica().await),
        Arc::new(w.test.replica().await),
    ];
    let pool = w.test.database().pool().clone();
    let live = async || -> BTreeMap<Uuid, Vec<Uuid>> {
        let rows: Vec<(Uuid, Uuid)> = sqlx::query_as(
            "SELECT run_id, worker_id FROM run_attempt
             WHERE phase NOT IN ('ended', 'rejected', 'fenced', 'lost')",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        let mut by_run: BTreeMap<Uuid, Vec<Uuid>> = BTreeMap::new();
        for (run, worker) in rows {
            by_run.entry(run).or_default().push(worker);
        }
        by_run
    };
    orchestrate_until(&replicas, w.org.id, &pool, async || live().await.len() == 6).await;

    let on_first: Vec<Uuid> = live()
        .await
        .into_iter()
        .filter(|(_, workers)| workers == &vec![first.id.uuid()])
        .map(|(run, _)| run)
        .collect();
    w.disconnect(&first).await;
    orchestrate_until(&replicas, w.org.id, &pool, async || {
        let live = live().await;
        live.len() == 6
            && live
                .values()
                .all(|workers| workers == &vec![second.id.uuid()])
    })
    .await;

    for run in on_first {
        let lost: Vec<(i32, String)> = sqlx::query_as(
            "SELECT attempt, phase FROM run_attempt WHERE run_id = $1 AND worker_id = $2",
        )
        .bind(run)
        .bind(first.id.uuid())
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(lost.len(), 1, "a run left the lost worker once");
        assert_eq!(lost[0].1, "lost");
    }
    for issue in &issues {
        assert_eq!(w.run(issue).await["state"], "starting");
    }
    w.test.drop().await;
}

/// TMW-172: an attempt that fails to be ended as lost is skipped and its run waits; the other
/// lost attempts move, the teams are dispatched, and the attempt is ended once it can be.
#[tokio::test]
async fn a_lost_attempt_that_fails_does_not_keep_the_others_from_moving() {
    let Some(w) = world().await else {
        return;
    };
    w.pool(true, 0).await;
    let first = w.team("Builders", json!({})).await;
    let second = w.team("Testers", json!({})).await;
    w.worker("silent").await;
    w.worker("quiet").await;
    let broken = w.issue(&first).await;
    let fine = w.issue(&second).await;
    w.pass().await;
    let (broken_run, fine_run) = (w.run_id(&broken).await, w.run_id(&fine).await);
    sqlx::query("UPDATE worker SET last_seen_at = now() - interval '2 minutes'")
        .execute(w.test.database().pool())
        .await
        .unwrap();
    w.worker("other").await;
    w.test
        .platform
        .fail_item(Step::LostAttempts, broken_run.uuid());
    let third = w.team("Writers", json!({})).await;
    let queued = w.issue(&third).await;
    w.pass().await;
    let phases =
        |attempts: Vec<Attempt>| -> Vec<String> { attempts.into_iter().map(|a| a.phase).collect() };
    assert_eq!(phases(w.attempts(fine_run).await), ["lost", "assigned"]);
    assert_eq!(phases(w.attempts(broken_run).await), ["assigned"]);
    assert_eq!(
        phases(w.attempts(w.run_id(&queued).await).await),
        ["assigned"],
        "dispatch ran"
    );

    w.test
        .platform
        .heal_item(Step::LostAttempts, broken_run.uuid());
    w.pass().await;
    assert_eq!(phases(w.attempts(broken_run).await)[0], "lost");
    w.test.drop().await;
}
