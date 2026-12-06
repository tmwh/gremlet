//! Moving a team, or one of its issues, to another worker (US-22; architecture section 6.6,
//! WRK-12, TEAM-10): the preflight names every cause that keeps a move from going ahead, a move
//! that lacks only a credential waits with an ask and goes on by itself, and the cut-over stops
//! the runs, checkpoints each workspace on its source, and resumes the runs on the target in the
//! same session. The source keeps its copy until the target has restored the issue, or for
//! SOURCE_COPY_KEPT after the cut-over.

#![allow(clippy::unwrap_used)]

use std::time::SystemTime;

use gremlet_core::ErrorCode;
use gremlet_core::blob::BlobHash;
use gremlet_core::id::{ApiTokenId, IssueId, MemberId, RunId, TeamId, UserId, WorkerId};
use gremlet_core::model::{Harness, PresenceState, Role, Via};
use gremlet_core::principal::Principal;
use gremlet_core::worker::{AccountReport, Capabilities, HarnessInstallation, WorkerStore};
use gremlet_ops::credentials::{Audience, Caller, Grant};
use gremlet_ops::relocation::SOURCE_COPY_KEPT;
use gremlet_ops::scheduler::Scheduler;
use gremlet_ops::testing::{TestOrganization, TestPlatform};
use gremlet_ops::{Checkpoint, CheckpointKind, RunReport, SyncError};
use serde_json::{Value, json};
use uuid::Uuid;

const FAKE_KEY: &str = "[redacted]";

struct World {
    test: TestPlatform,
    org: TestOrganization,
    project: String,
}

struct Worker {
    id: WorkerId,
    connection: Uuid,
}

async fn world(default_pool: Option<&str>) -> Option<World> {
    let test = TestPlatform::new().await?;
    let org = test.organization("acme", "ACME").await;
    let project = test
        .platform
        .call(
            org.principal.clone(),
            Via::Api,
            "project.create",
            json!({ "name": "Core", "key": "CORE", "default_pool": default_pool }),
        )
        .await
        .unwrap();
    Some(World {
        project: project["id"].as_str().unwrap().to_owned(),
        test,
        org,
    })
}

impl World {
    async fn try_call(
        &self,
        principal: &Principal,
        name: &str,
        input: Value,
    ) -> gremlet_core::Result<Value> {
        self.test
            .platform
            .call(principal.clone(), Via::Api, name, input)
            .await
    }

    async fn call(&self, principal: &Principal, name: &str, input: Value) -> Value {
        self.try_call(principal, name, input)
            .await
            .unwrap_or_else(|error| panic!("{name}: {error}"))
    }

    async fn ok(&self, name: &str, input: Value) -> Value {
        self.call(&self.admin(), name, input).await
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

    async fn team(&self, name: &str, extra: Value) -> String {
        let mut input = json!({ "project_id": self.project, "name": name,
            "harness": "codex", "lead": { "name": "Lead" } });
        for (key, value) in extra.as_object().unwrap() {
            input[key] = value.clone();
        }
        self.ok("team.create", input).await["id"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    async fn issue(&self, team: &str) -> String {
        self.ok(
            "issue.create",
            json!({ "title": "Do the thing", "assignee_team_id": team,
                "project_id": self.project }),
        )
        .await["id"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    async fn pass(&self) {
        self.test
            .platform
            .orchestrate(self.org.id, &Scheduler, self.test.platform.runs())
            .await
            .unwrap();
    }

    async fn runs(&self, issue: &str) -> Vec<Value> {
        self.ok("run.list", json!({ "issue": issue })).await["items"]
            .as_array()
            .unwrap()
            .clone()
    }

    async fn run(&self, issue: &str) -> Value {
        self.runs(issue).await[0].clone()
    }

    /// The worker the issue's newest attempt was sent to.
    async fn placed_on(&self, issue: &str) -> Option<WorkerId> {
        let issue: IssueId = issue.parse().unwrap();
        sqlx::query_scalar::<_, Uuid>(
            "SELECT a.worker_id FROM run_attempt a JOIN run r ON r.id = a.run_id \
             WHERE r.issue_id = $1 ORDER BY a.created_at DESC, a.attempt DESC LIMIT 1",
        )
        .bind(issue.uuid())
        .fetch_optional(self.test.database().pool())
        .await
        .unwrap()
        .map(WorkerId::from_uuid)
    }

    async fn report(&self, run: &Value, report: RunReport) {
        let id: RunId = run["id"].as_str().unwrap().parse().unwrap();
        let attempt = u32::try_from(run["attempt"].as_u64().unwrap()).unwrap();
        self.test
            .platform
            .report_run(self.org.id, id, attempt, report)
            .await
            .unwrap();
    }

    /// Places the issue's run, which must go to `worker`, and runs it to its end there.
    async fn ran_on(&self, issue: &str, worker: &Worker) {
        self.pass().await;
        assert_eq!(self.placed_on(issue).await, Some(worker.id));
        let run = self.run(issue).await;
        self.report(&run, RunReport::Running).await;
        self.report(
            &run,
            RunReport::Ended {
                failure: None,
                note: None,
            },
        )
        .await;
    }

    /// A connected worker that offers Codex.
    async fn worker(&self, name: &str, pool: Option<&str>) -> Worker {
        let (id, connection) = self.test.enrolled_worker(self.org.id, name, pool).await;
        let credential = self.test.database().credential(id).await.unwrap().unwrap();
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
                    max_attempts: Some(4),
                },
                SystemTime::now(),
            )
            .await
            .unwrap();
        Worker { id, connection }
    }

    /// The worker's own Codex login, signed in.
    async fn sign_in(&self, worker: &Worker) {
        self.ok(
            "worker_login.acknowledge",
            json!({ "worker_id": worker.id, "harness": "codex", "notice_version": 1 }),
        )
        .await;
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
                vec![AccountReport {
                    harness: Harness::Codex,
                    state: PresenceState::SignedIn,
                    providers: Vec::new(),
                }],
                SystemTime::now(),
            )
            .await
            .unwrap();
    }

    async fn api_key(&self) {
        self.ok(
            "organization_key.set",
            json!({ "harness": "codex", "api_key": FAKE_KEY }),
        )
        .await;
    }

    /// The worker's commands of this kind not acknowledged yet, oldest first.
    async fn unacked(&self, worker: &Worker, kind: &str) -> Vec<Uuid> {
        sqlx::query_scalar(
            "SELECT id FROM worker_command WHERE worker_id = $1 AND acked_at IS NULL \
             AND payload->>'kind' = $2 ORDER BY created_at, id",
        )
        .bind(worker.id.uuid())
        .bind(kind)
        .fetch_all(self.test.database().pool())
        .await
        .unwrap()
    }

    /// The worker acknowledges its checkpoint commands: the checkpoints are stored.
    async fn checkpointed(&self, worker: &Worker) {
        let ids: Vec<String> = self
            .unacked(worker, "checkpoint_workspace")
            .await
            .iter()
            .map(Uuid::to_string)
            .collect();
        assert!(!ids.is_empty(), "the source was asked for a checkpoint");
        let credential = self
            .test
            .database()
            .credential(worker.id)
            .await
            .unwrap()
            .unwrap();
        self.test
            .platform
            .runs()
            .acknowledged(&credential, &ids)
            .await
            .unwrap();
    }

    /// The runs the worker was told to drop at once, without an end report.
    async fn fenced(&self, worker: &Worker) -> Vec<String> {
        let runs: Vec<Uuid> = sqlx::query_scalar(
            "SELECT run_id FROM worker_command WHERE worker_id = $1 \
             AND payload->>'kind' = 'cancel' AND payload->>'reason' = 'fenced' \
             ORDER BY created_at, id",
        )
        .bind(worker.id.uuid())
        .fetch_all(self.test.database().pool())
        .await
        .unwrap();
        runs.into_iter()
            .map(|run| RunId::from_uuid(run).to_string())
            .collect()
    }

    /// The worker that holds the issue's workspace now.
    async fn holder(&self, issue: &str) -> Option<WorkerId> {
        let issue: IssueId = issue.parse().unwrap();
        sqlx::query_scalar::<_, Option<Uuid>>("SELECT worker_id FROM workspace WHERE issue_id = $1")
            .bind(issue.uuid())
            .fetch_optional(self.test.database().pool())
            .await
            .unwrap()
            .flatten()
            .map(WorkerId::from_uuid)
    }

    /// How many attempts the issue's runs have had.
    async fn attempts(&self, issue: &str) -> i64 {
        let issue: IssueId = issue.parse().unwrap();
        sqlx::query_scalar(
            "SELECT count(*) FROM run_attempt a JOIN run r ON r.id = a.run_id WHERE r.issue_id = $1",
        )
        .bind(issue.uuid())
        .fetch_one(self.test.database().pool())
        .await
        .unwrap()
    }

    async fn relocation(&self, id: &Value) -> Value {
        self.ok("relocation.get", json!({ "relocation_id": id }))
            .await
    }

    async fn sql(&self, sql: &str, id: Uuid) {
        sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()))
            .bind(id)
            .execute(self.test.database().pool())
            .await
            .unwrap();
    }
}

fn causes(plan: &Value) -> Vec<String> {
    plan["blocking"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["cause"].as_str().unwrap().to_owned())
        .collect()
}

fn uuid_of(value: &Value) -> Uuid {
    let (_, hex) = value.as_str().unwrap().split_once('_').unwrap();
    Uuid::parse_str(hex).unwrap()
}

