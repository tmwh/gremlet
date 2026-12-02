//! The dispatcher's two locks under concurrency (architecture section 5.3, ADR-0014, WP-05):
//! several dispatcher processes and in-process instances work one organization at the same
//! time, without the per-organization claim that would serialize them, while triggers keep
//! arriving. Each team still runs one issue at a time, each issue is run by one team at a time,
//! and every trigger is consumed by exactly one run.

#![allow(clippy::unwrap_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use gremlet_core::id::{OrganizationId, WorkerId};
use gremlet_core::model::Via;
use gremlet_ops::testing::{OneWorker, TestPlatform, master_key};
use gremlet_ops::{
    ChannelError, Keyring, Platform, RunAssignment, RunCancel, RunChannel, RunReport,
};
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

const URL: &str = "GREMLET_TEST_DISPATCHER_URL";
const ORG: &str = "GREMLET_TEST_DISPATCHER_ORG";
const FOR_MILLIS: &str = "GREMLET_TEST_DISPATCHER_MILLIS";

/// A worker that takes every run and finishes it a moment later, from whichever process
/// dispatched it. The note names the process.
struct Finisher {
    platform: Arc<Platform>,
    errors: Arc<Mutex<Vec<String>>>,
    tasks: Mutex<Vec<tokio::task::JoinHandle<()>>>,
}

impl Finisher {
    fn new(platform: Arc<Platform>) -> Self {
        Self {
            platform,
            errors: Arc::default(),
            tasks: Mutex::default(),
        }
    }

    async fn finish(&self) {
        let tasks: Vec<_> = std::mem::take(&mut *self.tasks.lock().unwrap());
        for task in tasks {
            task.await.unwrap();
        }
        let errors = self.errors.lock().unwrap();
        assert!(errors.is_empty(), "reports failed: {errors:?}");
    }
}

#[async_trait]
impl RunChannel for Finisher {
    async fn assign(&self, assignment: RunAssignment) -> Result<(), ChannelError> {
        let platform = self.platform.clone();
        let errors = self.errors.clone();
        let task = tokio::spawn(async move {
            let RunAssignment {
                org_id,
                run_id,
                attempt,
                ..
            } = assignment;
            let running = platform
                .report_run(org_id, run_id, attempt, RunReport::Running)
                .await;
            tokio::time::sleep(Duration::from_millis(u64::from(attempt) * 3)).await;
            let ended = platform
                .report_run(
                    org_id,
                    run_id,
                    attempt,
                    RunReport::Ended {
                        failure: None,
                        note: Some(format!("process {}", std::process::id())),
                    },
                )
                .await;
            for result in [running, ended] {
                if let Err(error) = result {
                    errors.lock().unwrap().push(error.to_string());
                }
            }
        });
        self.tasks.lock().unwrap().push(task);
        Ok(())
    }

    async fn cancel(&self, _: RunCancel) -> Result<(), ChannelError> {
        Ok(())
    }
}

