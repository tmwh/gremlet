//! What runs changed in their issues' workspaces (architecture section 6.5, WP-21): the worker
//! that holds a run's workspace reports each checkout's branch, commits, files and diffs at the
//! run's end, the platform keeps the report, and anyone who may read the issue reads it with
//! issue.changes, issue.change_diff and issue.change_document while the worker is offline. The
//! report sent by a real worker at a run's end is in the gateway's tests.

#![allow(clippy::unwrap_used)]

use gremlet_core::ErrorCode;
use gremlet_core::id::{IssueId, MemberId, RunId, UserId};
use gremlet_core::model::{Role, Via};
use gremlet_core::principal::Principal;
use gremlet_core::worker::WorkerCredential;
use gremlet_ops::testing::{OneWorker, TestOrganization, TestPlatform};
use gremlet_ops::{
    CommitSummary, DiffState, FileChange, FileStatus, Platform, ReportedChanges, RepositoryChanges,
    RunReport,
};
use serde_json::{Value, json};

struct World {
    test: TestPlatform,
    org: TestOrganization,
    worker: WorkerCredential,
    project: Value,
    team: String,
}

async fn world() -> Option<World> {
    let test = TestPlatform::new().await?;
    let org = test.organization("acme", "ACME").await;
    let worker = test.online_worker(&org).await;
    let call = |name: &'static str, input: Value| {
        let principal = org.principal.clone();
        let platform = &test.platform;
        async move {
            platform
                .call(principal, Via::Api, name, input)
                .await
                .unwrap_or_else(|error| panic!("{name}: {error}"))
        }
    };
    let project = call(
        "project.create",
        json!({ "name": "Core", "key": "CORE", "repository": {
            "provider": "git", "remote_url": "https://git.example.invalid/acme/core.git",
            "default_branch": "main" } }),
    )
    .await;
    call(
        "organization_key.set",
        json!({ "harness": "codex", "api_key": "sk-test-not-a-real-key" }),
    )
    .await;
    let team = call(
        "team.create",
        json!({ "project_id": project["id"], "name": "Development", "harness": "codex",
            "repo_access": "write", "lead": { "name": "Dot" } }),
    )
    .await;
    Some(World {
        team: team["id"].as_str().unwrap().to_owned(),
        project,
        test,
        org,
        worker,
    })
}

impl World {
    fn platform(&self) -> &Platform {
        &self.test.platform
    }

    async fn call(&self, name: &str, input: Value) -> gremlet_core::Result<Value> {
        self.platform()
            .call(self.org.principal.clone(), Via::Api, name, input)
            .await
    }

    async fn ok(&self, name: &str, input: Value) -> Value {
        self.call(name, input)
            .await
            .unwrap_or_else(|error| panic!("{name}: {error}"))
    }

    /// A member of the organization who is neither its owner nor an admin.
    async fn member(&self, name: &str) -> Principal {
        let org_id = self.org.principal.org_id();
        let (user_id, member_id) = (UserId::new(), MemberId::new());
        let system = self.test.database().system();
        system
            .create_user(user_id.uuid(), &format!("{name}@example.com"), name, None)
            .await
            .unwrap();
        system
            .add_member(member_id.uuid(), org_id.uuid(), user_id.uuid(), "member")
            .await
            .unwrap();
        Principal::Member {
            org_id,
            member_id,
            user_id,
            role: Role::Member,
        }
    }

    /// An ended run on a new issue whose report lists a changed, an added and a deleted
    /// document with their texts, beside README.md, whose texts a report never carries.
    async fn documents(&self) -> String {
        let issue = self.issue("Write the plan").await;
        let run = self.start(&issue).await;
        let mut report = self.report(&issue, run, &["e1"]);
        let document =
            |path: &str, status: FileStatus, before: Option<&str>, after: Option<&str>| {
                FileChange {
                    path: path.to_owned(),
                    old_path: None,
                    status,
                    additions: Some(1),
                    deletions: Some(1),
                    binary: false,
                    diff: DiffState::NotStored,
                    diff_bytes: None,
                    text: None,
                    document: None,
                    before_text: before.map(str::to_owned),
                    after_text: after.map(str::to_owned),
                }
            };
        let checkout = &mut report.repositories[0];
        checkout.committed.push(document(
            "docs/plan.md",
            FileStatus::Modified,
            Some("# Plan\n\nShip in May.\n"),
            Some("# Plan\n\nShip in June.\n"),
        ));
        checkout.committed.push(document(
            "docs/old.md",
            FileStatus::Deleted,
            Some("# Old\n"),
            None,
        ));
        checkout.uncommitted.push(document(
            "notes.txt",
            FileStatus::Untracked,
            None,
            Some("A draft.\n"),
        ));
        self.platform()
            .accept_changes(&self.worker, report)
            .await
            .unwrap();
        self.end(run).await;
        issue
    }