/// US-22.1: the preflight names a target without a credential for the team's harness. The move
/// may start: it waits with an ask, goes on by itself once the target is signed in, and the
/// issue's next run goes to the target. The source keeps its copy of an issue that has not run
/// since the cut-over for SOURCE_COPY_KEPT, then is told to delete it.
#[tokio::test]
async fn us_22_1_a_move_to_a_target_without_a_credential_waits_with_an_ask_and_goes_on_by_itself() {
    let Some(w) = world(None).await else {
        return;
    };
    let laptop = w.worker("laptop", None).await;
    w.sign_in(&laptop).await;
    let team = w
        .team("Builders", json!({ "target_worker_id": laptop.id }))
        .await;
    let issue = w.issue(&team).await;
    w.ran_on(&issue, &laptop).await;
    let server = w.worker("server", None).await;

    let input = json!({ "team_id": team, "target_worker_id": server.id });
    let plan = w.ok("relocation.preflight", input.clone()).await;
    assert_eq!(plan["ready"], false);
    assert_eq!(causes(&plan), vec!["credential_missing"], "{plan}");
    assert_eq!(plan["blocking"][0]["action"], "worker_login.sign_in");
    assert_eq!(plan["blocking"][0]["may_act"], true);
    assert_eq!(plan["issues"][0]["issue_id"], issue.as_str());
    assert_eq!(
        plan["issues"][0]["source_worker_id"],
        laptop.id.to_string().as_str()
    );
    assert_eq!(plan["issues"][0]["source_online"], true);
    assert_eq!(plan["issues"][0]["session"], "resume");
    assert!(!plan["travels"].as_str().unwrap().is_empty());
    assert!(!plan["stays"].as_str().unwrap().is_empty());

    let moving = w.ok("relocation.start", input).await;
    assert_eq!(moving["state"], "waiting_credential", "{moving}");
    assert!(
        moving["detail"]
            .as_str()
            .unwrap()
            .contains("Sign server in")
    );
    let ask = moving["ask_id"].clone();
    assert!(ask.is_string(), "a manual step is asked: {moving}");
    assert_eq!(w.ok("ask.get", json!({ "id": ask })).await["state"], "open");
    w.pass().await;
    let id = moving["id"].clone();
    assert_eq!(w.relocation(&id).await["state"], "waiting_credential");

    w.sign_in(&server).await;
    w.pass().await;
    assert_eq!(
        w.ok("ask.get", json!({ "id": ask })).await["state"],
        "withdrawn",
        "the ask goes once a credential is there"
    );
    w.pass().await;
    let cutting = w.relocation(&id).await;
    assert_eq!(cutting["state"], "cutting", "{cutting}");
    w.checkpointed(&laptop).await;
    w.pass().await;
    let done = w.relocation(&id).await;
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(done["issues"][0]["state"], "moved");
    assert_eq!(done["issues"][0]["source_copy"], "kept");
    let moved = w.ok("team.get", json!({ "team_id": team })).await;
    assert_eq!(moved["target_worker_id"], server.id.to_string().as_str());

    w.pass().await;
    assert!(
        w.unacked(&laptop, "destroy_workspace").await.is_empty(),
        "the source keeps its copy while the issue has not run on the target"
    );
    age_cut(
        &w,
        &id,
        &format!("{} hours", SOURCE_COPY_KEPT.whole_hours() + 1),
    )
    .await;
    w.pass().await;
    assert_eq!(
        w.relocation(&id).await["issues"][0]["source_copy"],
        "released"
    );
    assert_eq!(w.unacked(&laptop, "destroy_workspace").await.len(), 1);

    w.ok(
        "comment.add",
        json!({ "issue": issue, "body": "Carry on." }),
    )
    .await;
    w.pass().await;
    assert_eq!(
        w.placed_on(&issue).await,
        Some(server.id),
        "the next run goes there"
    );
    w.test.drop().await;
}

/// US-22.2: the cut-over stops the running run with a moving hold that cannot be released by
/// hand, checkpoints the workspace on its source, and resumes the run on the target in the same
/// session, from that checkpoint. Once the target has restored the issue, the source is told to
/// delete its copy.
#[tokio::test]
async fn us_22_2_the_cut_over_resumes_the_run_on_the_target_in_the_same_session() {
    let Some(w) = world(None).await else {
        return;
    };
    w.api_key().await;
    let laptop = w.worker("laptop", None).await;
    let team = w
        .team("Builders", json!({ "target_worker_id": laptop.id }))
        .await;
    let issue = w.issue(&team).await;
    w.pass().await;
    assert_eq!(w.placed_on(&issue).await, Some(laptop.id));
    let first = w.run(&issue).await;
    w.report(&first, RunReport::Running).await;
    let before = w.ok("issue.session", json!({ "issue": issue })).await;
    assert_eq!(before["sessions"].as_array().unwrap().len(), 1);
    let server = w.worker("server", None).await;

    let input = json!({ "team_id": team, "target_worker_id": server.id });
    let plan = w.ok("relocation.preflight", input.clone()).await;
    assert_eq!(plan["ready"], true, "{plan}");
    assert_eq!(plan["issues"][0]["run_id"], first["id"]);
    let moving = w.ok("relocation.start", input).await;
    assert_eq!(moving["state"], "prefetching");
    let id = moving["id"].clone();

    w.pass().await;
    let cutting = w.relocation(&id).await;
    assert_eq!(cutting["state"], "cutting", "{cutting}");
    assert_eq!(cutting["issues"][0]["run_id"], first["id"]);
    assert_eq!(
        w.run(&issue).await["stop_reason"],
        "moving",
        "the run is stopped for the move"
    );
    assert_eq!(w.unacked(&laptop, "cancel").await.len(), 1);
    let refused = w
        .try_call(
            &w.admin(),
            "hold.release",
            json!({ "hold_id": cutting["hold_id"] }),
        )
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Conflict);

    w.report(
        &first,
        RunReport::Ended {
            failure: None,
            note: None,
        },
    )
    .await;
    let issue_id: IssueId = issue.parse().unwrap();
    let checkpoint = w
        .test
        .checkpoint_fixture(&w.org, issue_id, laptop.id, None)
        .await;
    w.pass().await;
    assert_eq!(
        w.relocation(&id).await["state"],
        "cutting",
        "the cut-over waits for the source's checkpoint"
    );
    w.checkpointed(&laptop).await;
    w.pass().await;
    let done = w.relocation(&id).await;
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(
        done["issues"][0]["checkpoint_id"],
        checkpoint.to_string().as_str()
    );
    assert!(done["missing"].is_null());

    w.pass().await;
    assert_eq!(w.placed_on(&issue).await, Some(server.id));
    let second = w.run(&issue).await;
    w.report(&second, RunReport::Running).await;
    let after = w.ok("issue.session", json!({ "issue": issue })).await;
    assert_eq!(
        after["sessions"][0]["id"], before["sessions"][0]["id"],
        "the same session continues"
    );
    assert_eq!(after["sessions"].as_array().unwrap().len(), 1);
    let restored = w.relocation(&id).await;
    assert!(
        restored["issues"][0]["restored_at"].is_string(),
        "{restored}"
    );

    w.pass().await;
    assert_eq!(
        w.relocation(&id).await["issues"][0]["source_copy"],
        "released"
    );
    assert_eq!(w.unacked(&laptop, "destroy_workspace").await.len(), 1);
    w.test.drop().await;
}

/// US-22.2: a move off a worker that is away goes from the platform's copies, and says what
/// they lack.
#[tokio::test]
async fn us_22_2_a_move_off_a_worker_that_is_away_takes_its_last_checkpoint() {
    let Some(w) = world(None).await else {
        return;
    };
    w.api_key().await;
    let laptop = w.worker("laptop", None).await;
    let team = w
        .team("Builders", json!({ "target_worker_id": laptop.id }))
        .await;
    let issue = w.issue(&team).await;
    w.ran_on(&issue, &laptop).await;
    let checkpoint = w
        .test
        .checkpoint_fixture(&w.org, issue.parse().unwrap(), laptop.id, None)
        .await;
    let credential = w
        .test
        .database()
        .credential(laptop.id)
        .await
        .unwrap()
        .unwrap();
    w.test
        .database()
        .disconnected(&credential, laptop.connection, SystemTime::now())
        .await
        .unwrap();
    let server = w.worker("server", None).await;

    let input = json!({ "team_id": team, "target_worker_id": server.id });
    let plan = w.ok("relocation.preflight", input.clone()).await;
    assert_eq!(plan["ready"], true, "{plan}");
    assert_eq!(plan["issues"][0]["source_online"], false);
    assert_eq!(
        plan["issues"][0]["checkpoint"]["checkpoint_id"],
        checkpoint.to_string().as_str()
    );
    let id = w.ok("relocation.start", input).await["id"].clone();
    w.pass().await;
    let done = w.relocation(&id).await;
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(
        done["issues"][0]["checkpoint_id"],
        checkpoint.to_string().as_str()
    );
    assert!(
        done["missing"].as_str().unwrap().contains("was away"),
        "{done}"
    );
    w.test.drop().await;
}

/// US-12.4: the action an away worker's statement carries goes through while that worker is
/// away. A team pinned to a worker that is not connected is moved to another worker, with an
/// issue the away worker holds and one that never ran, and each run then starts on the target
/// by itself.
#[tokio::test]
async fn us_12_4_a_team_pinned_to_a_worker_that_is_away_is_moved_and_its_runs_start() {
    let Some(w) = world(None).await else {
        return;
    };
    w.api_key().await;
    let laptop = w.worker("laptop", None).await;
    let team = w
        .team("Builders", json!({ "target_worker_id": laptop.id }))
        .await;
    let held = w.issue(&team).await;
    w.ran_on(&held, &laptop).await;
    w.test
        .checkpoint_fixture(&w.org, held.parse().unwrap(), laptop.id, None)
        .await;
    let credential = w
        .test
        .database()
        .credential(laptop.id)
        .await
        .unwrap()
        .unwrap();
    w.test
        .database()
        .disconnected(&credential, laptop.connection, SystemTime::now())
        .await
        .unwrap();
    let server = w.worker("server", None).await;
    w.ok("comment.add", json!({ "issue": held, "body": "Carry on." }))
        .await;
    let fresh = w.issue(&team).await;
    w.pass().await;
    for issue in [&held, &fresh] {
        let line = w.ok("issue.get", json!({ "issue": issue })).await["cannot_run"].clone();
        assert_eq!(line["cause"], "worker_offline", "{line}");
        assert_eq!(line["action"], "relocation.start", "{line}");
        assert_eq!(line["may_act"], true, "{line}");
        let text = line["text"].as_str().unwrap();
        assert!(
            text.contains("the run starts when it is back"),
            "the statement still says the run starts by itself: {line}"
        );
    }
    assert_eq!(w.attempts(&held).await, 1, "nothing ran while it was away");
    assert_eq!(w.attempts(&fresh).await, 0, "nothing ran while it was away");

    let id = w
        .ok(
            "relocation.start",
            json!({ "team_id": team, "target_worker_id": server.id }),
        )
        .await["id"]
        .clone();
    w.pass().await;
    let done = w.relocation(&id).await;
    assert_eq!(
        done["state"], "done",
        "the move goes through with its source away: {done}"
    );
    // The cut-over ended the run that waited for the away worker before it started; the move
    // gives its issue a resume trigger, so nobody has to start it again.
    let runs = w.runs(&held).await;
    assert!(
        runs.iter().any(|run| run["outcome_detail"] == "moving"),
        "{runs:?}"
    );
    for issue in [&fresh, &held] {
        w.ran_on(issue, &server).await;
        let seen = w.ok("issue.get", json!({ "issue": issue })).await;
        assert!(seen["cannot_run"].is_null(), "{seen}");
    }
    assert_eq!(w.attempts(&held).await, 2);
    assert_eq!(w.attempts(&fresh).await, 1);
    w.test.drop().await;
}

