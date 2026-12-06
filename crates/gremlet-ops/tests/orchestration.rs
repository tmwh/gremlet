//! The orchestrator through the operation registry and the platform (architecture sections 5.2
//! to 5.8, WP-05): triggers, the team queue and its two locks, waits and the timer sweep,
//! outcomes, and stop and pause. Stories US-12, US-15, and US-25; their end-to-end parts wait
//! for placement (WP-06), the run frames (WP-07), and the toolset (WP-18).

#![allow(clippy::unwrap_used)]

use std::time::Duration;

use gremlet_core::ErrorCode;
use gremlet_core::id::{IssueId, MemberId, RunId, UserId, WaitId, WorkerId};
use gremlet_core::model::{Role, RunBlockedReason, TriggerKind, Via, WaitKind};
use gremlet_core::principal::Principal;
use gremlet_ops::isolation::Step;
use gremlet_ops::testing::{OneWorker, RecordingChannel, TestOrganization, TestPlatform};
use gremlet_ops::{RunReport, WaitSpec};
use serde_json::{Value, json};
use time::OffsetDateTime;

struct World {
    test: TestPlatform,
    org: TestOrganization,
    channel: RecordingChannel,
    scheduler: OneWorker,
    project: Option<String>,
}

async fn world() -> Option<World> {
    let test = TestPlatform::new().await?;
    let org = test.organization("acme", "ACME").await;
    Some(World {
        test,
        org,
        channel: RecordingChannel::default(),
        scheduler: OneWorker(WorkerId::new()),
        project: None,
    })
}