/// Dispatches one organization in a loop for a while, as a separate dispatcher would.
async fn dispatch_for(platform: Arc<Platform>, org: OrganizationId, duration: Duration) {
    let finisher = Finisher::new(platform.clone());
    let scheduler = OneWorker(WorkerId::new());
    let until = Instant::now() + duration;
    while Instant::now() < until {
        platform
            .orchestrate(org, &scheduler, &finisher)
            .await
            .unwrap_or_else(|error| panic!("a dispatch pass failed: {error}"));
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    finisher.finish().await;
}

/// The body of each dispatcher process the main test starts. Without its environment it does
/// nothing.
#[tokio::test]
async fn dispatcher_process() {
    let Ok(url) = std::env::var(URL) else {
        return;
    };
    let org: OrganizationId = std::env::var(ORG).unwrap().parse().unwrap();
    let millis: u64 = std::env::var(FOR_MILLIS).unwrap().parse().unwrap();
    let platform = Arc::new(
        Platform::connect(&url, 8, Keyring::new(master_key()))
            .await
            .unwrap(),
    );
    dispatch_for(platform, org, Duration::from_millis(millis)).await;
}

fn at(value: &Value) -> OffsetDateTime {
    OffsetDateTime::parse(value.as_str().unwrap(), &Rfc3339).unwrap()
}

#[tokio::test]
async fn several_dispatchers_start_one_run_per_team_and_per_issue() {
    if std::env::var(URL).is_ok() {
        return;
    }
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("busy", "BUSY").await;
    let call = |name: &'static str, input: Value| {
        let platform = test.platform.clone();
        let principal = org.principal.clone();
        async move {
            platform
                .call(principal, Via::Api, name, input)
                .await
                .unwrap_or_else(|error| panic!("{name}: {error}"))
        }
    };
    let project = call("project.create", json!({ "name": "Work", "key": "WORK" })).await;
    let mut teams = Vec::new();
    for index in 0..6 {
        let team = call(
            "team.create",
            json!({ "project_id": project["id"], "name": format!("Team {index}"),
                "harness": "codex", "lead": { "name": format!("Lead {index}") } }),
        )
        .await;
        teams.push(team["id"].as_str().unwrap().to_owned());
    }
    let priorities = ["urgent", "high", "medium", "low", "none"];
    let mut issues = Vec::new();
    for index in 0..48 {
        let issue = call(
            "issue.create",
            json!({ "title": format!("Issue {index}"), "assignee_team_id": teams[index % teams.len()],
                "priority": priorities[index % priorities.len()] }),
        )
        .await;
        issues.push(issue["id"].as_str().unwrap().to_owned());
    }

    let busy = Duration::from_secs(5);
    let children: Vec<_> = (0..3)
        .map(|_| {
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "dispatcher_process", "--nocapture"])
                .env(URL, test.database_url())
                .env(ORG, org.id.to_string())
                .env(FOR_MILLIS, busy.as_millis().to_string())
                .spawn()
                .unwrap()
        })
        .collect();
    let replicas = [
        Arc::new(test.replica().await),
        Arc::new(test.replica().await),
    ];
    let local: Vec<_> = replicas
        .iter()
        .map(|replica| tokio::spawn(dispatch_for(replica.clone(), org.id, busy)))
        .collect();

    // People keep commenting while the dispatchers work.
    for (index, issue) in issues.iter().enumerate().take(36) {
        call(
            "comment.add",
            json!({ "issue": issue, "body": format!("Also {index}") }),
        )
        .await;
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    for task in local {
        task.await.unwrap();
    }
    for mut child in children {
        assert!(
            child.wait().unwrap().success(),
            "a dispatcher process failed"
        );
    }
    // Dispatch until every team's queue is empty: whatever was queued is run, however long the
    // machine takes. The deadline only reports a dispatcher that leaves work ready.
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let mut idle = true;
        for team in &teams {
            let queue = call("team.queue", json!({ "team_id": team })).await;
            idle &= queue["state"] == "idle";
        }
        if idle {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "every queued issue was run: a dispatcher left its team's queue ready"
        );
        dispatch_for(test.platform.clone(), org.id, Duration::from_millis(250)).await;
    }

    let mut by_team: BTreeMap<String, Vec<(OffsetDateTime, OffsetDateTime)>> = BTreeMap::new();
    let mut processes = BTreeSet::new();
    let mut total = 0;
    for issue in &issues {
        let runs = call("run.list", json!({ "issue": issue, "limit": 100 })).await;
        let runs = runs["items"].as_array().unwrap();
        assert!(!runs.is_empty(), "{issue} was run");
        let mut spans: Vec<_> = runs
            .iter()
            .map(|run| {
                assert_eq!(run["state"], "ended", "{run}");
                assert_eq!(run["outcome"], "finished", "{run}");
                processes.insert(run["note"].as_str().unwrap().to_owned());
                let span = (at(&run["started_at"]), at(&run["ended_at"]));
                by_team
                    .entry(run["team_id"].as_str().unwrap().to_owned())
                    .or_default()
                    .push(span);
                span
            })
            .collect();
        total += spans.len();
        spans.sort();
        for pair in spans.windows(2) {
            assert!(pair[1].0 >= pair[0].1, "two runs of {issue} overlapped");
        }
    }
    for (team, mut spans) in by_team {
        spans.sort();
        for pair in spans.windows(2) {
            assert!(pair[1].0 >= pair[0].1, "two runs of team {team} overlapped");
        }
    }
    for team in &teams {
        let queue = call("team.queue", json!({ "team_id": team })).await;
        assert_eq!(
            queue["state"], "idle",
            "every trigger was consumed: {queue}"
        );
    }
    assert!(total >= issues.len());
    assert!(
        processes.len() >= 2,
        "runs were dispatched from several processes: {processes:?}"
    );
    test.drop().await;
}