/// US-22.2: a connected source that does not checkpoint in time lets the move go on with the
/// issue's last checkpoint, but it may hold newer work. Its copy then stays for the whole
/// retention even after the target restored the issue, the move says until when, and a late
/// checkpoint from it is kept as a leftover; another worker's is refused.
#[tokio::test]
async fn us_22_2_a_source_that_does_not_checkpoint_in_time_keeps_its_copy_for_the_whole_retention()
{
    let Some(w) = world(None).await else {
        return;
    };
    w.api_key().await;
    let laptop = w.worker("laptop", None).await;
    let team = w
        .team("Builders", json!({ "target_worker_id": laptop.id }))
        .await;
    let issue = w.issue(&team).await;
    w.ran_on(&issue, &laptop).await;
    let server = w.worker("server", None).await;
    let id = w
        .ok(
            "relocation.start",
            json!({ "team_id": team, "target_worker_id": server.id }),
        )
        .await["id"]
        .clone();
    w.pass().await;
    assert_eq!(w.relocation(&id).await["state"], "cutting");
    w.sql(
        "UPDATE worker_command SET created_at = now() - interval '11 minutes' \
         WHERE worker_id = $1 AND payload->>'kind' = 'checkpoint_workspace'",
        laptop.id.uuid(),
    )
    .await;
    w.pass().await;
    let done = w.relocation(&id).await;
    assert_eq!(done["state"], "done", "{done}");
    let missing = done["missing"].as_str().unwrap();
    assert!(
        missing.contains("did not checkpoint it in time"),
        "{missing}"
    );
    assert!(
        missing.contains("Newer work may still be on laptop"),
        "{missing}"
    );
    assert_eq!(done["issues"][0]["source_newer"], true);
    assert!(done["issues"][0]["source_kept_until"].is_string(), "{done}");

    w.ok(
        "comment.add",
        json!({ "issue": issue, "body": "Carry on." }),
    )
    .await;
    w.pass().await;
    assert_eq!(w.placed_on(&issue).await, Some(server.id));
    w.report(&w.run(&issue).await, RunReport::Running).await;
    w.pass().await;
    let restored = w.relocation(&id).await;
    assert!(
        restored["issues"][0]["restored_at"].is_string(),
        "{restored}"
    );
    assert_eq!(
        restored["issues"][0]["source_copy"], "kept",
        "the target restored the issue, but the source may hold newer work"
    );
    assert!(w.unacked(&laptop, "destroy_workspace").await.is_empty());

    let sessions = w.test.platform.sessions().unwrap();
    let issue_id: IssueId = issue.parse().unwrap();
    let late = Checkpoint {
        workspace_id: issue_id,
        run_id: None,
        attempt: 0,
        kind: CheckpointKind::Manual,
        base_ref: String::new(),
        tree_id: "late".to_owned(),
        bundle_hash: BlobHash::digest(b"late"),
        chunks: Vec::new(),
        size: 0,
        skipped: Vec::new(),
        base: None,
        git_operation: None,
    };
    let db = w.test.database();
    let stored = sessions
        .accept_checkpoint(&db.credential(laptop.id).await.unwrap().unwrap(), &late)
        .await
        .unwrap();
    assert_eq!(
        stored.checkpoint.kind,
        CheckpointKind::Leftover,
        "the source's late move checkpoint is kept beside the issue's checkpoints"
    );
    let other = w.worker("other", None).await;
    assert!(matches!(
        sessions
            .accept_checkpoint(&db.credential(other.id).await.unwrap().unwrap(), &late)
            .await,
        Err(SyncError::Stale)
    ));

    age_cut(
        &w,
        &id,
        &format!("{} hours", SOURCE_COPY_KEPT.whole_hours() + 1),
    )
    .await;
    w.pass().await;
    assert_eq!(
        w.relocation(&id).await["issues"][0]["source_copy"],
        "released"
    );
    assert_eq!(w.unacked(&laptop, "destroy_workspace").await.len(), 1);
    w.test.drop().await;
}

/// The target must be a worker the placement rules let the team use, and another member's
/// personal worker is a target only for its owner, or an owner or admin. Only owners, admins,
/// and the member responsible for the team move its work.
#[tokio::test]
async fn a_target_must_be_one_the_team_may_use_and_a_personal_one_only_for_its_owner_or_a_manager()
{
    let Some(w) = world(None).await else {
        return;
    };
    w.api_key().await;
    let responsible = w.member("responsible@example.test").await;
    let other = w.member("other@example.test").await;
    let team = w
        .team(
            "Builders",
            json!({ "responsible_member_id": responsible.member_id() }),
        )
        .await;
    w.issue(&team).await;

    let input = json!({ "team_id": team, "target_pool": "nowhere" });
    let plan = w.ok("relocation.preflight", input.clone()).await;
    assert_eq!(causes(&plan), vec!["no_worker"], "{plan}");
    let refused = w
        .try_call(&w.admin(), "relocation.start", input)
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Conflict);
    assert!(refused.to_string().contains("no_worker"), "{refused}");

    let personal = w.worker("admin-laptop", None).await;
    let own = |member: &Principal| {
        format!(
            "UPDATE worker SET owner_member_id = '{}' WHERE id = $1",
            member.member_id().uuid()
        )
    };
    w.sql(&own(&w.admin()), personal.id.uuid()).await;
    let input = json!({ "team_id": team, "target_worker_id": personal.id });
    let plan = w
        .call(&responsible, "relocation.preflight", input.clone())
        .await;
    assert_eq!(causes(&plan), vec!["personal_worker"], "{plan}");
    let refused = w
        .try_call(&responsible, "relocation.start", input.clone())
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Conflict);
    assert!(refused.to_string().contains("personal_worker"), "{refused}");
    let plan = w.ok("relocation.preflight", input.clone()).await;
    assert_eq!(plan["ready"], true, "its owner moves there: {plan}");

    w.sql(&own(&responsible), personal.id.uuid()).await;
    let plan = w
        .call(&responsible, "relocation.preflight", input.clone())
        .await;
    assert_eq!(
        causes(&plan),
        vec!["no_worker"],
        "a personal worker takes only its owner's runs, and the issue's are the admin's: {plan}"
    );
    let denied = w
        .try_call(&other, "relocation.preflight", input)
        .await
        .unwrap_err();
    assert_eq!(denied.code, ErrorCode::Forbidden);
    w.test.drop().await;
}

/// A checkout in the middle of a rebase keeps its issue from moving; the checkpoint names it.
#[tokio::test]
async fn a_checkout_in_the_middle_of_a_rebase_keeps_its_issue_from_moving() {
    let Some(w) = world(None).await else {
        return;
    };
    w.api_key().await;
    let laptop = w.worker("laptop", None).await;
    let team = w
        .team("Builders", json!({ "target_worker_id": laptop.id }))
        .await;
    let issue = w.issue(&team).await;
    w.ran_on(&issue, &laptop).await;
    w.test
        .checkpoint_fixture(&w.org, issue.parse().unwrap(), laptop.id, Some("rebase"))
        .await;
    let server = w.worker("server", None).await;
    let input = json!({ "issue": issue, "target_worker_id": server.id });
    let plan = w.ok("relocation.preflight", input.clone()).await;
    assert_eq!(causes(&plan), vec!["git_operation"], "{plan}");
    assert_eq!(plan["blocking"][0]["issue_id"], issue.as_str());
    assert!(
        plan["blocking"][0]["text"]
            .as_str()
            .unwrap()
            .contains("rebase")
    );
    assert_eq!(plan["issues"][0]["checkpoint"]["git_operation"], "rebase");
    let refused = w
        .try_call(&w.admin(), "relocation.start", input)
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Conflict);
    w.test.drop().await;
}

/// One move at a time per team; relocation.cancel ends a move that waits and withdraws its
/// ask. A cut-over that has begun is not cancelled.
#[tokio::test]
async fn a_waiting_move_is_cancelled_and_its_ask_withdrawn() {
    let Some(w) = world(None).await else {
        return;
    };
    let laptop = w.worker("laptop", None).await;
    w.sign_in(&laptop).await;
    let team = w
        .team("Builders", json!({ "target_worker_id": laptop.id }))
        .await;
    let issue = w.issue(&team).await;
    w.ran_on(&issue, &laptop).await;
    let server = w.worker("server", None).await;
    let input = json!({ "team_id": team, "target_worker_id": server.id });
    let moving = w.ok("relocation.start", input.clone()).await;
    assert_eq!(moving["state"], "waiting_credential");

    let again = w
        .try_call(&w.admin(), "relocation.start", input.clone())
        .await
        .unwrap_err();
    assert_eq!(again.code, ErrorCode::Conflict);
    assert!(again.to_string().contains("already_moving"), "{again}");

    let cancelled = w
        .ok(
            "relocation.cancel",
            json!({ "relocation_id": moving["id"] }),
        )
        .await;
    assert_eq!(cancelled["state"], "cancelled");
    assert!(cancelled["finished_at"].is_string(), "{cancelled}");
    assert_eq!(
        w.ok("ask.get", json!({ "id": moving["ask_id"] })).await["state"],
        "withdrawn"
    );
    w.pass().await;
    assert_eq!(w.relocation(&moving["id"]).await["state"], "cancelled");
    let listed = w.ok("relocation.list", json!({ "team_id": team })).await;
    assert_eq!(listed["items"].as_array().unwrap().len(), 1);

    w.api_key().await;
    let moving = w.ok("relocation.start", input).await;
    assert_eq!(moving["state"], "prefetching", "a new move may start");
    w.pass().await;
    let refused = w
        .try_call(
            &w.admin(),
            "relocation.cancel",
            json!({ "relocation_id": moving["id"] }),
        )
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Conflict, "the cut-over has begun");
    w.test.drop().await;
}