    fn repository(&self) -> String {
        self.project["repositories"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// The run the orchestrator starts on the issue's worker.
    async fn start(&self, issue: &str) -> RunId {
        self.platform()
            .orchestrate(
                self.org.id,
                &OneWorker(self.worker.worker_id),
                self.platform().runs(),
            )
            .await
            .unwrap();
        let runs = self.ok("run.list", json!({ "issue": issue })).await;
        let run = runs["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|run| run["state"] == "starting")
            .unwrap_or_else(|| panic!("a run starts: {runs}"));
        run["id"].as_str().unwrap().parse().unwrap()
    }

    async fn end(&self, run: RunId) {
        self.platform()
            .report_run(
                self.org.id,
                run,
                1,
                RunReport::Ended {
                    failure: None,
                    note: None,
                },
            )
            .await
            .unwrap();
    }

    async fn issue(&self, title: &str) -> String {
        self.ok(
            "issue.create",
            json!({ "title": title, "project_id": self.project["id"], "assignee_team_id": self.team }),
        )
        .await["id"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// A report of one checkout with the commits named and one committed and one uncommitted
    /// file.
    fn report(&self, issue: &str, run: RunId, commits: &[&str]) -> ReportedChanges {
        let file = |path: &str, status: FileStatus, text: Option<&str>| FileChange {
            path: path.to_owned(),
            old_path: None,
            status,
            additions: Some(1),
            deletions: Some(0),
            binary: false,
            diff: if text.is_some() {
                DiffState::Stored
            } else {
                DiffState::TooLarge
            },
            diff_bytes: Some(text.map_or(300_000, |t| t.len() as u64)),
            text: text.map(str::to_owned),
            document: None,
            before_text: None,
            after_text: None,
        };
        ReportedChanges {
            workspace_id: issue.parse::<IssueId>().unwrap(),
            run_id: run,
            attempt: 1,
            repositories: vec![RepositoryChanges {
                repository_id: Some(self.repository().parse().unwrap()),
                remote_url: "https://git.example.invalid/acme/core.git".to_owned(),
                path: "core".to_owned(),
                branch: Some(format!("gremlet/{issue}")),
                base_ref: "main".to_owned(),
                base_sha: Some("a".repeat(40)),
                head_sha: commits.first().map(|sha| (*sha).to_owned()),
                pushed_sha: None,
                commits: commits
                    .iter()
                    .map(|sha| CommitSummary {
                        sha: (*sha).to_owned(),
                        author_name: "Dot".to_owned(),
                        author_email: "dot@example.invalid".to_owned(),
                        authored_at: None,
                        subject: format!("Commit {sha}"),
                        run_id: None,
                    })
                    .collect(),
                commits_truncated: false,
                committed: vec![file(
                    "README.md",
                    FileStatus::Modified,
                    Some("diff --git a/README.md b/README.md\n+more\n"),
                )],
                uncommitted: vec![file("big.log", FileStatus::Untracked, None)],
                files_truncated: false,
            }],
        }
    }
}

/// The worker that holds the workspace reports at the run's end; the report reads the same
/// after the run ended, its diff comes back by file, and an oversized file says so.
#[tokio::test]
async fn a_run_s_report_is_kept_and_read_with_its_diffs() {
    let Some(w) = world().await else {
        return;
    };
    let issue = w.issue("Change the readme").await;
    let none = w.ok("issue.changes", json!({ "issue": issue })).await;
    assert_eq!(none["run_id"], Value::Null);
    assert_eq!(none["repositories"], json!([]));
    assert_eq!(none["reports"], json!([]));

    let run = w.start(&issue).await;
    w.platform()
        .accept_changes(&w.worker, w.report(&issue, run, &["b1"]))
        .await
        .unwrap();
    w.end(run).await;

    let changes = w.ok("issue.changes", json!({ "issue": issue })).await;
    assert_eq!(changes["run_id"], run.to_string());
    assert_eq!(changes["attempt"], 1);
    assert_eq!(changes["worker_id"], w.worker.worker_id.to_string());
    assert_eq!(changes["workspace"], "held");
    assert_eq!(changes["reports"].as_array().unwrap().len(), 1);
    let checkout = &changes["repositories"][0];
    assert_eq!(checkout["repository_id"], w.repository());
    assert_eq!(checkout["path"], "core");
    assert_eq!(checkout["branch"], format!("gremlet/{issue}"));
    assert_eq!(checkout["commits"][0]["sha"], "b1");
    assert_eq!(checkout["commits"][0]["run_id"], run.to_string());
    assert_eq!(checkout["committed"][0]["diff"], "stored");
    assert!(
        checkout["committed"][0].get("text").is_none(),
        "the list carries no diff text: {checkout}"
    );
    assert_eq!(checkout["uncommitted"][0]["status"], "untracked");

    let diff = w
        .ok(
            "issue.change_diff",
            json!({ "issue": issue, "repository_id": w.repository(), "scope": "committed",
                "path": "README.md" }),
        )
        .await;
    assert_eq!(diff["state"], "stored");
    assert_eq!(diff["diff"], "diff --git a/README.md b/README.md\n+more\n");
    assert_eq!(diff["limit_bytes"], 262_144);
    let big = w
        .ok(
            "issue.change_diff",
            json!({ "issue": issue, "repository_id": w.repository(), "scope": "uncommitted",
                "path": "big.log", "run_id": run }),
        )
        .await;
    assert_eq!(big["state"], "too_large");
    assert_eq!(big["diff"], Value::Null);
    assert_eq!(big["size_bytes"], 300_000);
    let missing = w
        .call(
            "issue.change_diff",
            json!({ "issue": issue, "repository_id": w.repository(), "scope": "uncommitted",
                "path": "README.md" }),
        )
        .await
        .unwrap_err();
    assert_eq!(missing.code, ErrorCode::NotFound);
    w.test.drop().await;
}

/// Each commit names the run whose report first listed it, and a run's own report is read by
/// its id.
#[tokio::test]
async fn each_commit_names_the_run_that_made_it() {
    let Some(w) = world().await else {
        return;
    };
    let issue = w.issue("Two runs").await;
    let first = w.start(&issue).await;
    w.platform()
        .accept_changes(&w.worker, w.report(&issue, first, &["c1"]))
        .await
        .unwrap();
    w.end(first).await;
    w.ok(
        "comment.add",
        json!({ "issue": issue, "body": "Carry on." }),
    )
    .await;
    let second = w.start(&issue).await;
    assert_ne!(first, second);
    w.platform()
        .accept_changes(&w.worker, w.report(&issue, second, &["c2", "c1"]))
        .await
        .unwrap();

    let changes = w.ok("issue.changes", json!({ "issue": issue })).await;
    assert_eq!(changes["run_id"], second.to_string());
    let commits = &changes["repositories"][0]["commits"];
    assert_eq!(commits[0]["sha"], "c2");
    assert_eq!(commits[0]["run_id"], second.to_string());
    assert_eq!(commits[1]["sha"], "c1");
    assert_eq!(commits[1]["run_id"], first.to_string());
    let reports: Vec<&str> = changes["reports"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["run_id"].as_str().unwrap())
        .collect();
    assert_eq!(reports, [second.to_string(), first.to_string()]);

    let earlier = w
        .ok("issue.changes", json!({ "issue": issue, "run_id": first }))
        .await;
    assert_eq!(earlier["run_id"], first.to_string());
    assert_eq!(
        earlier["repositories"][0]["commits"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    w.test.drop().await;
}

/// Only the worker that holds the workspace and the run's attempt may report, a report must
/// keep to its limits, and a second report of the same attempt replaces the first.
#[tokio::test]
async fn only_the_holder_reports_and_within_the_limits() {
    let Some(w) = world().await else {
        return;
    };
    let issue = w.issue("Guarded").await;
    let run = w.start(&issue).await;

    let other = w.test.online_worker(&w.org).await;
    let refused = w
        .platform()
        .accept_changes(&other, w.report(&issue, run, &["d1"]))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Conflict, "{refused}");

    let foreign_org = w.test.organization("bravo", "BRV").await;
    let foreign = w.test.online_worker(&foreign_org).await;
    let refused = w
        .platform()
        .accept_changes(&foreign, w.report(&issue, run, &["d1"]))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotFound, "{refused}");

    let mut stale = w.report(&issue, run, &["d1"]);
    stale.attempt = 2;
    assert_eq!(
        w.platform()
            .accept_changes(&w.worker, stale)
            .await
            .unwrap_err()
            .code,
        ErrorCode::Conflict
    );

    let mut textless = w.report(&issue, run, &["d1"]);
    textless.repositories[0].committed[0].text = None;
    assert_eq!(
        w.platform()
            .accept_changes(&w.worker, textless)
            .await
            .unwrap_err()
            .code,
        ErrorCode::InvalidInput
    );
    let mut oversized = w.report(&issue, run, &["d1"]);
    oversized.repositories[0].committed[0].text = Some("+".repeat(262_145));
    assert_eq!(
        w.platform()
            .accept_changes(&w.worker, oversized)
            .await
            .unwrap_err()
            .code,
        ErrorCode::InvalidInput
    );
    let mut twice = w.report(&issue, run, &["d1"]);
    let again = twice.repositories[0].committed[0].clone();
    twice.repositories[0].committed.push(again);
    assert_eq!(
        w.platform()
            .accept_changes(&w.worker, twice)
            .await
            .unwrap_err()
            .code,
        ErrorCode::InvalidInput
    );
    assert_eq!(
        w.ok("issue.changes", json!({ "issue": issue })).await["reports"],
        json!([]),
        "nothing refused was kept"
    );

    w.platform()
        .accept_changes(&w.worker, w.report(&issue, run, &["d1"]))
        .await
        .unwrap();
    w.platform()
        .accept_changes(&w.worker, w.report(&issue, run, &["d2", "d1"]))
        .await
        .unwrap();
    let changes = w.ok("issue.changes", json!({ "issue": issue })).await;
    assert_eq!(changes["reports"].as_array().unwrap().len(), 1);
    assert_eq!(changes["repositories"][0]["commits"][0]["sha"], "d2");
    w.test.drop().await;
}

/// An issue that routing hands to another team between runs keeps its earlier reports: the
/// next team's run reports into the same issue, and each commit still names the run that made
/// it.
#[tokio::test]
async fn an_issue_routed_to_another_team_between_runs_keeps_its_reports() {
    let Some(w) = world().await else {
        return;
    };
    let intake = w
        .ok(
            "team.create",
            json!({ "project_id": w.project["id"], "name": "Intake", "harness": "codex",
                "repo_access": "write", "lead": { "name": "Ink" } }),
        )
        .await;
    w.ok(
        "project_intake.set",
        json!({ "project_id": w.project["id"], "intake_team_id": intake["id"], "rules": [] }),
    )
    .await;
    let issue = w.issue("Routed on").await;
    let first = w.start(&issue).await;
    w.platform()
        .accept_changes(&w.worker, w.report(&issue, first, &["e1"]))
        .await
        .unwrap();
    w.end(first).await;

    let back = w
        .ok(
            "issue.send_back",
            json!({ "issue": issue, "comment": "Not ours." }),
        )
        .await;
    assert_eq!(back["assignee_team_id"], intake["id"]);
    let kept = w.ok("issue.changes", json!({ "issue": issue })).await;
    assert_eq!(kept["run_id"], first.to_string(), "{kept}");

    let second = w.start(&issue).await;
    w.platform()
        .accept_changes(&w.worker, w.report(&issue, second, &["e2", "e1"]))
        .await
        .unwrap();
    let changes = w.ok("issue.changes", json!({ "issue": issue })).await;
    assert_eq!(changes["run_id"], second.to_string());
    assert_eq!(changes["reports"].as_array().unwrap().len(), 2);
    let commits = &changes["repositories"][0]["commits"];
    assert_eq!(commits[0]["run_id"], second.to_string());
    assert_eq!(commits[1]["run_id"], first.to_string());
    w.test.drop().await;
}

/// What reads a changed document's texts.
fn document(issue: &str, repository: &str, scope: &str, path: &str) -> Value {
    json!({ "issue": issue, "repository_id": repository, "scope": scope, "path": path })
}

/// TMW-144: a member who may read the issue reads both texts of each document its report
/// lists, by file, for a rendered view of what changed: before and after for a changed one,
/// only before for a deleted one, only after for a new one. A file the report keeps no texts of
/// is not found.
#[tokio::test]
async fn a_member_reads_both_texts_of_a_changed_document() {
    let Some(w) = world().await else {
        return;
    };
    let issue = w.documents().await;
    let bea = w.member("bea").await;
    let read = async |input: Value| {
        w.platform()
            .call(bea.clone(), Via::Api, "issue.change_document", input)
            .await
    };
    let repository = w.repository();

    let changes = w.ok("issue.changes", json!({ "issue": issue })).await;
    let entry = &changes["repositories"][0]["committed"][1];
    assert_eq!(entry["path"], "docs/plan.md");
    assert!(entry["document"]["before"].is_string(), "{entry}");

    let plan = read(document(&issue, &repository, "committed", "docs/plan.md"))
        .await
        .unwrap();
    assert_eq!(plan["path"], "docs/plan.md");
    assert_eq!(plan["scope"], "committed");
    assert_eq!(plan["status"], "modified");
    assert_eq!(plan["before"], "# Plan\n\nShip in May.\n");
    assert_eq!(plan["after"], "# Plan\n\nShip in June.\n");

    let old = read(document(&issue, &repository, "committed", "docs/old.md"))
        .await
        .unwrap();
    assert_eq!(old["before"], "# Old\n");
    assert_eq!(old["after"], Value::Null);
    let notes = read(document(&issue, &repository, "uncommitted", "notes.txt"))
        .await
        .unwrap();
    assert_eq!(notes["before"], Value::Null);
    assert_eq!(notes["after"], "A draft.\n");

    for (scope, path) in [
        ("committed", "README.md"),
        ("uncommitted", "docs/plan.md"),
        ("committed", "docs/missing.md"),
    ] {
        let refused = read(document(&issue, &repository, scope, path))
            .await
            .unwrap_err();
        assert_eq!(
            refused.code,
            ErrorCode::NotFound,
            "{scope} {path}: {refused}"
        );
    }
    w.test.drop().await;
}

/// TMW-144: the texts follow the issue's visibility. A member who cannot see the issue's
/// project is told the issue is not found, as is anyone in another organization, by the
/// issue's id or by its key.
#[tokio::test]
async fn a_changed_document_is_not_read_across_projects_or_tenants() {
    let Some(w) = world().await else {
        return;
    };
    let issue = w.documents().await;
    let key = w.ok("issue.get", json!({ "issue": issue })).await["key"]
        .as_str()
        .unwrap()
        .to_owned();
    let repository = w.repository();
    let bea = w.member("bea").await;
    let input = document(&issue, &repository, "committed", "docs/plan.md");
    w.platform()
        .call(
            bea.clone(),
            Via::Api,
            "issue.change_document",
            input.clone(),
        )
        .await
        .unwrap();

    w.ok(
        "project.update",
        json!({ "project_id": w.project["id"], "visibility": "private" }),
    )
    .await;
    for reference in [&issue, &key] {
        let refused = w
            .platform()
            .call(
                bea.clone(),
                Via::Api,
                "issue.change_document",
                document(reference, &repository, "committed", "docs/plan.md"),
            )
            .await
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::NotFound, "{reference}: {refused}");
    }
    let owner = w.ok("issue.change_document", input.clone()).await;
    assert_eq!(
        owner["after"], "# Plan\n\nShip in June.\n",
        "the owner sees a private project"
    );

    let foreign = w.test.organization("bravo", "BRV").await;
    for reference in [&issue, &key] {
        let refused = w
            .platform()
            .call(
                foreign.principal.clone(),
                Via::Api,
                "issue.change_document",
                document(reference, &repository, "committed", "docs/plan.md"),
            )
            .await
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::NotFound, "{reference}: {refused}");
    }
    w.test.drop().await;
}
