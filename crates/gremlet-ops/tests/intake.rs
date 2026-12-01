//! Project intake and routing rules (D68, ISS-17, ISS-18, architecture section 5.2): a ready
//! issue without an assignee is assigned by the first matching rule, else to the intake team;
//! the intake lead routes it; a team sends an issue back; and the issue says how it was assigned.

#![allow(clippy::unwrap_used)]

use gremlet_core::ErrorCode;
use gremlet_core::id::{RunId, WorkerId};
use gremlet_core::model::{TriggerKind, Via};
use gremlet_core::principal::Principal;
use gremlet_ops::RunReport;
use gremlet_ops::testing::{OneWorker, RecordingChannel, TestOrganization, TestPlatform};
use serde_json::{Value, json};

/// A trigger a run consumed: its kind, its payload, and whether it carries a comment.
type Trigger = (TriggerKind, Value, bool);

struct World {
    test: TestPlatform,
    org: TestOrganization,
    channel: RecordingChannel,
    scheduler: OneWorker,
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
            json!({ "name": "Core", "key": "CORE" }),
        )
        .await
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    Some(World {
        test,
        org,
        channel: RecordingChannel::default(),
        scheduler: OneWorker(WorkerId::new()),
        project,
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

    async fn refused(&self, name: &str, input: Value, code: ErrorCode) -> String {
        let error = self
            .call_as(&self.org.principal, name, input)
            .await
            .expect_err(name);
        assert_eq!(error.code, code, "{name}: {error}");
        error.to_string()
    }

    /// A team of the project, with its lead's agent id.
    async fn team(&self, name: &str) -> (String, String) {
        let team = self
            .ok(
                "team.create",
                json!({ "project_id": self.project, "name": name, "harness": "codex",
                    "lead": { "name": format!("{name} lead") } }),
            )
            .await;
        (
            team["id"].as_str().unwrap().to_owned(),
            team["agents"][0]["id"].as_str().unwrap().to_owned(),
        )
    }

    async fn intake(&self, intake: Option<&str>, rules: Value) -> Value {
        self.ok(
            "project_intake.set",
            json!({ "project_id": self.project, "intake_team_id": intake, "rules": rules }),
        )
        .await
    }

    async fn create(&self, input: Value) -> Value {
        let mut input = input;
        input["project_id"] = json!(self.project);
        self.ok("issue.create", input).await
    }

    async fn get(&self, issue: &Value) -> Value {
        self.ok("issue.get", json!({ "issue": issue["id"] })).await
    }

    async fn pass(&self) {
        self.test
            .platform
            .orchestrate(self.org.id, &self.scheduler, &self.channel)
            .await
            .unwrap();
    }

    /// The run sent for this issue, by team, with its triggers.
    fn sent(&self, issue: &Value) -> Vec<(String, Vec<Trigger>)> {
        self.channel
            .assignments()
            .into_iter()
            .filter(|assignment| assignment.issue_id.to_string() == issue["id"].as_str().unwrap())
            .map(|assignment| {
                (
                    assignment.team_id.to_string(),
                    assignment
                        .triggers
                        .iter()
                        .map(|trigger| {
                            (
                                trigger.kind,
                                trigger.payload.clone(),
                                trigger.comment_id.is_some(),
                            )
                        })
                        .collect(),
                )
            })
            .collect()
    }
}

/// US-12.7: a ready issue without an assignee goes to the team of the first matching rule, or to
/// the intake team; a backlog issue waits until it leaves the backlog; an issue created with an
/// assignee, or explicitly unassigned, is left alone; a moved or reopened issue is routed.
#[tokio::test]
async fn us_12_7_a_ready_issue_without_an_assignee_is_routed_by_the_first_matching_rule_else_to_intake()
 {
    let Some(w) = world().await else {
        return;
    };
    let (front, _) = w.team("Front").await;
    let (web, _) = w.team("Web").await;
    let (docs, _) = w.team("Docs").await;
    let set = w
        .intake(
            Some(&front),
            json!([{ "labels": ["frontend"], "team_id": web },
                   { "labels": ["docs", "Frontend"], "team_id": docs }]),
        )
        .await;
    assert_eq!(set["intake_team_id"], front);
    assert_eq!(set["rules"][1]["labels"], json!(["docs", "Frontend"]));
    assert_eq!(
        w.ok("project_intake.get", json!({ "project_id": w.project }))
            .await,
        set
    );

    let both = w
        .create(json!({ "title": "Fix the header", "labels": ["FRONTEND", "docs"] }))
        .await;
    assert_eq!(
        both["assignee_team_id"], web,
        "the first matching rule wins, ignoring case"
    );
    let docs_only = w
        .create(json!({ "title": "Write the guide", "labels": ["docs"] }))
        .await;
    assert_eq!(docs_only["assignee_team_id"], docs);
    let unmatched = w
        .create(json!({ "title": "Something is off", "labels": ["bug"] }))
        .await;
    assert_eq!(
        unmatched["assignee_team_id"], front,
        "no rule matches: the intake team"
    );

    let given = w
        .create(json!({ "title": "Mine", "labels": ["frontend"], "assignee_team_id": docs }))
        .await;
    assert_eq!(
        given["assignee_team_id"], docs,
        "an issue created with an assignee is left alone"
    );
    assert_eq!(given["assigned_by"]["how"], "person");

    let backlog = w
        .create(json!({ "title": "Later", "labels": ["frontend"], "status": "backlog" }))
        .await;
    assert_eq!(
        backlog["assignee_team_id"],
        Value::Null,
        "a backlog issue is not routed"
    );
    let ready = w
        .ok(
            "issue.update",
            json!({ "issue": backlog["id"], "status": "todo" }),
        )
        .await;
    assert_eq!(
        ready["assignee_team_id"], web,
        "it is routed as it leaves the backlog"
    );

    let unassigned = w.ok("issue.assign", json!({ "issue": ready["id"] })).await;
    assert_eq!(
        unassigned["assignee_team_id"],
        Value::Null,
        "an explicit unassignment holds"
    );
    let edited = w
        .ok(
            "issue.update",
            json!({ "issue": ready["id"], "title": "Later, renamed" }),
        )
        .await;
    assert_eq!(edited["assignee_team_id"], Value::Null);

    let closed = w
        .ok(
            "issue.update",
            json!({ "issue": ready["id"], "status": "done" }),
        )
        .await;
    assert_eq!(closed["assignee_team_id"], Value::Null);
    let reopened = w
        .ok(
            "issue.update",
            json!({ "issue": ready["id"], "status": "todo" }),
        )
        .await;
    assert_eq!(
        reopened["assignee_team_id"], web,
        "an issue reopened without an assignee is routed"
    );

    let elsewhere = w
        .ok("project.create", json!({ "name": "Other", "key": "OTHER" }))
        .await;
    let stray = w
        .ok(
            "issue.create",
            json!({ "title": "Stray", "project_id": elsewhere["id"], "labels": ["bug"] }),
        )
        .await;
    assert_eq!(
        stray["assignee_team_id"],
        Value::Null,
        "a project without intake routes nothing"
    );
    let moved = w
        .ok(
            "issue.move",
            json!({ "issue": stray["id"], "project_id": w.project }),
        )
        .await;
    assert_eq!(
        moved["assignee_team_id"], front,
        "moved into a project with intake, it is routed"
    );
    w.test.drop().await;
}

/// US-12.8: an assignment by a rule or to intake is an ordinary one that starts the team's lead,
/// and the issue and its history say how each assignment was made.
#[tokio::test]
async fn us_12_8_routing_is_an_ordinary_assignment_and_the_history_says_how() {
    let Some(w) = world().await else {
        return;
    };
    let (front, _) = w.team("Front").await;
    let (web, _) = w.team("Web").await;
    w.intake(
        Some(&front),
        json!([{ "labels": ["frontend"], "team_id": web }]),
    )
    .await;

    let ruled = w
        .create(json!({ "title": "Fix the header", "labels": ["frontend"] }))
        .await;
    let intake = w.create(json!({ "title": "Something is off" })).await;
    w.pass().await;
    let sent = w.sent(&ruled);
    assert_eq!(sent.len(), 1, "the rule's team gets a run");
    assert_eq!(sent[0].0, web);
    assert_eq!(sent[0].1[0].0, TriggerKind::Assignment);
    assert_eq!(sent[0].1[0].1["routing"], "rule");
    let sent = w.sent(&intake);
    assert_eq!(sent.len(), 1, "the intake team gets a run");
    assert_eq!(sent[0].0, front);
    assert_eq!(sent[0].1[0].1["routing"], "intake");

    let how = &ruled["assigned_by"];
    assert_eq!(how["how"], "rule");
    assert_eq!(how["team_id"], web);
    assert_eq!(how["rule_position"], 1);
    assert_eq!(how["rule_labels"], json!(["frontend"]));
    assert_eq!(intake["assigned_by"]["how"], "intake");
    assert_eq!(intake["assigned_by"]["team_id"], front);

    let member = w.org.principal.member_id().to_string();
    w.ok(
        "issue.assign",
        json!({ "issue": intake["id"], "team_id": web }),
    )
    .await;
    let history = w
        .ok("issue.assignments", json!({ "issue": intake["id"] }))
        .await;
    let items = history["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["how"], "person", "newest first");
    assert_eq!(items[0]["team_id"], web);
    assert_eq!(items[0]["by_member_id"], member);
    assert_eq!(items[1]["how"], "intake");
    assert_eq!(w.get(&intake).await["assigned_by"]["how"], "person");
    w.test.drop().await;
}

/// US-12.9: the intake lead routes the issue on, and an issue sent back to intake with a
/// comment goes to the intake team, whose lead gets the comment with the issue. A team's own
/// send-back and the intake lead's reassignment through the toolset are in the toolset suite.
#[tokio::test]
async fn us_12_9_an_issue_sent_back_goes_to_intake_with_its_reason_and_is_routed_again() {
    let Some(w) = world().await else {
        return;
    };
    let (front, _) = w.team("Front").await;
    let (web, _) = w.team("Web").await;
    let (docs, _) = w.team("Docs").await;
    w.intake(
        Some(&front),
        json!([{ "labels": ["frontend"], "team_id": web }]),
    )
    .await;

    let issue = w
        .create(json!({ "title": "Billing total is off", "labels": ["frontend"] }))
        .await;
    assert_eq!(issue["assignee_team_id"], web);
    w.pass().await;

    let back = w
        .ok(
            "issue.send_back",
            json!({ "issue": issue["id"], "comment": "This is billing work, not frontend." }),
        )
        .await;
    assert_eq!(back["assignee_team_id"], front);
    assert_eq!(back["assigned_by"]["how"], "send_back");
    assert_eq!(
        back["assigned_by"]["by_member_id"],
        w.org.principal.member_id().to_string()
    );
    let comment = back["assigned_by"]["comment_id"].clone();
    let comments = w.ok("comment.list", json!({ "issue": issue["id"] })).await;
    assert!(
        comments["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == comment
                && item["body"] == "This is billing work, not frontend."),
        "the reason is posted on the issue: {comments}"
    );
    let runs = w.ok("run.list", json!({ "issue": issue["id"] })).await;
    assert_eq!(runs["items"][0]["team_id"], web);
    assert_eq!(
        runs["items"][0]["stop_reason"], "reassigned",
        "the web team's run stops: {runs}"
    );
    let stopped: RunId = runs["items"][0]["id"].as_str().unwrap().parse().unwrap();
    w.test
        .platform
        .report_run(
            w.org.id,
            stopped,
            1,
            RunReport::Ended {
                failure: None,
                note: None,
            },
        )
        .await
        .unwrap();
    w.refused(
        "issue.send_back",
        json!({ "issue": issue["id"], "comment": "Again." }),
        ErrorCode::Conflict,
    )
    .await;

    for _ in 0..3 {
        w.pass().await;
    }
    let sent = w.sent(&issue);
    let (team, triggers) = sent.last().unwrap();
    assert_eq!(team, &front, "the intake lead gets the issue: {sent:?}");
    let (kind, payload, with_comment) = &triggers[0];
    assert_eq!(*kind, TriggerKind::Assignment);
    assert_eq!(payload["routing"], "send_back");
    assert!(with_comment, "the send-back's comment comes with it");

    let routed = w
        .ok(
            "issue.assign",
            json!({ "issue": issue["id"], "team_id": docs }),
        )
        .await;
    assert_eq!(routed["assignee_team_id"], docs);
    let history = w
        .ok("issue.assignments", json!({ "issue": issue["id"] }))
        .await;
    let hows: Vec<_> = history["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["how"].clone())
        .collect();
    assert_eq!(
        hows,
        vec![json!("person"), json!("send_back"), json!("rule")]
    );

    let elsewhere = w
        .ok("project.create", json!({ "name": "Other", "key": "OTHER" }))
        .await;
    let stray = w
        .ok(
            "issue.create",
            json!({ "title": "Stray", "project_id": elsewhere["id"] }),
        )
        .await;
    let refused = w
        .refused(
            "issue.send_back",
            json!({ "issue": stray["id"], "comment": "Why?" }),
            ErrorCode::Conflict,
        )
        .await;
    assert!(refused.contains("no intake team"), "{refused}");
    w.test.drop().await;
}

/// US-12.10: with routing rules, no rule matching and no intake team, the issue says at once that
/// nothing will start, until the cause clears.
#[tokio::test]
async fn us_12_10_an_issue_routing_cannot_place_says_nothing_will_start() {
    let Some(w) = world().await else {
        return;
    };
    let (web, _) = w.team("Web").await;
    w.intake(None, json!([{ "labels": ["frontend"], "team_id": web }]))
        .await;

    let issue = w
        .create(json!({ "title": "Something is off", "labels": ["bug"] }))
        .await;
    assert_eq!(issue["assignee_team_id"], Value::Null);
    let statement = issue["unrouted"]
        .as_str()
        .expect("the issue says why nothing starts");
    assert!(statement.contains("nothing will start"), "{statement}");
    let backlog = w
        .create(json!({ "title": "Later", "status": "backlog" }))
        .await;
    assert_eq!(
        backlog["unrouted"],
        Value::Null,
        "a backlog issue is not waiting to be routed"
    );

    w.intake(None, json!([])).await;
    assert_eq!(
        w.get(&issue).await["unrouted"],
        Value::Null,
        "a project with neither rules nor intake says nothing, as before"
    );
    w.test.drop().await;
}

/// Only owners and admins set a project's intake; its teams must be the project's and active.
#[tokio::test]
async fn only_owners_and_admins_set_an_intake_of_the_projects_own_active_teams() {
    let Some(w) = world().await else {
        return;
    };
    let (web, _) = w.team("Web").await;
    let other = w
        .ok("project.create", json!({ "name": "Other", "key": "OTHER" }))
        .await;
    let outsider = w
        .ok(
            "team.create",
            json!({ "project_id": other["id"], "name": "Outsider", "harness": "codex",
                "lead": { "name": "Outsider lead" } }),
        )
        .await;
    w.refused(
        "project_intake.set",
        json!({ "project_id": w.project, "intake_team_id": outsider["id"] }),
        ErrorCode::InvalidInput,
    )
    .await;
    w.refused(
        "project_intake.set",
        json!({ "project_id": w.project, "rules": [{ "labels": [], "team_id": web }] }),
        ErrorCode::InvalidInput,
    )
    .await;
    let rules: Vec<Value> = (0..51)
        .map(|_| json!({ "labels": ["x"], "team_id": web }))
        .collect();
    w.refused(
        "project_intake.set",
        json!({ "project_id": w.project, "rules": rules }),
        ErrorCode::InvalidInput,
    )
    .await;

    w.ok("team.archive", json!({ "team_id": web })).await;
    w.refused(
        "project_intake.set",
        json!({ "project_id": w.project, "intake_team_id": web }),
        ErrorCode::Conflict,
    )
    .await;
    w.test.drop().await;
}