/// A plain member's token with the workers scope neither starts nor cancels a move of a team
/// that member is not responsible for, named by its real ids; the responsible member's token
/// with the same scope cancels it.
#[tokio::test]
async fn a_members_token_moves_only_the_work_of_a_team_that_member_is_responsible_for() {
    let Some(w) = world(None).await else {
        return;
    };
    let responsible = w.member("responsible@example.test").await;
    let other = w.member("other@example.test").await;
    let laptop = w.worker("laptop", None).await;
    w.sign_in(&laptop).await;
    let team = w
        .team(
            "Builders",
            json!({ "responsible_member_id": responsible.member_id(), "target_worker_id": laptop.id }),
        )
        .await;
    let issue = w.issue(&team).await;
    w.ran_on(&issue, &laptop).await;
    let server = w.worker("server", None).await;
    let token = |principal: &Principal| Caller {
        principal: principal.clone(),
        grant: Grant::Token {
            id: ApiTokenId::new(),
            audiences: vec![Audience::Api],
            scopes: vec!["workers".to_owned(), "read".to_owned()],
            expires_at: (time::OffsetDateTime::now_utc() + time::Duration::days(1)).into(),
        },
    };
    let call = |caller: Caller, name: &'static str, input: Value| {
        let platform = &w.test.platform;
        async move { platform.call_as(&caller, Via::Api, name, input).await }
    };

    for input in [
        json!({ "team_id": team, "target_worker_id": server.id }),
        json!({ "issue": issue, "target_worker_id": server.id }),
    ] {
        let refused = call(token(&other), "relocation.start", input.clone())
            .await
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::Forbidden, "{input}: {refused}");
        assert!(refused.to_string().contains("responsible"), "{refused}");
    }

    let moving = w
        .ok(
            "relocation.start",
            json!({ "team_id": team, "target_worker_id": server.id }),
        )
        .await;
    assert_eq!(moving["state"], "waiting_credential");
    let cancel = json!({ "relocation_id": moving["id"] });
    let refused = call(token(&other), "relocation.cancel", cancel.clone())
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Forbidden, "{refused}");
    assert_eq!(
        w.relocation(&moving["id"]).await["state"],
        "waiting_credential",
        "the refused cancel changed nothing"
    );
    let cancelled = call(token(&responsible), "relocation.cancel", cancel)
        .await
        .unwrap();
    assert_eq!(cancelled["state"], "cancelled");
    w.test.drop().await;
}

/// An issue moved on its own keeps its target, shown on the issue, when it is closed; it loses
/// it when it is reassigned to another team.
#[tokio::test]
async fn an_issue_target_stays_on_close_and_goes_on_reassignment() {
    let Some(w) = world(None).await else {
        return;
    };
    w.api_key().await;
    let laptop = w.worker("laptop", None).await;
    let team = w
        .team("Builders", json!({ "target_worker_id": laptop.id }))
        .await;
    let other = w
        .team("Others", json!({ "target_worker_id": laptop.id }))
        .await;
    let issue = w.issue(&team).await;
    w.ran_on(&issue, &laptop).await;
    assert!(w.ok("issue.get", json!({ "issue": issue })).await["target"].is_null());
    let server = w.worker("server", None).await;
    let id = w
        .ok(
            "relocation.start",
            json!({ "issue": issue, "target_worker_id": server.id }),
        )
        .await["id"]
        .clone();
    w.pass().await;
    w.checkpointed(&laptop).await;
    w.pass().await;
    assert_eq!(w.relocation(&id).await["state"], "done");
    let target = json!({ "worker_id": server.id, "pool": null });
    assert_eq!(
        w.ok("issue.get", json!({ "issue": issue })).await["target"],
        target
    );
    assert_eq!(
        w.ok("team.get", json!({ "team_id": team })).await["target_worker_id"],
        laptop.id.to_string().as_str(),
        "only the issue moved"
    );
    let listed = w.ok("issue.list", json!({ "project_id": w.project })).await;
    let row = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == issue.as_str())
        .unwrap()
        .clone();
    assert_eq!(row["target"], target);

    w.ok("issue.update", json!({ "issue": issue, "status": "done" }))
        .await;
    assert_eq!(
        w.ok("issue.get", json!({ "issue": issue })).await["target"],
        target,
        "closing keeps it"
    );
    w.ok("issue.update", json!({ "issue": issue, "status": "todo" }))
        .await;
    w.ok("issue.assign", json!({ "issue": issue, "team_id": other }))
        .await;
    assert!(
        w.ok("issue.get", json!({ "issue": issue })).await["target"].is_null(),
        "another team's issue follows that team"
    );
    w.test.drop().await;
}

/// A move to a pool sets the pool as the team's target; the placement rules then choose a
/// worker of it for each run.
#[tokio::test]
async fn a_team_moves_to_a_pool() {
    let Some(w) = world(None).await else {
        return;
    };
    w.api_key().await;
    let laptop = w.worker("laptop", None).await;
    let team = w
        .team("Builders", json!({ "target_worker_id": laptop.id }))
        .await;
    let issue = w.issue(&team).await;
    w.ran_on(&issue, &laptop).await;
    let first = w.worker("linux-1", Some("linux")).await;
    let second = w.worker("linux-2", Some("linux")).await;

    let input = json!({ "team_id": team, "target_pool": "linux" });
    let plan = w.ok("relocation.preflight", input.clone()).await;
    assert_eq!(plan["ready"], true, "{plan}");
    assert!(plan["repositories"].is_null());
    let id = w.ok("relocation.start", input).await["id"].clone();
    w.pass().await;
    w.checkpointed(&laptop).await;
    w.pass().await;
    let done = w.relocation(&id).await;
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(done["target_pool"], "linux");
    let moved = w.ok("team.get", json!({ "team_id": team })).await;
    assert_eq!(moved["target_pool"], "linux");
    assert!(moved["target_worker_id"].is_null());

    w.ok(
        "comment.add",
        json!({ "issue": issue, "body": "Carry on." }),
    )
    .await;
    w.pass().await;
    let placed = w.placed_on(&issue).await.unwrap();
    assert!(placed == first.id || placed == second.id, "{placed}");
    w.test.drop().await;
}

/// Starts the team's move from `from` to `to` and lets it cut over on the issue's last
/// checkpoint, as when `from` does not checkpoint in time. Returns the move's id.
async fn moved_on_its_last_checkpoint(w: &World, team: &str, from: &Worker, to: &Worker) -> Value {
    let id = w
        .ok(
            "relocation.start",
            json!({ "team_id": team, "target_worker_id": to.id }),
        )
        .await["id"]
        .clone();
    w.pass().await;
    assert_eq!(w.relocation(&id).await["state"], "cutting");
    w.sql(
        "UPDATE worker_command SET created_at = now() - interval '11 minutes' \
         WHERE worker_id = $1 AND payload->>'kind' = 'checkpoint_workspace'",
        from.id.uuid(),
    )
    .await;
    w.pass().await;
    let done = w.relocation(&id).await;
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(done["issues"][0]["source_newer"], true, "{done}");
    id
}

/// A comment wakes the issue, and its run goes to `worker` and ends there.
async fn ran_again_on(w: &World, issue: &str, worker: &Worker) {
    w.ok(
        "comment.add",
        json!({ "issue": issue, "body": "Carry on." }),
    )
    .await;
    w.ran_on(issue, worker).await;
}

/// Moves the move's cut-over `by` into the past, and every run attempt made before it with it,
/// so what ran after the cut-over still did.
async fn age_cut(w: &World, id: &Value, by: &str) {
    w.sql(
        &format!(
            "UPDATE run_attempt SET created_at = created_at - interval '{by}' \
             WHERE created_at <= (SELECT cut_at FROM relocation WHERE id = $1)"
        ),
        uuid_of(id),
    )
    .await;
    w.sql(
        &format!("UPDATE relocation SET cut_at = cut_at - interval '{by}' WHERE id = $1"),
        uuid_of(id),
    )
    .await;
}

/// An older move's retention never deletes the copy a later move keeps: the work went from the
/// laptop to the server and back, then left the laptop again on its last checkpoint. When the
/// first move's 7 days are up, what the laptop holds is the third move's copy, which may hold
/// newer work; it goes only when the third move's own time is up.
#[tokio::test]
async fn an_older_moves_retention_never_deletes_the_copy_a_later_move_keeps() {
    let Some(w) = world(None).await else {
        return;
    };
    w.api_key().await;
    let laptop = w.worker("laptop", None).await;
    let server = w.worker("server", None).await;
    let team = w
        .team("Builders", json!({ "target_worker_id": laptop.id }))
        .await;
    let issue = w.issue(&team).await;
    w.ran_on(&issue, &laptop).await;

    let first = moved_on_its_last_checkpoint(&w, &team, &laptop, &server).await;
    ran_again_on(&w, &issue, &server).await;
    moved_on_its_last_checkpoint(&w, &team, &server, &laptop).await;
    ran_again_on(&w, &issue, &laptop).await;
    let third = moved_on_its_last_checkpoint(&w, &team, &laptop, &server).await;

    let retention = format!("{} hours", SOURCE_COPY_KEPT.whole_hours() + 1);
    age_cut(&w, &first, &retention).await;
    w.pass().await;
    assert!(
        w.unacked(&laptop, "destroy_workspace").await.is_empty(),
        "the laptop's copy is the third move's"
    );
    assert_eq!(
        w.relocation(&first).await["issues"][0]["source_copy"],
        "handed_over"
    );
    assert_eq!(
        w.relocation(&third).await["issues"][0]["source_copy"],
        "kept"
    );

    age_cut(&w, &third, &retention).await;
    w.pass().await;
    assert_eq!(
        w.unacked(&laptop, "destroy_workspace").await.len(),
        1,
        "the third move's own time is up"
    );
    assert_eq!(
        w.relocation(&third).await["issues"][0]["source_copy"],
        "released"
    );
    w.test.drop().await;
}