impl World {
    async fn call_as(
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

    async fn ok(&self, name: &str, input: Value) -> Value {
        self.call_as(&self.org.principal, name, input)
            .await
            .unwrap_or_else(|error| panic!("{name}: {error}"))
    }

    async fn team(&mut self, name: &str) -> String {
        if self.project.is_none() {
            let project = self
                .ok("project.create", json!({ "name": "Core", "key": "CORE" }))
                .await;
            self.project = Some(project["id"].as_str().unwrap().to_owned());
        }
        let team = self
            .ok(
                "team.create",
                json!({ "project_id": self.project, "name": name, "harness": "codex",
                    "lead": { "name": format!("{name} lead") } }),
            )
            .await;
        team["id"].as_str().unwrap().to_owned()
    }

    async fn issue(&self, title: &str, team: Option<&str>, priority: &str) -> String {
        let issue = self
            .ok(
                "issue.create",
                json!({ "title": title, "assignee_team_id": team, "priority": priority,
                    "project_id": self.project }),
            )
            .await;
        issue["id"].as_str().unwrap().to_owned()
    }

    /// One orchestrator pass over the organization.
    async fn pass(&self) {
        self.test
            .platform
            .orchestrate(self.org.id, &self.scheduler, &self.channel)
            .await
            .unwrap();
    }

    async fn runs(&self, issue: &str) -> Vec<Value> {
        self.ok("run.list", json!({ "issue": issue })).await["items"]
            .as_array()
            .unwrap()
            .clone()
    }

    /// The issue's newest run.
    async fn run(&self, issue: &str) -> Value {
        self.runs(issue)
            .await
            .into_iter()
            .next()
            .expect("the issue has a run")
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

    async fn end(&self, issue: &str, failure: Option<&str>, note: Option<&str>) -> Value {
        let run = self.run(issue).await;
        self.report(
            &run,
            RunReport::Ended {
                failure: failure.map(str::to_owned),
                note: note.map(str::to_owned),
            },
        )
        .await;
        self.run(issue).await
    }

    async fn status(&self, issue: &str) -> Value {
        self.ok("issue.get", json!({ "issue": issue })).await["status"].clone()
    }

    async fn queue(&self, team: &str) -> Value {
        self.ok("team.queue", json!({ "team_id": team })).await
    }

    async fn wait(&self, issue: &str, kind: WaitKind, build: impl FnOnce(&mut WaitSpec)) {
        let mut spec = WaitSpec {
            issue_id: issue.parse().unwrap(),
            kind,
            created_by_run_id: None,
            waited_issue_id: None,
            reference: None,
            note: None,
            due_at: None,
            max_age: None,
        };
        build(&mut spec);
        self.test
            .platform
            .add_wait(self.org.id, spec)
            .await
            .unwrap();
    }

    fn assigned_issues(&self) -> Vec<String> {
        self.channel
            .assignments()
            .iter()
            .map(|assignment| assignment.issue_id.to_string())
            .collect()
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
}

fn keys(queue: &Value) -> Vec<String> {
    queue["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["issue_id"].as_str().unwrap().to_owned())
        .collect()
}

/// A second person in the organization, as an ordinary member.
async fn member(world: &World) -> Principal {
    let (user_id, member_id) = (UserId::new(), MemberId::new());
    let system = world.test.database().system();
    system
        .create_user(user_id.uuid(), "member@acme.example", "member", None)
        .await
        .unwrap();
    system
        .add_member(
            member_id.uuid(),
            world.org.id.uuid(),
            user_id.uuid(),
            "member",
        )
        .await
        .unwrap();
    Principal::Member {
        org_id: world.org.id,
        member_id,
        user_id,
        role: Role::Member,
    }
}

#[tokio::test]
async fn us_12_1_an_issue_given_to_a_team_starts_a_run_of_its_lead() {
    let Some(mut w) = world().await else {
        return;
    };
    let team = w.team("Management").await;
    let issue = w.issue("Plan the release", Some(&team), "high").await;
    w.pass().await;

    let assignments = w.channel.assignments();
    assert_eq!(assignments.len(), 1, "one run is sent to a worker");
    let assignment = &assignments[0];
    assert_eq!(assignment.issue_id.to_string(), issue);
    assert_eq!(assignment.team_id.to_string(), team);
    assert_eq!(assignment.attempt, 1);
    assert_eq!(assignment.worker_id, w.scheduler.0);
    assert_eq!(w.last_triggers(), vec![TriggerKind::Assignment]);

    let run = w.run(&issue).await;
    assert_eq!(run["state"], "starting");
    w.report(&run, RunReport::Running).await;
    assert_eq!(w.run(&issue).await["state"], "running");
    let queue = w.queue(&team).await;
    assert_eq!(queue["state"], "running");
    assert_eq!(queue["active_run"]["id"], run["id"]);
    w.test.drop().await;
}

/// API-4 for a message to an idle team, which US-14.2 sends as a new issue: the send carries a
/// client key, so repeating it after a lost answer returns the first issue marked as a duplicate
/// and creates nothing — one issue and one run, however often it is sent. The key belongs to
/// whoever created the issue and to their organization; a send without a key is not deduplicated.
#[tokio::test]
async fn us_14_2_a_send_to_an_idle_team_repeated_with_its_client_key_returns_the_first_issue() {
    let Some(mut w) = world().await else {
        return;
    };
    let team = w.team("Core").await;
    let send = json!({ "title": "Fix the login", "description": "Fix the login\n\nIt loops.",
        "assignee_team_id": team, "project_id": w.project, "client_key": "chat-1" });
    let first = w.ok("issue.create", send.clone()).await;
    assert!(
        first["duplicate"].is_null(),
        "a first send is not marked: {first}"
    );
    let id = first["id"].as_str().unwrap().to_owned();
    w.pass().await;
    assert_eq!(w.runs(&id).await.len(), 1, "the send starts a run");

    let again = w.ok("issue.create", send.clone()).await;
    assert_eq!(again["duplicate"], true, "{again}");
    assert_eq!(again["id"], first["id"]);
    assert_eq!(again["key"], first["key"]);
    let mut other = send.clone();
    other["title"] = json!("Something else");
    let replay = w.ok("issue.create", other).await;
    assert_eq!(replay["duplicate"], true, "{replay}");
    assert_eq!(replay["title"], "Fix the login", "the first result wins");
    w.pass().await;
    let listed = w.ok("issue.list", json!({})).await;
    assert_eq!(
        listed["items"].as_array().unwrap().len(),
        1,
        "the repeated send created no second issue: {listed}"
    );
    assert_eq!(
        w.ok("run.list", json!({ "team_id": team })).await["items"]
            .as_array()
            .unwrap()
            .len(),
        1,
        "and no second run"
    );

    let colleague = member(&w).await;
    let error = w
        .call_as(&colleague, "issue.create", send.clone())
        .await
        .expect_err("another member's send with the same key");
    assert_eq!(error.code, ErrorCode::Conflict, "{error}");
    let empty = json!({ "title": "No key", "project_id": w.project, "client_key": "" });
    let error = w
        .call_as(&w.org.principal, "issue.create", empty)
        .await
        .expect_err("an empty key");
    assert_eq!(error.code, ErrorCode::InvalidInput, "{error}");

    let bravo = w.test.organization("bravo", "BRV").await;
    let project = w
        .call_as(
            &bravo.principal,
            "project.create",
            json!({ "name": "Theirs", "key": "THR" }),
        )
        .await
        .unwrap();
    let theirs = w
        .call_as(
            &bravo.principal,
            "issue.create",
            json!({ "title": "Theirs", "project_id": project["id"], "client_key": "chat-1" }),
        )
        .await
        .unwrap();
    assert!(
        theirs["duplicate"].is_null(),
        "a key is one organization's: {theirs}"
    );
    assert_ne!(theirs["id"], first["id"]);

    let plain = json!({ "title": "Twice", "project_id": w.project });
    let one = w.ok("issue.create", plain.clone()).await;
    let two = w.ok("issue.create", plain).await;
    assert_ne!(one["id"], two["id"], "a send without a key is a new issue");
    w.test.drop().await;
}

/// API-4 when a send and its repeat overlap, as a retry does that was sent before the first
/// answer came back: every one of them is answered with the first issue, one as its creation
/// and the rest marked as duplicates, and none with a conflict. The sends are concurrent, each
/// in its own transaction; the same holds for comments sent with one key.
#[tokio::test]
async fn us_14_2_sends_that_overlap_with_one_client_key_all_return_the_first_issue() {
    let Some(mut w) = world().await else {
        return;
    };
    let team = w.team("Core").await;
    const AT_ONCE: usize = 6;
    const ROUNDS: usize = 4;
    for round in 0..ROUNDS {
        let send = json!({ "title": "Fix the login", "assignee_team_id": team,
            "project_id": w.project, "client_key": format!("chat-{round}") });
        let answers = futures_util::future::join_all(
            (0..AT_ONCE).map(|_| w.call_as(&w.org.principal, "issue.create", send.clone())),
        )
        .await;
        let issues: Vec<Value> = answers
            .into_iter()
            .map(|answer| answer.expect("an overlapping send is answered with the issue"))
            .collect();
        assert_eq!(
            issues
                .iter()
                .filter(|issue| issue["duplicate"].is_null())
                .count(),
            1,
            "one send created the issue: {issues:?}"
        );
        assert!(
            issues.iter().all(|issue| issue["id"] == issues[0]["id"]
                && (issue["duplicate"].is_null() || issue["duplicate"] == true)),
            "every other send got the same issue, marked as a duplicate: {issues:?}"
        );
    }
    let listed = w.ok("issue.list", json!({})).await;
    let issues = listed["items"].as_array().unwrap();
    assert_eq!(issues.len(), ROUNDS, "one issue for each key: {listed}");

    let issue = issues[0]["id"].clone();
    let send = json!({ "issue": issue, "body": "Carry on.", "client_key": "note-1" });
    let answers = futures_util::future::join_all(
        (0..AT_ONCE).map(|_| w.call_as(&w.org.principal, "comment.add", send.clone())),
    )
    .await;
    let comments: Vec<Value> = answers
        .into_iter()
        .map(|answer| answer.expect("an overlapping comment is answered with the comment"))
        .collect();
    assert_eq!(
        comments
            .iter()
            .filter(|comment| comment["duplicate"] == false)
            .count(),
        1,
        "one send added the comment: {comments:?}"
    );
    assert!(
        comments
            .iter()
            .all(|comment| comment["comment"]["id"] == comments[0]["comment"]["id"]),
        "every other send got the same comment: {comments:?}"
    );
    w.test.drop().await;
}

#[tokio::test]
async fn us_12_3_an_issue_is_run_by_one_team_at_a_time() {
    let Some(mut w) = world().await else {
        return;
    };
    let first = w.team("Design").await;
    let second = w.team("Development").await;
    let issue = w.issue("Build the checkout", Some(&first), "medium").await;
    w.pass().await;
    let first_run = w.run(&issue).await;
    assert_eq!(first_run["team_id"], first.as_str());

    // The issue lock: no second active run on the issue, whatever the code path.
    let mut tenant = w
        .test
        .database()
        .begin_tenant(w.org.id.uuid())
        .await
        .unwrap();
    let issue_id: IssueId = issue.parse().unwrap();
    let second_id: gremlet_core::id::TeamId = second.parse().unwrap();
    let MemberId { .. } = MemberId::new();
    let member_id = w.org.principal.member_id();
    let duplicate = tenant
        .insert_run(
            RunId::new().uuid(),
            issue_id.uuid(),
            second_id.uuid(),
            member_id.uuid(),
        )
        .await;
    assert!(
        duplicate.is_err(),
        "the database refuses a second active run on an issue"
    );
    drop(tenant);

    // Reassigning stops the first team's run before the second team may start.
    w.ok("issue.assign", json!({ "issue": issue, "team_id": second }))
        .await;
    let stopping = w.run(&issue).await;
    assert_eq!(stopping["state"], "ending");
    assert_eq!(stopping["stop_reason"], "reassigned");
    w.pass().await;
    let cancels = w.channel.cancels();
    assert_eq!(cancels.len(), 1);
    assert_eq!(
        cancels[0].run_id.to_string(),
        first_run["id"].as_str().unwrap()
    );
    assert_eq!(
        w.runs(&issue).await.len(),
        1,
        "the second team waits for the issue lock"
    );
    assert_eq!(w.queue(&second).await["state"], "idle");

    let ended = w.end(&issue, None, None).await;
    assert_eq!(ended["outcome"], "stopped");
    assert_eq!(ended["outcome_detail"], "reassigned");
    w.pass().await;
    let runs = w.runs(&issue).await;
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0]["team_id"], second.as_str());
    assert_eq!(
        runs.iter().filter(|run| run["state"] != "ended").count(),
        1,
        "at most one run of the issue is active"
    );
    w.test.drop().await;
}

#[tokio::test]
async fn the_queue_is_ordered_by_priority_then_age_and_a_waiting_issue_frees_the_team() {
    let Some(mut w) = world().await else {
        return;
    };
    let team = w.team("Development").await;
    let low = w.issue("Tidy the logs", Some(&team), "low").await;
    let high = w.issue("Fix the login", Some(&team), "high").await;
    let later_high = w.issue("Fix the signup", Some(&team), "high").await;
    let urgent_elsewhere = w.issue("Unassigned", None, "urgent").await;

    let queue = w.queue(&team).await;
    assert_eq!(queue["state"], "ready");
    assert_eq!(
        keys(&queue),
        vec![high.clone(), later_high.clone(), low.clone()]
    );
    assert_eq!(queue["entries"][0]["position"], 1);
    assert_eq!(queue["entries"][0]["triggers"], json!(["assignment"]));
    assert!(!keys(&queue).contains(&urgent_elsewhere));

    w.pass().await;
    assert_eq!(w.assigned_issues(), vec![high.clone()]);
    let queue = w.queue(&team).await;
    assert_eq!(queue["state"], "running");
    assert_eq!(keys(&queue), vec![later_high.clone(), low.clone()]);
    w.pass().await;
    assert_eq!(
        w.channel.assignments().len(),
        1,
        "one run per team at a time"
    );

    // The lead registers a timer and ends its turn: the issue waits, the team moves on.
    w.wait(&high, WaitKind::Timer, |spec| {
        spec.due_at = Some(OffsetDateTime::now_utc() + time::Duration::hours(1));
    })
    .await;
    assert_eq!(w.end(&high, None, None).await["outcome"], "waiting");
    w.pass().await;
    assert_eq!(w.assigned_issues(), vec![high, later_high]);
    w.test.drop().await;
}

#[tokio::test]
async fn us_15_5_a_timer_and_a_background_command_wake_the_issue_after_its_run_ended() {
    let Some(mut w) = world().await else {
        return;
    };
    let team = w.team("Development").await;
    let issue = w.issue("Ship the pull request", Some(&team), "high").await;
    w.pass().await;
    w.wait(&issue, WaitKind::Timer, |spec| {
        spec.due_at = Some(OffsetDateTime::now_utc() + time::Duration::milliseconds(300));
        spec.note = Some("check CI again".to_owned());
    })
    .await;
    w.wait(&issue, WaitKind::Command, |spec| {
        spec.reference = Some("cmd-build-1".to_owned());
    })
    .await;
    assert_eq!(w.end(&issue, None, None).await["outcome"], "waiting");

    let other = w.issue("Review the docs", Some(&team), "urgent").await;
    w.pass().await;
    assert_eq!(
        w.assigned_issues(),
        vec![issue.clone(), other.clone()],
        "the team took other work"
    );

    tokio::time::sleep(Duration::from_millis(400)).await;
    w.pass().await;
    let resolved = w
        .test
        .platform
        .resolve_waits(
            w.org.id,
            WaitKind::Command,
            "cmd-build-1",
            json!({ "exit_code": 0 }),
        )
        .await
        .unwrap();
    assert_eq!(resolved, 1);
    let queue = w.queue(&team).await;
    assert_eq!(
        keys(&queue),
        vec![issue.clone()],
        "each event put the issue back in the queue"
    );
    assert_eq!(
        queue["entries"][0]["triggers"],
        json!(["timer", "command_exit"])
    );

    w.end(&other, None, None).await;
    w.pass().await;
    assert_eq!(w.assigned_issues().last().unwrap(), &issue);
    assert_eq!(
        w.last_triggers(),
        vec![TriggerKind::Timer, TriggerKind::CommandExit]
    );
    let waits = w
        .ok(
            "wait.list",
            json!({ "issue": issue, "include_resolved": true }),
        )
        .await;
    let resolutions: Vec<&Value> = waits["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|wait| &wait["resolution"])
        .collect();
    assert_eq!(resolutions, vec![&json!("done"), &json!("done")]);
    w.test.drop().await;
}

#[tokio::test]
async fn waits_on_a_sub_issue_and_on_an_answer_release_the_issue() {
    let Some(mut w) = world().await else {
        return;
    };
    let team = w.team("Management").await;
    let parent = w.issue("Launch the product", Some(&team), "high").await;
    let sub = w.issue("Write the copy", None, "medium").await;
    w.pass().await;
    w.wait(&parent, WaitKind::Issue, |spec| {
        spec.waited_issue_id = Some(sub.parse().unwrap());
    })
    .await;
    w.wait(&parent, WaitKind::Ask, |spec| {
        spec.reference = Some("ask-1".to_owned())
    })
    .await;
    assert_eq!(w.end(&parent, None, None).await["outcome"], "needs_you");
    assert_eq!(
        w.ok("issue.get", json!({ "issue": parent })).await["status"],
        "needs_you"
    );

    w.ok("issue.update", json!({ "issue": sub, "status": "done" }))
        .await;
    w.test
        .platform
        .resolve_waits(w.org.id, WaitKind::Ask, "ask-1", json!({ "answer": "yes" }))
        .await
        .unwrap();
    w.pass().await;
    assert_eq!(w.channel.assignments().len(), 2);
    assert_eq!(
        w.last_triggers(),
        vec![TriggerKind::SubIssue, TriggerKind::AskAnswered]
    );

    // A wait on an issue that has already finished resolves at once.
    w.wait(&parent, WaitKind::Issue, |spec| {
        spec.waited_issue_id = Some(sub.parse().unwrap());
    })
    .await;
    let waits = w.ok("wait.list", json!({ "issue": parent })).await;
    assert_eq!(waits["items"], json!([]));
    w.test.drop().await;
}

#[tokio::test]
async fn the_timer_sweep_resolves_each_wait_once_across_replicas() {
    let Some(w) = world().await else {
        return;
    };
    let issue = w.issue("Many timers", None, "none").await;
    for _ in 0..40 {
        w.wait(&issue, WaitKind::Timer, |spec| {
            spec.due_at = Some(OffsetDateTime::now_utc() - time::Duration::seconds(1));
        })
        .await;
    }
    let replicas = [
        w.test.replica().await,
        w.test.replica().await,
        w.test.replica().await,
    ];
    let sweeps = replicas
        .iter()
        .map(|replica| replica.sweep_waits(w.org.id))
        .chain([w.test.platform.sweep_waits(w.org.id)]);
    let resolved: usize = futures_sum(sweeps).await;
    assert_eq!(resolved, 40, "every wait is resolved by exactly one sweep");
    let mut tenant = w
        .test
        .database()
        .begin_tenant(w.org.id.uuid())
        .await
        .unwrap();
    let triggers: i64 = sqlx::query_scalar("SELECT count(*) FROM trigger WHERE kind = 'timer'")
        .fetch_one(tenant.connection())
        .await
        .unwrap();
    assert_eq!(triggers, 40, "each resolved wait made one trigger");
    drop(tenant);
    assert_eq!(w.test.platform.sweep_waits(w.org.id).await.unwrap(), 0);
    w.test.drop().await;
}

async fn futures_sum<F>(sweeps: impl Iterator<Item = F>) -> usize
where
    F: std::future::Future<Output = gremlet_core::Result<usize>>,
{
    let mut total = 0;
    let handles: Vec<_> = sweeps.collect();
    for result in join_all(handles).await {
        total += result.unwrap();
    }
    total
}

async fn join_all<F: std::future::Future>(futures: Vec<F>) -> Vec<F::Output> {
    let mut pinned: Vec<_> = futures.into_iter().map(Box::pin).collect();
    let mut outputs: Vec<Option<F::Output>> = pinned.iter().map(|_| None).collect();
    std::future::poll_fn(|cx| {
        let mut pending = false;
        for (future, output) in pinned.iter_mut().zip(outputs.iter_mut()) {
            if output.is_none() {
                match future.as_mut().poll(cx) {
                    std::task::Poll::Ready(value) => *output = Some(value),
                    std::task::Poll::Pending => pending = true,
                }
            }
        }
        if pending {
            std::task::Poll::Pending
        } else {
            std::task::Poll::Ready(())
        }
    })
    .await;
    outputs.into_iter().map(Option::unwrap).collect()
}

/// US-12.5 and US-17 (ISS-8, ISS-9): needs you ends when every ask and approval is answered and
/// a run takes the issue again; with one still open it stays; a run after a failure takes a
/// blocked issue back into progress; an issue in review keeps its status while its deliverable
/// waits.
#[tokio::test]
async fn us_12_5_needs_you_ends_when_the_answers_are_in_and_work_resumes() {
    let Some(mut w) = world().await else {
        return;
    };
    let team = w.team("Development").await;
    let issue = w.issue("Search the web", Some(&team), "high").await;

    w.pass().await;
    for reference in ["approval-1", "ask-2"] {
        let kind = if reference.starts_with("approval") {
            WaitKind::Approval
        } else {
            WaitKind::Ask
        };
        w.wait(&issue, kind, |spec| {
            spec.reference = Some(reference.to_owned())
        })
        .await;
    }
    assert_eq!(w.end(&issue, None, None).await["outcome"], "needs_you");
    assert_eq!(w.status(&issue).await, "needs_you");

    w.test
        .platform
        .resolve_waits(
            w.org.id,
            WaitKind::Approval,
            "approval-1",
            json!({ "decision": "approved" }),
        )
        .await
        .unwrap();
    w.pass().await;
    assert_eq!(
        w.channel.assignments().len(),
        2,
        "the approval starts a run"
    );
    assert_eq!(
        w.status(&issue).await,
        "needs_you",
        "an ask of the issue is still open"
    );
    assert_eq!(w.end(&issue, None, None).await["outcome"], "needs_you");

    w.test
        .platform
        .resolve_waits(w.org.id, WaitKind::Ask, "ask-2", json!({ "answer": "yes" }))
        .await
        .unwrap();
    w.pass().await;
    assert_eq!(w.channel.assignments().len(), 3);
    assert_eq!(w.status(&issue).await, "in_progress", "every answer is in");
    assert_eq!(w.end(&issue, None, None).await["outcome"], "finished");
    assert_eq!(w.status(&issue).await, "in_progress");

    w.ok(
        "comment.add",
        json!({ "issue": issue, "body": "One more thing." }),
    )
    .await;
    w.pass().await;
    w.end(&issue, Some("the harness exited with status 1"), None)
        .await;
    assert_eq!(w.status(&issue).await, "blocked");
    w.ok(
        "comment.add",
        json!({ "issue": issue, "body": "Try again." }),
    )
    .await;
    w.pass().await;
    assert_eq!(
        w.status(&issue).await,
        "in_progress",
        "a run after a failure works on the issue again"
    );
    w.wait(&issue, WaitKind::Deliverable, |spec| {
        spec.reference = Some("dlv-1".to_owned())
    })
    .await;
    assert_eq!(w.end(&issue, None, None).await["outcome"], "waiting");
    assert_eq!(w.status(&issue).await, "in_review");
    w.ok(
        "comment.add",
        json!({ "issue": issue, "body": "A question about the guide." }),
    )
    .await;
    w.pass().await;
    assert_eq!(w.channel.assignments().len(), 6, "the comment starts a run");
    assert_eq!(
        w.status(&issue).await,
        "in_review",
        "the deliverable still waits for review"
    );
    w.test.drop().await;
}

#[tokio::test]
async fn us_12_5_a_run_ends_with_an_outcome_and_the_issue_follows_it() {
    let Some(mut w) = world().await else {
        return;
    };
    let team = w.team("Development").await;
    let failing = w.issue("Migrate the database", Some(&team), "high").await;
    let fine = w.issue("Answer a question", Some(&team), "medium").await;
    let review = w.issue("Write the guide", Some(&team), "low").await;

    w.pass().await;
    assert_eq!(
        w.ok("issue.get", json!({ "issue": failing })).await["status"],
        "in_progress",
        "an issue leaves todo when a run takes it"
    );
    assert_eq!(
        w.ok("issue.get", json!({ "issue": fine })).await["status"],
        "todo",
        "an issue still in the queue is not started"
    );
    let failed = w
        .end(&failing, Some("the harness exited with status 1"), None)
        .await;
    assert_eq!(failed["outcome"], "failed");
    assert_eq!(failed["outcome_detail"], "the harness exited with status 1");
    assert_eq!(
        w.ok("issue.get", json!({ "issue": failing })).await["status"],
        "blocked"
    );

    w.pass().await;
    let finished = w.end(&fine, None, Some("Answered on the issue")).await;
    assert_eq!(finished["outcome"], "finished");
    assert_eq!(finished["note"], "Answered on the issue");
    assert_eq!(
        w.ok("issue.get", json!({ "issue": fine })).await["status"],
        "in_progress",
        "a finished run leaves the status where the work put it; the lead or a person closes it"
    );

    w.pass().await;
    w.wait(&review, WaitKind::Deliverable, |spec| {
        spec.reference = Some("dlv-1".to_owned())
    })
    .await;
    assert_eq!(w.end(&review, None, None).await["outcome"], "waiting");
    assert_eq!(
        w.ok("issue.get", json!({ "issue": review })).await["status"],
        "in_review"
    );

    w.pass().await;
    assert_eq!(
        w.channel.assignments().len(),
        3,
        "nothing is left for the team"
    );
    assert_eq!(w.queue(&team).await["state"], "idle");
    w.test.drop().await;
}

#[tokio::test]
async fn us_25_5_stop_pause_and_the_global_stop_hold_until_a_person_resumes() {
    let Some(mut w) = world().await else {
        return;
    };
    let team = w.team("Development").await;
    let issue = w.issue("Refactor billing", Some(&team), "high").await;
    w.pass().await;

    // Stop on a run: the worker is told, the run ends stopped, the issue holds.
    let run = w.run(&issue).await;
    let stopped = w
        .ok(
            "run.stop",
            json!({ "run_id": run["id"], "note": "Wrong approach" }),
        )
        .await;
    assert_eq!(stopped["run"]["state"], "ending");
    assert_eq!(stopped["hold"]["scope_type"], "issue");
    assert_eq!(stopped["hold"]["reason"], "stopped");
    w.pass().await;
    assert_eq!(w.channel.cancels()[0].reason.as_str(), "stopped");
    assert_eq!(w.end(&issue, None, None).await["outcome"], "stopped");
    w.ok(
        "comment.add",
        json!({ "issue": issue, "body": "Try the other way." }),
    )
    .await;
    w.pass().await;
    assert_eq!(
        w.channel.assignments().len(),
        1,
        "a held issue starts nothing"
    );
    w.ok("hold.release", json!({ "hold_id": stopped["hold"]["id"] }))
        .await;
    w.pass().await;
    assert_eq!(
        w.channel.assignments().len(),
        2,
        "released, the issue runs again"
    );
    assert_eq!(
        w.last_triggers(),
        vec![TriggerKind::Comment, TriggerKind::Resume]
    );

    // Pause on a team: its active run stops and it starts nothing until resumed.
    let paused = w.ok("hold.place", json!({ "team_id": team })).await;
    let held = w.run(&issue).await;
    assert_eq!(held["stop_reason"], "held");
    w.end(&issue, None, None).await;
    let next = w.issue("Another one", Some(&team), "urgent").await;
    w.pass().await;
    assert_eq!(w.channel.assignments().len(), 2);
    let queue = w.queue(&team).await;
    assert_eq!(queue["state"], "held");
    assert_eq!(queue["holds"][0]["id"], paused["id"]);
    w.ok("hold.release", json!({ "hold_id": paused["id"] }))
        .await;
    w.pass().await;
    assert_eq!(
        w.assigned_issues().last().unwrap(),
        &next,
        "the urgent issue goes first"
    );
    w.end(&next, None, None).await;

    // The global stop: owners and admins only, and nothing in the organization starts.
    let person = member(&w).await;
    let refused = w
        .call_as(&person, "hold.place", json!({ "organization": true }))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Forbidden);
    let paused_issue = w.ok("hold.place", json!({ "issue": next })).await;
    assert_eq!(paused_issue["scope_type"], "issue");
    w.ok("hold.release", json!({ "hold_id": paused_issue["id"] }))
        .await;
    let global = w
        .ok(
            "hold.place",
            json!({ "organization": true, "note": "Incident" }),
        )
        .await;
    w.pass().await;
    let count = w.channel.assignments().len();
    w.issue("During the incident", Some(&team), "urgent").await;
    w.pass().await;
    assert_eq!(
        w.channel.assignments().len(),
        count,
        "the global stop holds everything"
    );
    let refused = w
        .call_as(&person, "hold.release", json!({ "hold_id": global["id"] }))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Forbidden);
    w.ok("hold.release", json!({ "hold_id": global["id"] }))
        .await;
    w.pass().await;
    assert_eq!(
        w.channel.assignments().len(),
        count + 1,
        "released, the organization runs again"
    );
    let holds = w.ok("hold.list", json!({})).await;
    assert_eq!(holds["items"], json!([]), "no hold is left");
    w.test.drop().await;
}

#[tokio::test]
async fn a_steering_message_the_run_never_took_becomes_a_trigger() {
    let Some(mut w) = world().await else {
        return;
    };
    let team = w.team("Development").await;
    let issue = w.issue("Add the export", Some(&team), "high").await;
    w.pass().await;
    let comment = w
        .ok(
            "comment.add",
            json!({ "issue": issue, "body": "Use CSV.", "delivery": "steer" }),
        )
        .await;
    assert!(
        keys(&w.queue(&team).await).is_empty(),
        "a steering message is for the active run"
    );
    w.end(&issue, None, None).await;
    let comments = w.ok("comment.list", json!({ "issue": issue })).await;
    assert_eq!(comments["items"][0]["id"], comment["comment"]["id"]);
    assert_eq!(comments["items"][0]["delivery_state"], "converted");
    w.pass().await;
    assert_eq!(w.last_triggers(), vec![TriggerKind::Comment]);
    w.test.drop().await;
}

#[tokio::test]
async fn a_comment_wakes_an_idle_team_until_it_is_withdrawn() {
    let Some(mut w) = world().await else {
        return;
    };
    let team = w.team("Support").await;
    let issue = w.issue("Customer question", Some(&team), "medium").await;
    w.pass().await;
    w.end(&issue, None, None).await;

    let withdrawn = w
        .ok(
            "comment.add",
            json!({ "issue": issue, "body": "Wait, never mind." }),
        )
        .await;
    w.ok(
        "comment.cancel",
        json!({ "comment_id": withdrawn["comment"]["id"] }),
    )
    .await;
    w.pass().await;
    assert_eq!(
        w.channel.assignments().len(),
        1,
        "a withdrawn comment wakes nobody"
    );

    let comment = w
        .ok(
            "comment.add",
            json!({ "issue": issue, "body": "One more thing." }),
        )
        .await;
    w.pass().await;
    assert_eq!(w.channel.assignments().len(), 2);
    assert_eq!(
        w.channel.assignments()[1].triggers[0]
            .comment_id
            .unwrap()
            .to_string(),
        comment["comment"]["id"].as_str().unwrap()
    );
    let comments = w.ok("comment.list", json!({ "issue": issue })).await;
    assert_eq!(comments["items"][1]["delivery_state"], "delivered");
    w.test.drop().await;
}

/// RUN-2, US-15.5: a sub-issue that becomes blocked wakes the issue waiting on it, so a parent
/// never sits on a wait that can no longer end in work.
#[tokio::test]
async fn us_15_5_a_blocked_sub_issue_wakes_the_issue_waiting_on_it() {
    let Some(mut w) = world().await else {
        return;
    };
    let team = w.team("Management").await;
    let parent = w.issue("Launch the product", Some(&team), "high").await;
    let sub = w.issue("Write the copy", None, "medium").await;
    w.pass().await;
    w.wait(&parent, WaitKind::Issue, |spec| {
        spec.waited_issue_id = Some(sub.parse().unwrap());
    })
    .await;
    assert_eq!(w.end(&parent, None, None).await["outcome"], "waiting");
    let ended = w.channel.assignments().len();

    w.ok("issue.update", json!({ "issue": sub, "status": "blocked" }))
        .await;
    w.pass().await;
    assert_eq!(
        w.channel.assignments().len(),
        ended + 1,
        "a blocked sub-issue wakes its parent"
    );
    let run = &w.channel.assignments()[ended];
    assert_eq!(run.issue_id.to_string(), parent);
    assert_eq!(w.last_triggers(), vec![TriggerKind::SubIssue]);
    assert_eq!(run.triggers[0].payload["detail"]["status"], "blocked");
    w.test.drop().await;
}

/// ISS-3, US-14.3: a comment addressed to the assigned team by mentioning a member starts a run
/// of that team, names the comment as its trigger, and puts the mention in the member's inbox.
#[tokio::test]
async fn us_14_3_a_mention_on_an_assigned_issue_starts_the_team_and_tells_the_member() {
    let Some(mut w) = world().await else {
        return;
    };
    let team = w.team("Support").await;
    let issue = w.issue("Customer question", Some(&team), "medium").await;
    w.pass().await;
    w.end(&issue, None, None).await;
    assert_eq!(w.channel.assignments().len(), 1);

    let mentioned = member(&w).await;
    let body = "Ada, can you take this one?";
    let comment = w
        .ok(
            "comment.add",
            json!({ "issue": issue, "body": body, "mentions": [mentioned.member_id()] }),
        )
        .await;
    w.pass().await;
    assert_eq!(
        w.channel.assignments().len(),
        2,
        "a mention addressed to the assigned team wakes it"
    );
    let assignment = &w.channel.assignments()[1];
    assert_eq!(
        assignment.triggers.len(),
        1,
        "the run reacts to the comment and nothing else"
    );
    assert_eq!(assignment.triggers[0].kind, TriggerKind::Comment);
    assert_eq!(
        assignment.triggers[0].comment_id.unwrap().to_string(),
        comment["comment"]["id"].as_str().unwrap()
    );
    assert_eq!(
        assignment.triggers[0].actor_member_id,
        Some(w.org.principal.member_id())
    );

    let inbox = w
        .call_as(&mentioned, "notification.list", json!({ "filter": "all" }))
        .await
        .unwrap();
    assert_eq!(w.runs(&issue).await.len(), 2);
    assert_eq!(w.runs(&issue).await[0]["state"], "starting");
    assert_eq!(inbox["items"][0]["parts"]["kind"], "mention", "{inbox}");
    assert_eq!(inbox["items"][0]["title"], format!("Mentioned: {body}"));
    assert_eq!(inbox["items"][0]["issue"]["id"], json!(issue));
    w.test.drop().await;
}

#[tokio::test]
async fn reports_from_another_attempt_change_nothing_and_a_refusal_requeues_the_run() {
    let Some(mut w) = world().await else {
        return;
    };
    let team = w.team("Development").await;
    let issue = w.issue("Build the thing", Some(&team), "medium").await;
    w.pass().await;
    let run = w.run(&issue).await;
    let id: RunId = run["id"].as_str().unwrap().parse().unwrap();

    let ended = RunReport::Ended {
        failure: None,
        note: None,
    };
    w.test
        .platform
        .report_run(w.org.id, id, 2, ended)
        .await
        .unwrap();
    assert_eq!(
        w.run(&issue).await["state"],
        "starting",
        "a report from attempt 2 is fenced"
    );

    w.report(
        &run,
        RunReport::Refused {
            reason: RunBlockedReason::DiskPressure,
        },
    )
    .await;
    let refused = w.run(&issue).await;
    assert_eq!(refused["state"], "queued");
    assert_eq!(refused["blocked_reason"], "disk_pressure");

    w.channel
        .refuse
        .store(true, std::sync::atomic::Ordering::SeqCst);
    w.pass().await;
    let offline = w.run(&issue).await;
    assert_eq!(offline["state"], "queued");
    assert_eq!(offline["blocked_reason"], "worker_offline");
    assert_eq!(
        offline["attempt"], 1,
        "an assignment that was never sent spends no attempt"
    );

    w.channel
        .refuse
        .store(false, std::sync::atomic::Ordering::SeqCst);
    w.pass().await;
    assert_eq!(w.channel.assignments().last().unwrap().attempt, 2);
    assert_eq!(w.run(&issue).await["blocked_reason"], Value::Null);
    w.test.drop().await;
}

/// Listings show a member only what they may see (section 5.3): no run, hold, or wait reveals
/// the id or key of an issue, team, or project in a private project, and a team's waits come in
/// one call.
#[tokio::test]
async fn listings_show_a_member_only_what_they_may_see() {
    let Some(mut w) = world().await else {
        return;
    };
    let team = w.team("Core").await;
    let open = w.issue("Shared work", Some(&team), "medium").await;
    let private = w
        .ok(
            "project.create",
            json!({ "name": "Secret", "key": "SEC", "visibility": "private" }),
        )
        .await;
    let hidden_team = w
        .ok(
            "team.create",
            json!({ "project_id": private["id"], "name": "Hidden", "harness": "codex",
                "lead": { "name": "Hidden lead" } }),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let hidden = w
        .ok(
            "issue.create",
            json!({ "title": "Hidden work", "assignee_team_id": hidden_team,
                "project_id": private["id"] }),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    w.pass().await;
    let hidden_run = w.run(&hidden).await;
    w.wait(&open, WaitKind::Issue, |spec| {
        spec.waited_issue_id = Some(hidden.parse().unwrap());
    })
    .await;
    w.wait(&open, WaitKind::Timer, |spec| {
        spec.due_at = Some(OffsetDateTime::now_utc() + time::Duration::hours(1));
    })
    .await;
    for scope in [
        json!({ "issue": hidden }),
        json!({ "team_id": hidden_team }),
        json!({ "project_id": private["id"] }),
    ] {
        w.ok("hold.place", scope).await;
    }

    let m = member(&w).await;
    let not_found = |result: gremlet_core::Result<Value>| {
        assert_eq!(result.unwrap_err().code, ErrorCode::NotFound);
    };
    not_found(
        w.call_as(&m, "team.queue", json!({ "team_id": hidden_team }))
            .await,
    );
    not_found(
        w.call_as(&m, "run.get", json!({ "run_id": hidden_run["id"] }))
            .await,
    );
    not_found(
        w.call_as(&m, "team.waits", json!({ "team_id": hidden_team }))
            .await,
    );
    not_found(w.call_as(&m, "wait.list", json!({ "issue": hidden })).await);
    not_found(
        w.call_as(&m, "hold.list", json!({ "project_id": private["id"] }))
            .await,
    );

    let runs = w.call_as(&m, "run.list", json!({})).await.unwrap();
    let run_issues: Vec<&Value> = runs["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["issue_id"])
        .collect();
    assert!(
        run_issues.iter().all(|issue| *issue != hidden.as_str()),
        "{runs}"
    );
    assert_eq!(
        w.ok("run.list", json!({})).await["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    let holds = w.call_as(&m, "hold.list", json!({})).await.unwrap();
    assert_eq!(holds["items"], json!([]), "{holds}");
    assert_eq!(
        w.ok("hold.list", json!({})).await["items"]
            .as_array()
            .unwrap()
            .len(),
        3
    );

    let waits = w
        .call_as(&m, "team.waits", json!({ "team_id": team }))
        .await
        .unwrap();
    let items = waits["items"].as_array().unwrap();
    assert_eq!(items.len(), 2, "{waits}");
    assert!(items.iter().all(|wait| wait["issue_id"] == open.as_str()));
    assert!(items.iter().all(|wait| wait["issue_key"] == "CORE-1"));
    let on_issue = items.iter().find(|wait| wait["kind"] == "issue").unwrap();
    assert_eq!(on_issue["waited_issue_id"], Value::Null, "{waits}");
    let as_admin = w.ok("team.waits", json!({ "team_id": team })).await;
    let on_issue = as_admin["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|wait| wait["kind"] == "issue")
        .unwrap();
    assert_eq!(on_issue["waited_issue_id"], hidden.as_str());

    let one = w
        .call_as(&m, "wait.list", json!({ "issue": open }))
        .await
        .unwrap();
    assert_eq!(one["items"].as_array().unwrap().len(), 2);
    assert!(
        one["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|wait| wait["waited_issue_id"].is_null()),
        "{one}"
    );
    w.test.drop().await;
}

/// TMW-126: a team is not archived while it has a run that has not ended. Once the run ends,
/// archiving unassigns the team's open issues, so they can be assigned or routed again, and
/// leaves its closed ones as they were; archiving it again keeps the time it was archived.
#[tokio::test]
async fn archiving_a_team_waits_for_its_run_and_unassigns_its_open_issues() {
    let Some(mut w) = world().await else {
        return;
    };
    let team = w.team("Dev").await;
    let running = w.issue("Running", Some(&team), "high").await;
    let queued = w.issue("Queued", Some(&team), "low").await;
    let closed = w
        .ok(
            "issue.create",
            json!({ "title": "Closed", "assignee_team_id": team, "status": "done",
                "project_id": w.project }),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    w.pass().await;
    assert_ne!(w.run(&running).await["state"], "ended");
    let refused = w
        .call_as(&w.org.principal, "team.archive", json!({ "team_id": team }))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Conflict);
    assert!(refused.to_string().contains("run"), "{refused}");
    assert_eq!(
        w.ok("team.get", json!({ "team_id": team })).await["archived_at"],
        Value::Null
    );

    assert_eq!(w.end(&running, None, None).await["state"], "ended");
    let archived = w.ok("team.archive", json!({ "team_id": team })).await;
    assert_ne!(archived["archived_at"], Value::Null);
    for issue in [&running, &queued] {
        let issue = w.ok("issue.get", json!({ "issue": issue })).await;
        assert_eq!(issue["assignee_team_id"], Value::Null, "{issue}");
    }
    let closed = w.ok("issue.get", json!({ "issue": closed })).await;
    assert_eq!(closed["assignee_team_id"], json!(team));

    let again = w.ok("team.archive", json!({ "team_id": team })).await;
    assert_eq!(again["archived_at"], archived["archived_at"]);
    w.test.drop().await;
}

/// The id of an issue's newest run.
async fn run_id(w: &World, issue: &str) -> RunId {
    w.run(issue).await["id"].as_str().unwrap().parse().unwrap()
}

/// How the issue's wait was resolved, null while it is open.
async fn resolution(w: &World, issue: &str) -> Value {
    w.ok(
        "wait.list",
        json!({ "issue": issue, "include_resolved": true }),
    )
    .await["items"][0]["resolution"]
        .clone()
}

/// TMW-172: a wait that fails to resolve is skipped and stays open; the other waits resolve,
/// the teams are dispatched in the same pass, and the wait resolves once it can.
#[tokio::test]
async fn a_failing_wait_is_skipped_and_the_pass_goes_on() {
    let Some(mut w) = world().await else {
        return;
    };
    let team = w.team("Development").await;
    let broken = w.issue("Read the old logs", None, "high").await;
    let fine = w.issue("Read the new logs", None, "high").await;
    for issue in [&broken, &fine] {
        w.wait(issue, WaitKind::Timer, |spec| {
            spec.due_at = Some(OffsetDateTime::now_utc() + time::Duration::milliseconds(100));
        })
        .await;
    }
    let wait: WaitId = w.ok("wait.list", json!({ "issue": broken })).await["items"][0]["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    w.test.platform.fail_item(Step::Waits, wait.uuid());
    let queued = w.issue("Ship the release", Some(&team), "high").await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    w.pass().await;
    assert_eq!(resolution(&w, &fine).await, "done");
    assert_eq!(
        resolution(&w, &broken).await,
        Value::Null,
        "the failing wait stays open"
    );
    assert_eq!(w.assigned_issues(), vec![queued], "dispatch ran");

    w.pass().await;
    assert_eq!(
        resolution(&w, &broken).await,
        Value::Null,
        "it waits before its next try"
    );
    w.test.platform.heal_item(Step::Waits, wait.uuid());
    w.pass().await;
    assert_eq!(resolution(&w, &broken).await, "done");
    w.test.drop().await;
}

/// TMW-172: waits that are waiting out their backoff do not fill the step's batch, so a full
/// batch of failing waits does not keep a later wait from resolving.
#[tokio::test]
async fn failing_waits_waiting_out_their_backoff_leave_room_for_the_others() {
    let Some(w) = world().await else {
        return;
    };
    w.test.platform.stop_backoff_clock();
    let broken = w.issue("Read the old logs", None, "high").await;
    let fine = w.issue("Read the new logs", None, "high").await;
    let soon = OffsetDateTime::now_utc() + time::Duration::milliseconds(100);
    let spec = |issue: &str, due_at| WaitSpec {
        issue_id: issue.parse().unwrap(),
        kind: WaitKind::Timer,
        created_by_run_id: None,
        waited_issue_id: None,
        reference: None,
        note: None,
        due_at: Some(due_at),
        max_age: None,
    };
    for _ in 0..100 {
        let wait = w
            .test
            .platform
            .add_wait(w.org.id, spec(&broken, soon))
            .await
            .unwrap();
        w.test.platform.fail_item(Step::Waits, wait.id.uuid());
    }
    w.test
        .platform
        .add_wait(
            w.org.id,
            spec(&fine, soon + time::Duration::milliseconds(10)),
        )
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    w.pass().await;
    assert_eq!(
        resolution(&w, &fine).await,
        Value::Null,
        "the batch held only the failing waits"
    );
    w.pass().await;
    assert_eq!(
        resolution(&w, &fine).await,
        "done",
        "the next batch leaves out the waits waiting before their next try"
    );
    w.test.drop().await;
}

/// TMW-172: a team whose dispatch fails is skipped; the other teams start their runs.
#[tokio::test]
async fn a_team_whose_dispatch_fails_does_not_keep_the_others_from_starting() {
    let Some(mut w) = world().await else {
        return;
    };
    let broken = w.team("Design").await;
    let fine = w.team("Development").await;
    let held = w.issue("Draw the screens", Some(&broken), "high").await;
    let started = w.issue("Build the screens", Some(&fine), "high").await;
    let team: gremlet_core::id::TeamId = broken.parse().unwrap();
    w.test.platform.fail_item(Step::Dispatch, team.uuid());
    w.pass().await;
    assert_eq!(w.assigned_issues(), vec![started.clone()]);
    assert!(w.runs(&held).await.is_empty());

    w.test.platform.heal_item(Step::Dispatch, team.uuid());
    w.pass().await;
    assert_eq!(w.assigned_issues(), vec![started, held]);
    w.test.drop().await;
}

/// TMW-172: a run whose placement fails stays queued; the other runs are sent to their workers.
#[tokio::test]
async fn a_run_whose_placement_fails_does_not_keep_the_others_queued() {
    let Some(mut w) = world().await else {
        return;
    };
    let design = w.team("Design").await;
    let development = w.team("Development").await;
    let held = w.issue("Draw the screens", Some(&design), "high").await;
    let placed = w
        .issue("Build the screens", Some(&development), "high")
        .await;
    for team in [&design, &development] {
        w.test
            .platform
            .dispatch_team(w.org.id, team.parse().unwrap())
            .await
            .unwrap()
            .expect("a run starts");
    }
    let run = run_id(&w, &held).await;
    w.test.platform.fail_item(Step::Placement, run.uuid());
    w.pass().await;
    assert_eq!(w.assigned_issues(), vec![placed.clone()]);
    assert_eq!(
        w.run(&held).await["attempt"],
        0,
        "the failing run is still queued"
    );

    w.test.platform.heal_item(Step::Placement, run.uuid());
    w.pass().await;
    assert_eq!(w.assigned_issues(), vec![placed, held]);
    w.test.drop().await;
}

/// TMW-172: a cancel that fails to be claimed is tried again later; the other cancels are sent
/// and the pass still dispatches.
#[tokio::test]
async fn a_cancel_that_fails_does_not_keep_the_others_from_being_sent() {
    let Some(mut w) = world().await else {
        return;
    };
    let design = w.team("Design").await;
    let development = w.team("Development").await;
    let broken = w.issue("Draw the screens", Some(&design), "high").await;
    let fine = w
        .issue("Build the screens", Some(&development), "high")
        .await;
    w.pass().await;
    for issue in [&broken, &fine] {
        let run = w.run(issue).await;
        w.ok("run.stop", json!({ "run_id": run["id"] })).await;
    }
    let run = run_id(&w, &broken).await;
    w.test.platform.fail_item(Step::Cancels, run.uuid());
    let qa = w.team("Quality").await;
    let queued = w.issue("Test the screens", Some(&qa), "high").await;
    w.pass().await;
    let cancelled = |w: &World| -> Vec<RunId> {
        w.channel
            .cancels()
            .iter()
            .map(|cancel| cancel.run_id)
            .collect()
    };
    assert_eq!(cancelled(&w), vec![run_id(&w, &fine).await]);
    assert_eq!(w.assigned_issues().last(), Some(&queued), "dispatch ran");

    w.test.platform.heal_item(Step::Cancels, run.uuid());
    w.pass().await;
    assert_eq!(cancelled(&w), vec![run_id(&w, &fine).await, run]);
    w.test.drop().await;
}

/// TMW-172: a run that fails to be marked as needing recovery is skipped; the others are marked.
#[tokio::test]
async fn a_run_that_fails_to_be_marked_for_recovery_does_not_stop_the_others() {
    let Some(mut w) = world().await else {
        return;
    };
    let design = w.team("Design").await;
    let development = w.team("Development").await;
    let broken = w.issue("Draw the screens", Some(&design), "high").await;
    let fine = w
        .issue("Build the screens", Some(&development), "high")
        .await;
    w.pass().await;
    sqlx::query("UPDATE run SET state_changed_at = now() - interval '1 hour'")
        .execute(w.test.database().pool())
        .await
        .unwrap();
    let run = run_id(&w, &broken).await;
    w.test.platform.fail_item(Step::NeedsRecovery, run.uuid());
    let qa = w.team("Quality").await;
    let queued = w.issue("Test the screens", Some(&qa), "high").await;
    w.pass().await;
    assert!(w.run(&fine).await["needs_recovery_since"].is_string());
    assert!(w.run(&broken).await["needs_recovery_since"].is_null());
    assert_eq!(w.assigned_issues().last(), Some(&queued), "dispatch ran");

    w.test.platform.heal_item(Step::NeedsRecovery, run.uuid());
    w.pass().await;
    assert!(w.run(&broken).await["needs_recovery_since"].is_string());
    w.test.drop().await;
}
