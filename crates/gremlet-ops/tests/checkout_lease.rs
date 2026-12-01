//! The checkout lease of the shared and existing modes (architecture section 7.7, WRK-26): on one
//! worker, a project's writing teams take its one checkout in turns. The run that waits says so
//! with a named cause and the issue that holds the checkout, and starts when that run leaves the
//! worker. Story US-19, test 3; its end-to-end form waits for the gateway's run frames.

#![allow(clippy::unwrap_used)]

use gremlet_core::id::{RunId, WorkerId};
use gremlet_core::model::{RunBlockedReason, Via};
use gremlet_ops::RunReport;
use gremlet_ops::testing::{OneWorker, RecordingChannel, TestOrganization, TestPlatform};
use serde_json::{Value, json};

struct World {
    test: TestPlatform,
    org: TestOrganization,
    channel: RecordingChannel,
    scheduler: OneWorker,
    project: String,
}

impl World {
    async fn new() -> Option<Self> {
        let test = TestPlatform::new().await?;
        let org = test.organization("acme", "ACME").await;
        test.open_worker_pairing("ATLAS234", "atlas").await;
        let mut world = Self {
            test,
            org,
            channel: RecordingChannel::default(),
            scheduler: OneWorker(WorkerId::new()),
            project: String::new(),
        };
        let worker = world
            .ok("worker_pairing.confirm", json!({ "code": "atla-s234" }))
            .await;
        world.scheduler = OneWorker(worker["id"].as_str().unwrap().parse().unwrap());
        let project = world
            .ok(
                "project.create",
                json!({ "name": "Gremlet", "key": "GRM", "repository": {
                    "provider": "git", "remote_url": "https://example.com/gremlet.git",
                    "default_branch": "main" } }),
            )
            .await;
        world.project = project["id"].as_str().unwrap().to_owned();
        Some(world)
    }

    async fn ok(&self, name: &str, input: Value) -> Value {
        self.test
            .platform
            .call(self.org.principal.clone(), Via::Api, name, input)
            .await
            .unwrap_or_else(|error| panic!("{name}: {error}"))
    }

    async fn team(&self, name: &str, access: &str) -> String {
        let team = self
            .ok(
                "team.create",
                json!({ "project_id": self.project, "name": name, "harness": "codex",
                    "repo_access": access, "lead": { "name": format!("{name} lead") } }),
            )
            .await;
        team["id"].as_str().unwrap().to_owned()
    }

    async fn issue(&self, title: &str, team: &str) -> String {
        let issue = self
            .ok(
                "issue.create",
                json!({ "title": title, "assignee_team_id": team, "project_id": self.project }),
            )
            .await;
        issue["id"].as_str().unwrap().to_owned()
    }

    async fn pass(&self) {
        self.test
            .platform
            .orchestrate(self.org.id, &self.scheduler, &self.channel)
            .await
            .unwrap();
    }

    async fn run(&self, issue: &str) -> Value {
        self.ok("run.list", json!({ "issue": issue })).await["items"][0].clone()
    }

    async fn report(&self, issue: &str, report: RunReport) {
        let run = self.run(issue).await;
        let id: RunId = run["id"].as_str().unwrap().parse().unwrap();
        let attempt = u32::try_from(run["attempt"].as_u64().unwrap()).unwrap();
        self.test
            .platform
            .report_run(self.org.id, id, attempt, report)
            .await
            .unwrap();
    }

    fn assigned(&self) -> Vec<String> {
        self.channel
            .assignments()
            .iter()
            .map(|a| a.issue_id.to_string())
            .collect()
    }
}

/// US-19.3, platform side: with the shared-checkout mode on a worker, a second writing team's
/// run waits as `checkout_busy` naming the issue that holds the checkout, and starts when that
/// run ends. A team that does not write never waits for the checkout.
#[tokio::test]
async fn us_19_3_a_second_writing_team_waits_for_the_shared_checkout() {
    let Some(w) = World::new().await else {
        return;
    };
    w.ok(
        "workspace_policy.set",
        json!({ "project_id": w.project, "worker_id": w.scheduler.0, "mode": "shared" }),
    )
    .await;
    let core = w.team("Core", "write").await;
    let web = w.team("Web", "write").await;
    let research = w.team("Research", "none").await;
    let first = w.issue("Rework the parser", &core).await;
    let second = w.issue("Restyle the buttons", &web).await;
    let third = w.issue("Survey the options", &research).await;
    w.pass().await;

    let assigned = w.assigned();
    assert!(assigned.contains(&first), "{assigned:?}");
    assert!(
        assigned.contains(&third),
        "a team without write access takes no lease"
    );
    assert!(!assigned.contains(&second), "{assigned:?}");
    let waiting = w.run(&second).await;
    assert_eq!(waiting["state"], "queued");
    assert_eq!(waiting["blocked_reason"], "checkout_busy");
    assert_eq!(waiting["blocked_by_issue_id"], first.as_str());

    w.report(&first, RunReport::Running).await;
    w.pass().await;
    assert!(!w.assigned().contains(&second), "the holder still runs");

    w.report(
        &first,
        RunReport::Ended {
            failure: None,
            note: Some("Parser reworked".into()),
        },
    )
    .await;
    w.pass().await;
    assert_eq!(w.assigned().last(), Some(&second));
    let started = w.run(&second).await;
    assert_eq!(started["state"], "starting");
    assert_eq!(started["blocked_reason"], Value::Null);
    assert_eq!(started["blocked_by_issue_id"], Value::Null);

    // The worker refuses while a background command of another issue lives in the checkout:
    // the run goes back to the queue and gives the lease up, so the issue that comes next can
    // take it.
    w.report(
        &second,
        RunReport::Refused {
            reason: RunBlockedReason::CheckoutBusy,
        },
    )
    .await;
    let refused = w.run(&second).await;
    assert_eq!(refused["state"], "queued");
    assert_eq!(refused["blocked_reason"], "checkout_busy");
    let again = w.issue("Speed up the parser", &core).await;
    w.pass().await;
    assert_eq!(
        w.run(&second).await["state"],
        "starting",
        "the oldest run goes first"
    );
    assert_eq!(w.run(&again).await["blocked_by_issue_id"], second.as_str());
    w.test.drop().await;
}

/// The lease is per worker: with the worktree mode nothing waits.
#[tokio::test]
async fn the_worktree_mode_takes_no_lease() {
    let Some(w) = World::new().await else {
        return;
    };
    let core = w.team("Core", "write").await;
    let web = w.team("Web", "write").await;
    let first = w.issue("Rework the parser", &core).await;
    let second = w.issue("Restyle the buttons", &web).await;
    w.pass().await;
    let assigned = w.assigned();
    assert!(
        assigned.contains(&first) && assigned.contains(&second),
        "{assigned:?}"
    );
    w.test.drop().await;
}