/// The target is checked again before the cut-over: one that no longer passes fails the move
/// without the hold, the run goes on where it is, and the move says why.
#[tokio::test]
async fn a_target_that_stops_passing_before_the_cut_over_fails_the_move_and_stops_nothing() {
    let Some(w) = world(None).await else {
        return;
    };
    w.api_key().await;
    let laptop = w.worker("laptop", None).await;
    let team = w
        .team("Builders", json!({ "target_worker_id": laptop.id }))
        .await;
    let issue = w.issue(&team).await;
    w.pass().await;
    let run = w.run(&issue).await;
    w.report(&run, RunReport::Running).await;
    let server = w.worker("server", None).await;
    let moving = w
        .ok(
            "relocation.start",
            json!({ "team_id": team, "target_worker_id": server.id }),
        )
        .await;
    assert_eq!(moving["state"], "prefetching");

    let credential = w
        .test
        .database()
        .credential(server.id)
        .await
        .unwrap()
        .unwrap();
    w.test
        .database()
        .set_capabilities(
            &credential,
            server.connection,
            Capabilities {
                harnesses: Vec::new(),
                max_attempts: Some(4),
            },
            SystemTime::now(),
        )
        .await
        .unwrap();
    w.pass().await;
    let failed = w.relocation(&moving["id"]).await;
    assert_eq!(failed["state"], "failed", "{failed}");
    assert!(failed["hold_id"].is_null(), "no hold was placed: {failed}");
    assert!(
        failed["detail"]
            .as_str()
            .unwrap()
            .contains("does not offer codex"),
        "{failed}"
    );
    assert_eq!(w.run(&issue).await["state"], "running", "the run goes on");
    w.test.drop().await;
}

/// A connected source that does not end its stopped run in time does not hold the cut-over
/// forever: after the bound the attempt is lost, the issue moves with its last checkpoint, and
/// the source keeps its copy for the whole retention. Until then, the refusals say what a
/// person can do.
#[tokio::test]
async fn a_source_that_does_not_end_its_run_in_time_is_passed_by_the_cut_over() {
    let Some(w) = world(None).await else {
        return;
    };
    w.api_key().await;
    let laptop = w.worker("laptop", None).await;
    let team = w
        .team("Builders", json!({ "target_worker_id": laptop.id }))
        .await;
    let issue = w.issue(&team).await;
    w.pass().await;
    let first = w.run(&issue).await;
    w.report(&first, RunReport::Running).await;
    let server = w.worker("server", None).await;
    let id = w
        .ok(
            "relocation.start",
            json!({ "team_id": team, "target_worker_id": server.id }),
        )
        .await["id"]
        .clone();
    w.pass().await;
    let cutting = w.relocation(&id).await;
    assert_eq!(cutting["state"], "cutting");
    let release = w
        .try_call(
            &w.admin(),
            "hold.release",
            json!({ "hold_id": cutting["hold_id"] }),
        )
        .await
        .unwrap_err();
    assert!(release.to_string().contains("run.force_end"), "{release}");
    let cancel = w
        .try_call(
            &w.admin(),
            "relocation.cancel",
            json!({ "relocation_id": id }),
        )
        .await
        .unwrap_err();
    assert!(cancel.to_string().contains("run.force_end"), "{cancel}");
    w.pass().await;
    assert_eq!(
        w.relocation(&id).await["state"],
        "cutting",
        "the source is connected and the bound has not passed"
    );
    assert!(w.fenced(&laptop).await.is_empty());

    age_cut(&w, &id, "11 minutes").await;
    w.pass().await;
    assert_eq!(
        w.fenced(&laptop).await,
        vec![first["id"].as_str().unwrap().to_owned()],
        "the source is told at once to drop the attempt the cut-over passed"
    );
    let done = w.relocation(&id).await;
    assert_eq!(done["state"], "done", "{done}");
    assert!(
        done["missing"]
            .as_str()
            .unwrap()
            .contains("did not end its run in time"),
        "{done}"
    );
    assert_eq!(done["issues"][0]["source_newer"], true);
    assert_eq!(done["issues"][0]["source_copy"], "kept");
    assert!(
        w.unacked(&laptop, "checkpoint_workspace").await.is_empty(),
        "the source that did not answer is not asked for a checkpoint"
    );
    let stopped = w
        .runs(&issue)
        .await
        .into_iter()
        .find(|run| run["id"] == first["id"])
        .unwrap();
    assert_eq!(stopped["state"], "ended", "{stopped}");
    w.test.drop().await;
}

/// A move whose step fails keeps a note of it and is tried again, and the rest of the pass goes
/// on: another team's issue is dispatched in the same pass.
#[tokio::test]
async fn a_move_that_fails_its_step_leaves_dispatch_running() {
    let Some(w) = world(None).await else {
        return;
    };
    w.test.platform.stop_backoff_clock();
    w.api_key().await;
    let laptop = w.worker("laptop", None).await;
    let server = w.worker("server", None).await;
    let builders = w
        .team("Builders", json!({ "target_worker_id": laptop.id }))
        .await;
    let id = w
        .ok(
            "relocation.start",
            json!({ "team_id": builders, "target_worker_id": server.id }),
        )
        .await["id"]
        .clone();
    sqlx::query("ALTER TABLE relocation DROP CONSTRAINT relocation_state_check")
        .execute(w.test.database().pool())
        .await
        .unwrap();
    w.sql(
        "UPDATE relocation SET state = 'unknown' WHERE id = $1",
        uuid_of(&id),
    )
    .await;

    let writers = w
        .team("Writers", json!({ "target_worker_id": laptop.id }))
        .await;
    let issue = w.issue(&writers).await;
    w.pass().await;
    assert_eq!(
        w.placed_on(&issue).await,
        Some(laptop.id),
        "dispatch went on"
    );
    let detail: Option<String> = sqlx::query_scalar("SELECT detail FROM relocation WHERE id = $1")
        .bind(uuid_of(&id))
        .fetch_one(w.test.database().pool())
        .await
        .unwrap();
    assert!(
        detail.unwrap().contains("tried again later"),
        "the move says its step failed"
    );

    w.sql(
        "UPDATE relocation SET detail = NULL WHERE id = $1",
        uuid_of(&id),
    )
    .await;
    w.pass().await;
    let detail = async || -> Option<String> {
        sqlx::query_scalar("SELECT detail FROM relocation WHERE id = $1")
            .bind(uuid_of(&id))
            .fetch_one(w.test.database().pool())
            .await
            .unwrap()
    };
    assert_eq!(detail().await, None, "it waits before its next try");
    w.test
        .platform
        .advance_backoff_clock(std::time::Duration::from_secs(2));
    w.pass().await;
    assert!(
        detail().await.unwrap().contains("tried again later"),
        "once its wait is over it is tried again"
    );
    w.test.drop().await;
}

/// A move that is waiting before its next try keeps only its own organization on the short
/// cadence: another organization with no move has none under way.
#[tokio::test]
async fn a_move_waiting_before_its_next_try_does_not_hold_another_organization() {
    let Some(w) = world(None).await else {
        return;
    };
    w.test.platform.stop_backoff_clock();
    w.api_key().await;
    let laptop = w.worker("laptop", None).await;
    let server = w.worker("server", None).await;
    let builders = w
        .team("Builders", json!({ "target_worker_id": laptop.id }))
        .await;
    let id = w
        .ok(
            "relocation.start",
            json!({ "team_id": builders, "target_worker_id": server.id }),
        )
        .await["id"]
        .clone();
    sqlx::query("ALTER TABLE relocation DROP CONSTRAINT relocation_state_check")
        .execute(w.test.database().pool())
        .await
        .unwrap();
    w.sql(
        "UPDATE relocation SET state = 'unknown' WHERE id = $1",
        uuid_of(&id),
    )
    .await;
    let other = w.test.organization("globex", "GLX").await;

    assert!(
        w.test.platform.advance_relocations(w.org.id).await.unwrap(),
        "the failing move is under way"
    );
    assert!(
        w.test.platform.advance_relocations(w.org.id).await.unwrap(),
        "and stays so while it waits"
    );
    assert!(
        !w.test.platform.advance_relocations(other.id).await.unwrap(),
        "the other organization has no move under way"
    );
    w.test.drop().await;
}

/// A move whose step fails keeps its note even when reading the move back for the change feed
/// fails in the database.
#[tokio::test]
async fn a_move_that_fails_its_step_keeps_its_note_when_its_change_cannot_be_read() {
    let Some(w) = world(None).await else {
        return;
    };
    w.api_key().await;
    let laptop = w.worker("laptop", None).await;
    let server = w.worker("server", None).await;
    let builders = w
        .team("Builders", json!({ "target_worker_id": laptop.id }))
        .await;
    let id = w
        .ok(
            "relocation.start",
            json!({ "team_id": builders, "target_worker_id": server.id }),
        )
        .await["id"]
        .clone();
    let pool = w.test.database().pool();
    sqlx::query("ALTER TABLE relocation DROP CONSTRAINT relocation_state_check")
        .execute(pool)
        .await
        .unwrap();
    w.sql(
        "UPDATE relocation SET state = 'unknown' WHERE id = $1",
        uuid_of(&id),
    )
    .await;
    for sql in [
        "CREATE FUNCTION break_reads() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             IF NEW.detail LIKE '%tried again later%' THEN
                 PERFORM set_config('test.broken', 'on', true);
             END IF;
             RETURN NEW;
         END $$",
        "CREATE TRIGGER break_reads AFTER UPDATE ON relocation
         FOR EACH ROW EXECUTE FUNCTION break_reads()",
        "CREATE POLICY broken ON relocation AS RESTRICTIVE FOR SELECT USING (
            CASE WHEN current_setting('test.broken', true) = 'on'
                THEN 1 / (length(id::text) - 36) = 1
                ELSE true END)",
    ] {
        sqlx::query(sql).execute(pool).await.unwrap();
    }

    let under_way = w.test.platform.advance_relocations(w.org.id).await;
    for sql in [
        "DROP POLICY broken ON relocation",
        "DROP TRIGGER break_reads ON relocation",
        "DROP FUNCTION break_reads",
    ] {
        sqlx::query(sql).execute(pool).await.unwrap();
    }
    assert!(under_way.unwrap(), "the move is still under way");
    let detail: Option<String> = sqlx::query_scalar("SELECT detail FROM relocation WHERE id = $1")
        .bind(uuid_of(&id))
        .fetch_one(pool)
        .await
        .unwrap();
    assert!(
        detail.is_some_and(|detail| detail.contains("tried again later")),
        "the move says its step failed"
    );
    w.test.drop().await;
}

/// One live move per issue: once a team's cut-over has taken an issue, a second move of it is
/// refused, whichever team has it now.
#[tokio::test]
async fn an_issue_in_a_move_is_refused_by_a_second_move_after_a_reassignment() {
    let Some(w) = world(None).await else {
        return;
    };
    w.api_key().await;
    let laptop = w.worker("laptop", None).await;
    let team = w
        .team("Builders", json!({ "target_worker_id": laptop.id }))
        .await;
    let issue = w.issue(&team).await;
    w.pass().await;
    w.report(&w.run(&issue).await, RunReport::Running).await;
    let server = w.worker("server", None).await;
    let id = w
        .ok(
            "relocation.start",
            json!({ "team_id": team, "target_worker_id": server.id }),
        )
        .await["id"]
        .clone();
    w.pass().await;
    assert_eq!(w.relocation(&id).await["state"], "cutting");

    let other = w
        .team("Writers", json!({ "target_worker_id": laptop.id }))
        .await;
    w.ok("issue.assign", json!({ "issue": issue, "team_id": other }))
        .await;
    for input in [
        json!({ "issue": issue, "target_worker_id": server.id }),
        json!({ "team_id": other, "target_worker_id": server.id }),
    ] {
        let plan = w.ok("relocation.preflight", input.clone()).await;
        assert!(
            causes(&plan).contains(&"already_moving".to_owned()),
            "{plan}"
        );
        let refused = w
            .try_call(&w.admin(), "relocation.start", input)
            .await
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::Conflict);
    }
    w.test.drop().await;
}

/// An issue reassigned to another team while a team's cut-over holds it waits for the move,
/// whichever team has it now: nothing starts it while the move is cutting, `issue.assign` is not
/// refused but says why it cannot run, a run that starts afterwards always has a holder, and
/// closing the issue deletes every copy of its workspace.
#[tokio::test]
async fn an_issue_reassigned_during_a_cut_over_waits_for_the_move_and_its_copies_go_on_close() {
    let Some(w) = world(None).await else {
        return;
    };
    w.api_key().await;
    let laptop = w.worker("laptop", None).await;
    let server = w.worker("server", None).await;
    let builders = w
        .team("Builders", json!({ "target_worker_id": laptop.id }))
        .await;
    let writers = w
        .team("Writers", json!({ "target_worker_id": laptop.id }))
        .await;
    let issue = w.issue(&builders).await;
    w.pass().await;
    let first = w.run(&issue).await;
    w.report(&first, RunReport::Running).await;
    let id = w
        .ok(
            "relocation.start",
            json!({ "team_id": builders, "target_worker_id": server.id }),
        )
        .await["id"]
        .clone();
    w.pass().await;
    assert_eq!(w.relocation(&id).await["state"], "cutting");

    let assigned = w
        .ok(
            "issue.assign",
            json!({ "issue": issue, "team_id": writers }),
        )
        .await;
    assert_eq!(
        assigned["cannot_run"]["hold_reason"], "moving",
        "{assigned}"
    );
    w.report(
        &first,
        RunReport::Ended {
            failure: None,
            note: None,
        },
    )
    .await;
    w.pass().await;
    w.pass().await;
    assert_eq!(w.relocation(&id).await["state"], "cutting");
    assert_eq!(
        w.attempts(&issue).await,
        1,
        "nothing starts it while it is cut over"
    );

    w.checkpointed(&laptop).await;
    w.pass().await;
    let done = w.relocation(&id).await;
    assert_eq!(done["state"], "done", "{done}");
    w.pass().await;
    assert_eq!(w.attempts(&issue).await, 2);
    assert_eq!(w.placed_on(&issue).await, Some(laptop.id));
    let second = w.run(&issue).await;
    assert_ne!(second["id"], first["id"]);
    w.report(&second, RunReport::Running).await;
    assert_eq!(
        w.holder(&issue).await,
        Some(laptop.id),
        "a running run's workspace has a holder"
    );
    w.report(
        &second,
        RunReport::Ended {
            failure: None,
            note: None,
        },
    )
    .await;

    w.ok("issue.update", json!({ "issue": issue, "status": "done" }))
        .await;
    assert_eq!(w.unacked(&laptop, "destroy_workspace").await.len(), 1);
    assert!(w.unacked(&server, "destroy_workspace").await.is_empty());
    assert_eq!(w.holder(&issue).await, None);
    assert_eq!(
        w.relocation(&id).await["issues"][0]["source_copy"],
        "released"
    );
    w.test.drop().await;
}

/// A copy a run went back to after a move is the issue's ordinary workspace on that worker: the
/// move's retention leaves it, `relocation.get` says it was handed over, and closing the issue
/// deletes it even after the issue left that worker without a move.
#[tokio::test]
async fn a_copy_a_run_went_back_to_is_the_issues_own_and_goes_when_it_closes() {
    let Some(w) = world(None).await else {
        return;
    };
    w.api_key().await;
    let laptop = w.worker("laptop", None).await;
    let server = w.worker("server", None).await;
    let builders = w
        .team("Builders", json!({ "target_worker_id": laptop.id }))
        .await;
    let writers = w
        .team("Writers", json!({ "target_worker_id": laptop.id }))
        .await;
    let issue = w.issue(&builders).await;
    w.ran_on(&issue, &laptop).await;
    let first = moved_on_its_last_checkpoint(&w, &builders, &laptop, &server).await;

    w.ok(
        "issue.assign",
        json!({ "issue": issue, "team_id": writers }),
    )
    .await;
    ran_again_on(&w, &issue, &laptop).await;
    w.ok(
        "issue.assign",
        json!({ "issue": issue, "team_id": builders }),
    )
    .await;
    ran_again_on(&w, &issue, &server).await;

    let retention = format!("{} hours", SOURCE_COPY_KEPT.whole_hours() + 1);
    age_cut(&w, &first, &retention).await;
    w.pass().await;
    assert!(w.unacked(&laptop, "destroy_workspace").await.is_empty());
    assert_eq!(
        w.relocation(&first).await["issues"][0]["source_copy"],
        "handed_over"
    );

    w.ok("issue.update", json!({ "issue": issue, "status": "done" }))
        .await;
    assert_eq!(
        w.unacked(&laptop, "destroy_workspace").await.len(),
        1,
        "the copy left on the laptop goes with the issue"
    );
    assert_eq!(w.unacked(&server, "destroy_workspace").await.len(), 1);
    assert_eq!(
        w.relocation(&first).await["issues"][0]["source_copy"],
        "released"
    );
    w.test.drop().await;
}

/// One live move per issue is a constraint, not only a check: a second unfinished move of the
/// issue alone, or a second live row for an issue a cut-over took, is refused by the database.
#[tokio::test]
async fn the_database_refuses_a_second_live_move_of_an_issue() {
    let Some(w) = world(None).await else {
        return;
    };
    w.api_key().await;
    let laptop = w.worker("laptop", None).await;
    let server = w.worker("server", None).await;
    let builders = w
        .team("Builders", json!({ "target_worker_id": laptop.id }))
        .await;
    let writers = w
        .team("Writers", json!({ "target_worker_id": laptop.id }))
        .await;
    let issue = w.issue(&builders).await;
    w.ran_on(&issue, &laptop).await;
    let id = w
        .ok(
            "relocation.start",
            json!({ "issue": issue, "target_worker_id": server.id }),
        )
        .await["id"]
        .clone();
    w.pass().await;
    assert_eq!(w.relocation(&id).await["state"], "cutting");

    let pool = w.test.database().pool();
    let member: Uuid =
        sqlx::query_scalar("SELECT requested_by_member_id FROM relocation WHERE id = $1")
            .bind(uuid_of(&id))
            .fetch_one(pool)
            .await
            .unwrap();
    let second = Uuid::now_v7();
    let refused = sqlx::query(
        "INSERT INTO relocation (id, org_id, team_id, issue_id, target_worker_id, \
         requested_by_member_id, state) VALUES ($1, $2, $3, $4, $5, $6, 'prefetching')",
    )
    .bind(second)
    .bind(w.org.id.uuid())
    .bind(writers.parse::<TeamId>().unwrap().uuid())
    .bind(issue.parse::<IssueId>().unwrap().uuid())
    .bind(server.id.uuid())
    .bind(member)
    .execute(pool)
    .await
    .unwrap_err();
    assert_eq!(
        refused.as_database_error().unwrap().constraint(),
        Some("relocation_one_per_issue_idx")
    );

    sqlx::query(
        "INSERT INTO relocation (id, org_id, team_id, target_worker_id, \
         requested_by_member_id, state) VALUES ($1, $2, $3, $4, $5, 'cutting')",
    )
    .bind(second)
    .bind(w.org.id.uuid())
    .bind(writers.parse::<TeamId>().unwrap().uuid())
    .bind(server.id.uuid())
    .bind(member)
    .execute(pool)
    .await
    .unwrap();
    let refused = sqlx::query(
        "INSERT INTO relocation_issue (relocation_id, org_id, issue_id) VALUES ($1, $2, $3)",
    )
    .bind(second)
    .bind(w.org.id.uuid())
    .bind(issue.parse::<IssueId>().unwrap().uuid())
    .execute(pool)
    .await
    .unwrap_err();
    assert_eq!(
        refused.as_database_error().unwrap().constraint(),
        Some("relocation_issue_one_live_idx")
    );

    w.checkpointed(&laptop).await;
    w.pass().await;
    assert_eq!(w.relocation(&id).await["state"], "done");
    sqlx::query(
        "INSERT INTO relocation_issue (relocation_id, org_id, issue_id) VALUES ($1, $2, $3)",
    )
    .bind(second)
    .bind(w.org.id.uuid())
    .bind(issue.parse::<IssueId>().unwrap().uuid())
    .execute(pool)
    .await
    .unwrap();
    w.test.drop().await;
}

/// A worker that negotiated protocol 1.0 never reports whether a checkout is in the middle of a
/// git operation, so its checkpoint's operation is unknown, not none, and keeps the issue from
/// moving off a connected source the way a named one does. A connection that recorded no minor
/// counts as 1.0. The same checkpoint from a worker on 1.1 names nothing.
#[tokio::test]
async fn a_checkpoint_from_a_worker_on_protocol_1_0_keeps_its_issue_from_moving() {
    let Some(w) = world(None).await else {
        return;
    };
    w.api_key().await;
    let laptop = w.worker("laptop", None).await;
    let team = w
        .team("Builders", json!({ "target_worker_id": laptop.id }))
        .await;
    let issue = w.issue(&team).await;
    w.ran_on(&issue, &laptop).await;
    let server = w.worker("server", None).await;
    let db = w.test.database();
    let credential = db.credential(laptop.id).await.unwrap().unwrap();
    let sessions = w.test.platform.sessions().unwrap();
    let input = json!({ "issue": issue, "target_worker_id": server.id });
    for (minor, operation) in [
        (Some(0), Some("unknown")),
        (None, Some("unknown")),
        (Some(1), None),
    ] {
        db.connected(
            &credential,
            gremlet_core::worker::Connection {
                connection_id: Uuid::now_v7(),
                gateway_replica: "test".to_owned(),
                at: SystemTime::now(),
                worker_version: "0.0.0".to_owned(),
                availability: gremlet_core::model::WorkerAvailability::Accepting,
                features: Vec::new(),
                protocol_minor: minor.unwrap_or(1),
            },
        )
        .await
        .unwrap();
        if minor.is_none() {
            w.sql(
                "UPDATE worker SET protocol_minor = NULL WHERE id = $1",
                laptop.id.uuid(),
            )
            .await;
        }
        let minor = minor.map_or_else(|| "none".to_owned(), |m| m.to_string());
        let stored = sessions
            .accept_checkpoint(
                &credential,
                &Checkpoint {
                    workspace_id: issue.parse().unwrap(),
                    run_id: None,
                    attempt: 0,
                    kind: CheckpointKind::Manual,
                    base_ref: String::new(),
                    tree_id: format!("tree-{minor}"),
                    bundle_hash: BlobHash::digest(format!("tree-{minor}").as_bytes()),
                    chunks: Vec::new(),
                    size: 0,
                    skipped: Vec::new(),
                    base: None,
                    git_operation: None,
                },
            )
            .await
            .unwrap();
        assert_eq!(stored.checkpoint.git_operation.as_deref(), operation);
        let plan = w.ok("relocation.preflight", input.clone()).await;
        if operation.is_some() {
            assert_eq!(causes(&plan), vec!["git_operation"], "{plan}");
            assert!(
                plan["blocking"][0]["text"]
                    .as_str()
                    .unwrap()
                    .contains("protocol 1.0"),
                "{plan}"
            );
        } else {
            assert!(causes(&plan).is_empty(), "{plan}");
        }
    }
    w.test.drop().await;
}

/// A checkpoint from a worker on protocol 1.0 does not keep work from moving off a worker that is
/// away, which is when moving matters most: the preflight says the state of git on the source is
/// not known, the issue moves with that checkpoint, and the source keeps its copy the whole time.
#[tokio::test]
async fn work_whose_source_on_protocol_1_0_is_away_moves_on_its_last_checkpoint() {
    let Some(w) = world(None).await else {
        return;
    };
    w.api_key().await;
    let laptop = w.worker("laptop", None).await;
    let team = w
        .team("Builders", json!({ "target_worker_id": laptop.id }))
        .await;
    let issue = w.issue(&team).await;
    w.ran_on(&issue, &laptop).await;
    w.test
        .checkpoint_fixture(&w.org, issue.parse().unwrap(), laptop.id, Some("unknown"))
        .await;
    let server = w.worker("server", None).await;
    let input = json!({ "team_id": team, "target_worker_id": server.id });
    let plan = w.ok("relocation.preflight", input.clone()).await;
    assert_eq!(
        causes(&plan),
        vec!["git_operation"],
        "the source is connected: {plan}"
    );

    let credential = w
        .test
        .database()
        .credential(laptop.id)
        .await
        .unwrap()
        .unwrap();
    w.test
        .database()
        .disconnected(&credential, laptop.connection, SystemTime::now())
        .await
        .unwrap();
    let plan = w.ok("relocation.preflight", input.clone()).await;
    assert_eq!(plan["ready"], true, "{plan}");
    assert!(
        plan["issues"][0]["notice"]
            .as_str()
            .unwrap()
            .contains("the state of git on the source is not known"),
        "{plan}"
    );
    let id = w.ok("relocation.start", input).await["id"].clone();
    w.pass().await;
    let done = w.relocation(&id).await;
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(done["issues"][0]["source_newer"], true, "{done}");
    assert_eq!(done["issues"][0]["source_copy"], "kept", "{done}");
    assert!(
        done["missing"].as_str().unwrap().contains("not known"),
        "{done}"
    );
    w.test.drop().await;
}

/// The key people know an issue by.
async fn key_of(w: &World, issue: &str) -> String {
    w.ok("issue.get", json!({ "issue": issue })).await["key"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// A cut-over that does not get anywhere is ended by hand by an owner or admin: the move fails
/// as a whole, the hold goes, nothing changes place, and the stopped run goes on where it was.
/// Nobody else ends it, and a cancel without force says how.
#[tokio::test]
async fn an_owner_or_admin_ends_a_cut_over_by_hand_and_the_work_stays_where_it_was() {
    let Some(w) = world(None).await else {
        return;
    };
    w.api_key().await;
    let responsible = w.member("responsible@example.test").await;
    let laptop = w.worker("laptop", None).await;
    let team = w
        .team(
            "Builders",
            json!({ "responsible_member_id": responsible.member_id(), "target_worker_id": laptop.id }),
        )
        .await;
    let issue = w.issue(&team).await;
    w.pass().await;
    let first = w.run(&issue).await;
    w.report(&first, RunReport::Running).await;
    let server = w.worker("server", None).await;
    let id = w
        .ok(
            "relocation.start",
            json!({ "team_id": team, "target_worker_id": server.id }),
        )
        .await["id"]
        .clone();
    w.pass().await;
    let cutting = w.relocation(&id).await;
    assert_eq!(cutting["state"], "cutting");

    let refused = w
        .try_call(
            &w.admin(),
            "relocation.cancel",
            json!({ "relocation_id": id }),
        )
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Conflict);
    assert!(refused.to_string().contains("force"), "{refused}");
    let denied = w
        .try_call(
            &responsible,
            "relocation.cancel",
            json!({ "relocation_id": id, "force": true }),
        )
        .await
        .unwrap_err();
    assert_eq!(denied.code, ErrorCode::Forbidden, "{denied}");
    assert_eq!(w.relocation(&id).await["state"], "cutting");

    let ended = w
        .ok(
            "relocation.cancel",
            json!({ "relocation_id": id, "force": true }),
        )
        .await;
    assert_eq!(ended["state"], "failed", "{ended}");
    assert!(
        ended["detail"]
            .as_str()
            .unwrap()
            .contains("ended the cut-over by hand"),
        "{ended}"
    );
    assert_eq!(ended["issues"][0]["state"], "failed", "{ended}");
    let released: bool =
        sqlx::query_scalar("SELECT released_at IS NOT NULL FROM hold WHERE id = $1")
            .bind(uuid_of(&cutting["hold_id"]))
            .fetch_one(w.test.database().pool())
            .await
            .unwrap();
    assert!(released, "the moving hold went");
    assert_eq!(
        w.ok("team.get", json!({ "team_id": team })).await["target_worker_id"],
        laptop.id.to_string().as_str(),
        "nothing changed place"
    );
    w.report(
        &first,
        RunReport::Ended {
            failure: None,
            note: None,
        },
    )
    .await;
    w.pass().await;
    assert_eq!(
        w.placed_on(&issue).await,
        Some(laptop.id),
        "the stopped run goes on where it was"
    );
    assert_eq!(w.relocation(&id).await["state"], "failed");
    w.test.drop().await;
}

/// An issue moved on its own and then moved back to its team's worker loses its own target, so
/// it follows its team again. A move is refused as already there only when the issue's
/// workspace and the worker it runs on are both there.
#[tokio::test]
async fn an_issue_moved_back_to_its_teams_worker_follows_its_team_again() {
    let Some(w) = world(None).await else {
        return;
    };
    w.api_key().await;
    let laptop = w.worker("laptop", None).await;
    let team = w
        .team("Builders", json!({ "target_worker_id": laptop.id }))
        .await;
    let issue = w.issue(&team).await;
    w.ran_on(&issue, &laptop).await;
    let key = key_of(&w, &issue).await;
    let back = json!({ "issue": issue, "target_worker_id": laptop.id });
    let plan = w.ok("relocation.preflight", back.clone()).await;
    assert_eq!(causes(&plan), vec!["already_there"], "{plan}");
    assert_eq!(
        plan["blocking"][0]["text"],
        format!("{key} is on laptop already.").as_str()
    );

    let server = w.worker("server", None).await;
    let id = w
        .ok(
            "relocation.start",
            json!({ "issue": issue, "target_worker_id": server.id }),
        )
        .await["id"]
        .clone();
    w.pass().await;
    w.checkpointed(&laptop).await;
    w.pass().await;
    assert_eq!(w.relocation(&id).await["state"], "done");
    assert_eq!(
        w.ok("issue.get", json!({ "issue": issue })).await["target"]["worker_id"],
        server.id.to_string().as_str()
    );

    w.sql(
        &format!(
            "UPDATE workspace SET worker_id = '{}' WHERE issue_id = $1",
            laptop.id.uuid()
        ),
        uuid_of(&json!(issue)),
    )
    .await;
    let plan = w.ok("relocation.preflight", back.clone()).await;
    assert!(
        causes(&plan).is_empty(),
        "its workspace is on the team's worker, but it runs on its own target: {plan}"
    );
    let id = w.ok("relocation.start", back.clone()).await["id"].clone();
    w.pass().await;
    w.checkpointed(&laptop).await;
    w.pass().await;
    assert_eq!(w.relocation(&id).await["state"], "done");
    assert!(
        w.ok("issue.get", json!({ "issue": issue })).await["target"].is_null(),
        "back with its team, it has no target of its own"
    );
    let plan = w.ok("relocation.preflight", back).await;
    assert_eq!(causes(&plan), vec!["already_there"], "{plan}");
    w.test.drop().await;
}

/// An issue's responsible member moves that one issue only where its team runs, never its whole
/// team and never onto a machine they chose; whoever asked for a move may cancel it.
#[tokio::test]
async fn an_issues_responsible_member_moves_that_issue_only_where_its_team_runs() {
    let Some(w) = world(None).await else {
        return;
    };
    let mine = w.member("mine@example.test").await;
    let laptop = w.worker("laptop", None).await;
    w.sign_in(&laptop).await;
    let team = w
        .team("Builders", json!({ "target_worker_id": laptop.id }))
        .await;
    let issue = w.issue(&team).await;
    w.ran_on(&issue, &laptop).await;
    w.sql(
        &format!(
            "UPDATE issue SET responsible_member_id = '{}' WHERE id = $1",
            mine.member_id().uuid()
        ),
        uuid_of(&json!(issue)),
    )
    .await;
    let server = w.worker("server", None).await;
    let theirs = w.worker("my-laptop", None).await;
    w.sql(
        &format!(
            "UPDATE worker SET owner_member_id = '{}' WHERE id = $1",
            mine.member_id().uuid()
        ),
        theirs.id.uuid(),
    )
    .await;

    let denied = w
        .try_call(
            &mine,
            "relocation.start",
            json!({ "team_id": team, "target_worker_id": server.id }),
        )
        .await
        .unwrap_err();
    assert_eq!(denied.code, ErrorCode::Forbidden, "{denied}");
    assert_eq!(
        denied.to_string(),
        "forbidden: only owners and admins, the member responsible for the team, and for one issue \
         the member responsible for it, move work",
        "never its whole team: {denied}"
    );
    for worker in [server.id, theirs.id] {
        let refused = w
            .try_call(
                &mine,
                "relocation.preflight",
                json!({ "issue": issue, "target_worker_id": worker }),
            )
            .await
            .unwrap_err();
        assert_eq!(
            refused.code,
            ErrorCode::Forbidden,
            "off the team's worker: {refused}"
        );
        assert!(
            refused
                .to_string()
                .contains("where its team's runs go, laptop"),
            "{refused}"
        );
    }

    let lead = w.member("lead@example.test").await;
    w.sql(
        &format!(
            "UPDATE team SET responsible_member_id = '{}' WHERE id = $1",
            lead.member_id().uuid()
        ),
        uuid_of(&json!(team)),
    )
    .await;
    let moving = w
        .call(
            &lead,
            "relocation.start",
            json!({ "issue": issue, "target_worker_id": server.id }),
        )
        .await;
    assert_eq!(
        moving["state"], "waiting_credential",
        "the team's responsible member chooses any target: {moving}"
    );
    let cancelled = w
        .call(
            &lead,
            "relocation.cancel",
            json!({ "relocation_id": moving["id"] }),
        )
        .await;
    assert_eq!(
        cancelled["state"], "cancelled",
        "whoever asked for it cancels it: {cancelled}"
    );

    let free = w.team("Drifters", json!({})).await;
    let loose = w.issue(&free).await;
    w.sql(
        &format!(
            "UPDATE issue SET responsible_member_id = '{}' WHERE id = $1",
            mine.member_id().uuid()
        ),
        uuid_of(&json!(loose)),
    )
    .await;
    let moving = w
        .call(
            &mine,
            "relocation.start",
            json!({ "issue": loose, "target_worker_id": server.id }),
        )
        .await;
    assert_eq!(
        moving["state"], "waiting_credential",
        "a team that names no worker leaves the choice open: {moving}"
    );
    w.test.drop().await;
}

/// Each cause names the worker or pool and the issue by its key, carries a move under way as a
/// field rather than in its sentence, names no operation, and says who can clear it on this
/// target.
#[tokio::test]
async fn each_cause_names_the_worker_and_the_issue_and_who_can_clear_it() {
    let Some(w) = world(None).await else {
        return;
    };
    let laptop = w.worker("laptop", None).await;
    w.sign_in(&laptop).await;
    let team = w
        .team("Builders", json!({ "target_worker_id": laptop.id }))
        .await;
    let issue = w.issue(&team).await;
    w.ran_on(&issue, &laptop).await;
    let key = key_of(&w, &issue).await;
    let server = w.worker("server", None).await;
    let input = json!({ "team_id": team, "target_worker_id": server.id });
    let plan = w.ok("relocation.preflight", input.clone()).await;
    assert_eq!(causes(&plan), vec!["credential_missing"], "{plan}");
    let credential = &plan["blocking"][0];
    assert!(
        credential["text"]
            .as_str()
            .unwrap()
            .starts_with("server has no login"),
        "{credential}"
    );
    assert_eq!(credential["actors"], "Owners and admins");
    assert!(credential["relocation_id"].is_null());

    let moving = w.ok("relocation.start", input.clone()).await;
    let plan = w.ok("relocation.preflight", input).await;
    let under_way = plan["blocking"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["cause"] == "already_moving")
        .unwrap()
        .clone();
    assert_eq!(under_way["relocation_id"], moving["id"]);
    let text = under_way["text"].as_str().unwrap();
    assert!(
        !text.contains("rel_") && !text.contains("relocation."),
        "{text}"
    );
    w.ok(
        "relocation.cancel",
        json!({ "relocation_id": moving["id"] }),
    )
    .await;

    w.test
        .checkpoint_fixture(&w.org, issue.parse().unwrap(), laptop.id, Some("rebase"))
        .await;
    let plan = w
        .ok(
            "relocation.preflight",
            json!({ "issue": issue, "target_worker_id": server.id }),
        )
        .await;
    let git = plan["blocking"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["cause"] == "git_operation")
        .unwrap()
        .clone();
    assert_eq!(
        git["text"],
        format!(
            "A checkout of {key}'s workspace on laptop is in the middle of a rebase (as of its \
             last checkpoint); finish or abort it there, then move."
        )
        .as_str()
    );
    for blocker in plan["blocking"].as_array().unwrap() {
        let text = blocker["text"].as_str().unwrap();
        assert!(
            !text.contains("the target") && !text.contains("the issue") && !text.contains("iss_"),
            "{text}"
        );
    }
    w.test.drop().await;
}

/// An issue whose checkout is in the middle of a rebase at the cut-over keeps a team's whole
/// move from happening: nothing moves, and the move's detail says so, names the issue by its key
/// and its worker, and says how to move again.
#[tokio::test]
async fn an_issue_mid_rebase_at_the_cut_over_fails_the_teams_whole_move_and_says_how_to_retry() {
    let Some(w) = world(None).await else {
        return;
    };
    w.api_key().await;
    let laptop = w.worker("laptop", None).await;
    let team = w
        .team("Builders", json!({ "target_worker_id": laptop.id }))
        .await;
    let stuck = w.issue(&team).await;
    w.ran_on(&stuck, &laptop).await;
    let fine = w.issue(&team).await;
    w.ran_on(&fine, &laptop).await;
    let key = key_of(&w, &stuck).await;
    let server = w.worker("server", None).await;
    let id = w
        .ok(
            "relocation.start",
            json!({ "team_id": team, "target_worker_id": server.id }),
        )
        .await["id"]
        .clone();
    w.pass().await;
    assert_eq!(w.relocation(&id).await["state"], "cutting");
    w.test
        .checkpoint_fixture(&w.org, stuck.parse().unwrap(), laptop.id, Some("rebase"))
        .await;
    w.checkpointed(&laptop).await;
    w.pass().await;

    let failed = w.relocation(&id).await;
    assert_eq!(failed["state"], "failed", "{failed}");
    let detail = failed["detail"].as_str().unwrap();
    assert!(
        detail.contains("a team's move takes all its issues or none")
            && detail.contains("move the team again, or move an issue on its own"),
        "{detail}"
    );
    assert!(
        detail.contains(&format!(
            "{key}'s workspace on laptop is in the middle of a rebase"
        )),
        "{detail}"
    );
    assert_eq!(
        w.ok("team.get", json!({ "team_id": team })).await["target_worker_id"],
        laptop.id.to_string().as_str()
    );
    for issue in [&stuck, &fine] {
        assert!(
            w.ok("issue.get", json!({ "issue": issue })).await["target"].is_null(),
            "nothing moved"
        );
        assert_eq!(w.holder(issue).await, Some(laptop.id));
    }
    w.test.drop().await;
}
