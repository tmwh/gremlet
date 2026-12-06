//! Deliverables and their review (NCW-2, architecture section 8, WP-21). Stories US-08.6,
//! US-16.1, and US-16.3; test names carry the acceptance test of docs/m1-specification.md
//! section 4 whose platform side they check. A real worker's texts are in the gateway's tests.

#![allow(clippy::unwrap_used)]

use gremlet_core::ErrorCode;
use gremlet_core::id::{IssueId, RunId};
use gremlet_core::model::Via;
use gremlet_core::worker::WorkerCredential;
use gremlet_ops::runs::ToolCallRequest;
use gremlet_ops::testing::{OneWorker, TestOrganization, TestPlatform};
use gremlet_ops::{
    DiffState, FileChange, FileStatus, Platform, ReportedChanges, RepositoryChanges, RunReport,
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
    let mut w = World {
        test,
        org,
        worker,
        project: Value::Null,
        team: String::new(),
    };
    w.project = w
        .ok(
            "project.create",
            json!({ "name": "Core", "key": "CORE", "repository": {
                "provider": "git", "remote_url": "https://git.example.invalid/acme/core.git",
                "default_branch": "main" } }),
        )
        .await;
    w.ok(
        "organization_key.set",
        json!({ "harness": "codex", "api_key": "sk-test-not-a-real-key" }),
    )
    .await;
    w.team = w
        .ok(
            "team.create",
            json!({ "project_id": w.project["id"], "name": "Development", "harness": "codex",
                "repo_access": "write", "lead": { "name": "Dot" } }),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    Some(w)
}

/// A document's file entry with its texts before and after.
fn document(path: &str, before: Option<&str>, after: Option<&str>) -> FileChange {
    FileChange {
        path: path.to_owned(),
        old_path: None,
        status: if before.is_none() {
            FileStatus::Added
        } else {
            FileStatus::Modified
        },
        additions: Some(1),
        deletions: Some(0),
        binary: false,
        diff: DiffState::NotStored,
        diff_bytes: None,
        text: None,
        document: None,
        before_text: before.map(str::to_owned),
        after_text: after.map(str::to_owned),
    }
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

    fn repository(&self) -> String {
        self.project["repositories"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned()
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

    async fn runs(&self, issue: &str) -> Vec<Value> {
        self.ok("run.list", json!({ "issue": issue })).await["items"]
            .as_array()
            .unwrap()
            .clone()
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
        let runs = self.runs(issue).await;
        let run = runs
            .iter()
            .find(|run| run["state"] == "starting")
            .unwrap_or_else(|| panic!("a run starts: {runs:?}"));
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

    async fn tool(
        &self,
        issue: &str,
        run: RunId,
        call: &str,
        tool: &str,
        arguments: Value,
    ) -> gremlet_core::Result<Value> {
        self.platform()
            .route_tool_call(&ToolCallRequest {
                org_id: self.org.id,
                issue_id: issue.parse::<IssueId>().unwrap(),
                run_id: run,
                attempt: 1,
                responsible_member_id: self.org.principal.member_id(),
                call_id: call.to_owned(),
                agent: "lead".to_owned(),
                tool: tool.to_owned(),
                arguments,
            })
            .await
    }

    /// The run's end report: one checkout with the files named.
    async fn report(
        &self,
        issue: &str,
        run: RunId,
        pushed: Option<&str>,
        committed: Vec<FileChange>,
        uncommitted: Vec<FileChange>,
    ) {
        self.platform()
            .accept_changes(
                &self.worker,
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
                        head_sha: Some("b".repeat(40)),
                        pushed_sha: pushed.map(str::to_owned),
                        commits: Vec::new(),
                        commits_truncated: false,
                        committed,
                        uncommitted,
                        files_truncated: false,
                    }],
                },
            )
            .await
            .unwrap();
    }

    async fn status(&self, issue: &str) -> Value {
        self.ok("issue.get", json!({ "issue": issue })).await["status"].clone()
    }

    /// The input of the assignment the platform sent for `run`.
    async fn input(&self, run: &str) -> Value {
        let mut tenant = self
            .test
            .database()
            .begin_tenant(self.org.id.uuid())
            .await
            .unwrap();
        let payload: Value = sqlx::query_scalar(
            "SELECT payload FROM worker_command WHERE kind = 'assign' AND payload->>'run_id' = $1",
        )
        .bind(run)
        .fetch_one(tenant.connection())
        .await
        .unwrap();
        tenant.commit().await.unwrap();
        payload["input"].clone()
    }
}

/// US-16.1 (platform side): a team submits a Markdown document, its run ends waiting so the
/// issue reads In review, and the run's end report fills the document's text and the text it
/// replaces; a person reads both with deliverable.get.
#[tokio::test]
async fn us_16_1_a_document_deliverable_carries_its_text_and_the_text_it_replaces() {
    let Some(w) = world().await else {
        return;
    };
    let issue = w.issue("Write the plan").await;
    let run = w.start(&issue).await;
    let submitted = w
        .tool(
            &issue,
            run,
            "c-1",
            "deliverable_submit",
            json!({ "issue": issue, "kind": "document", "title": "The plan",
                "repository_id": w.repository(), "path": "docs/plan.md" }),
        )
        .await
        .unwrap();
    assert_eq!(submitted["state"], "submitted");
    assert_eq!(submitted["content"], "pending");
    assert_eq!(submitted["run_id"], run.to_string());
    let id = submitted["id"].as_str().unwrap().to_owned();
    let pending = w.ok("deliverable.get", json!({ "id": id })).await;
    assert_eq!(pending["document"]["state"], "pending");
    assert_eq!(pending["document"]["preview"], Value::Null);

    w.report(
        &issue,
        run,
        None,
        vec![document(
            "docs/plan.md",
            Some("# Plan\n"),
            Some("# Plan\n\nShip it.\n"),
        )],
        vec![document(
            "docs/plan.md",
            Some("# Plan\n\nShip it.\n"),
            Some("# Plan\n\nShip it today.\n"),
        )],
    )
    .await;
    w.end(run).await;
    assert_eq!(w.runs(&issue).await[0]["outcome"], "waiting");
    assert_eq!(w.status(&issue).await, "in_review");

    let read = w.ok("deliverable.get", json!({ "id": id })).await;
    assert_eq!(read["deliverable"]["content"], "ready");
    assert_eq!(read["deliverable"]["head_sha"], "b".repeat(40));
    let doc = &read["document"];
    assert_eq!(doc["state"], "ready");
    assert_eq!(doc["path"], "docs/plan.md");
    assert_eq!(
        doc["before"], "# Plan\n",
        "against the base, not HEAD: {doc}"
    );
    assert_eq!(
        doc["preview"], "# Plan\n\nShip it today.\n",
        "the working tree: {doc}"
    );
    assert_eq!(read["reviews"], json!([]));

    let changes = w.ok("issue.changes", json!({ "issue": issue })).await;
    let entry = &changes["repositories"][0]["committed"][0];
    assert!(entry["document"]["before"].is_string(), "{entry}");
    assert!(
        entry.get("before_text").is_none(),
        "no text in the report: {entry}"
    );

    let listed = w.ok("deliverable.list", json!({ "issue": issue })).await;
    assert_eq!(listed["items"][0]["id"], id.as_str());
}

/// NCW-2: an agent records an action it took outside the platform, saying what it did, where if
/// the action has an address, and when; the record is a deliverable like any other, so a person
/// approves one and asks for changes on another, and the request wakes the team with its comment.
#[tokio::test]
async fn ncw_2_an_external_action_is_recorded_and_reviewed_both_ways() {
    let Some(w) = world().await else {
        return;
    };
    let issue = w.issue("Publish the release").await;
    let run = w.start(&issue).await;
    let recorded = w
        .tool(
            &issue,
            run,
            "c-1",
            "deliverable_submit",
            json!({ "issue": issue, "kind": "external_action",
                "title": "Posted the release announcement",
                "note": "In the community channel, once the deploy was green.",
                "url": "https://community.example.com/posts/7",
                "action_at": "2026-12-06T13:02:00+00:00" }),
        )
        .await
        .unwrap();
    assert_eq!(recorded["kind"], "external_action");
    assert_eq!(recorded["state"], "submitted");
    assert_eq!(recorded["url"], "https://community.example.com/posts/7");
    assert_eq!(recorded["action_at"], "2026-12-06T13:02:00Z");
    assert_eq!(recorded["run_id"], run.to_string());
    assert!(recorded["submitted_by_agent_id"].is_string());
    assert!(recorded["submitted_by_member_id"].is_null());
    let approved_id = recorded["id"].as_str().unwrap().to_owned();
    w.end(run).await;
    assert_eq!(w.status(&issue).await, "in_review");

    let reviewed = w
        .ok(
            "deliverable.review",
            json!({ "id": approved_id, "decision": "approve" }),
        )
        .await;
    assert_eq!(reviewed["deliverable"]["state"], "approved");
    assert_eq!(reviewed["deliverable"]["action_at"], "2026-12-06T13:02:00Z");

    // The decision wakes the team, and its next run records another action: one with no address,
    // and the shapes that are refused, since a record states when it happened and nothing else.
    let run = w.start(&issue).await;
    let bare = w
        .tool(
            &issue,
            run,
            "c-2",
            "deliverable_submit",
            json!({ "issue": issue, "kind": "external_action",
                "title": "Emailed the customer",
                "action_at": "2026-12-06T12:00:00+00:00" }),
        )
        .await
        .unwrap();
    assert_eq!(bare["url"], Value::Null);
    assert_eq!(bare["action_at"], "2026-12-06T12:00:00Z");
    let bare_id = bare["id"].as_str().unwrap().to_owned();
    for (call, input, why) in [
        (
            "c-3",
            json!({ "issue": issue, "kind": "external_action", "title": "Did something" }),
            "a record states when it happened",
        ),
        (
            "c-4",
            json!({ "issue": issue, "kind": "external_action", "title": "Will do something",
                "action_at": "2999-01-01T00:00:00+00:00" }),
            "a record is not about the future",
        ),
        (
            "c-5",
            json!({ "issue": issue, "kind": "link", "title": "The notes",
                "url": "https://example.com/notes", "action_at": "2026-12-06T12:00:00+00:00" }),
            "only a record carries a time",
        ),
    ] {
        let refused = w
            .tool(&issue, run, call, "deliverable_submit", input)
            .await
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidInput, "{why}: {refused}");
    }
    w.end(run).await;
    assert_eq!(w.status(&issue).await, "in_review");

    let asked = w
        .ok(
            "deliverable.review",
            json!({ "id": bare_id, "decision": "request_changes",
                "body": "Name the customer in the record." }),
        )
        .await;
    assert_eq!(asked["deliverable"]["state"], "changes_requested");
    let comment = asked["reviews"][0]["comment_id"]
        .as_str()
        .unwrap()
        .to_owned();

    let next = w.start(&issue).await;
    let input = w.input(&next.to_string()).await;
    let item = input
        .as_array()
        .unwrap()
        .iter()
        .find(|item| {
            item["source"] == "review_decided" && item["text"].to_string().contains(&bare_id)
        })
        .unwrap_or_else(|| panic!("the run reads the review: {input}"));
    let text = item["text"].as_str().unwrap();
    assert!(text.contains("asked for changes"), "{text}");
    assert!(text.contains("Name the customer in the record."), "{text}");
    assert_eq!(item["comment_id"], comment);
}

/// US-16.3 (platform side): a reviewer's request for changes posts the comment, ends the wait,
/// and the team's next run reads the deliverable and the comment.
#[tokio::test]
async fn us_16_3_a_request_for_changes_wakes_the_team_with_the_comment() {
    let Some(w) = world().await else {
        return;
    };
    let issue = w.issue("Write the plan").await;
    let run = w.start(&issue).await;
    let submitted = w
        .tool(
            &issue,
            run,
            "c-1",
            "deliverable_submit",
            json!({ "issue": issue, "kind": "link", "title": "The draft",
                "url": "https://docs.example.com/draft" }),
        )
        .await
        .unwrap();
    let id = submitted["id"].as_str().unwrap().to_owned();
    w.end(run).await;
    assert_eq!(w.status(&issue).await, "in_review");

    let refused = w
        .call(
            "deliverable.review",
            json!({ "id": id, "decision": "request_changes" }),
        )
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidInput, "{refused}");

    let reviewed = w
        .ok(
            "deliverable.review",
            json!({ "id": id, "decision": "request_changes",
                "body": "Cover the retry limit too." }),
        )
        .await;
    assert_eq!(reviewed["deliverable"]["state"], "changes_requested");
    let review = &reviewed["reviews"][0];
    assert_eq!(review["decision"], "request_changes");
    let comment = review["comment_id"].as_str().unwrap();
    let comments = w.ok("comment.list", json!({ "issue": issue })).await;
    assert!(
        comments["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == comment && c["body"] == "Cover the retry limit too."),
        "{comments}"
    );
    let again = w
        .call(
            "deliverable.review",
            json!({ "id": id, "decision": "approve" }),
        )
        .await
        .unwrap_err();
    assert_eq!(again.code, ErrorCode::Conflict, "{again}");

    let next = w.start(&issue).await;
    let input = w.input(&next.to_string()).await;
    let item = input
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["source"] == "review_decided")
        .unwrap_or_else(|| panic!("the run reads the review: {input}"));
    let text = item["text"].as_str().unwrap();
    assert!(
        text.contains(&id) && text.contains("asked for changes"),
        "{text}"
    );
    assert!(text.contains("Cover the retry limit too."), "{text}");
    assert_eq!(item["comment_id"], comment);
}

/// US-08.6 (platform side): on a plain git remote the deliverable is the pushed branch, its head
/// the report's pushed head; a person's submission is filled from the latest report at once,
/// approving it merges nothing, and a withdrawn one ends its wait without waking the team.
#[tokio::test]
async fn us_08_6_a_pushed_branch_is_the_deliverable() {
    let Some(w) = world().await else {
        return;
    };
    let issue = w.issue("Fix the login").await;
    let run = w.start(&issue).await;
    let branch = format!("gremlet/{issue}");
    let submitted = w
        .tool(
            &issue,
            run,
            "c-1",
            "deliverable_submit",
            json!({ "issue": issue, "kind": "branch", "title": "The fix",
                "repository_id": w.repository(), "branch": branch }),
        )
        .await
        .unwrap();
    let id = submitted["id"].as_str().unwrap().to_owned();
    w.report(&issue, run, Some(&"c".repeat(40)), Vec::new(), Vec::new())
        .await;
    w.end(run).await;
    let read = w.ok("deliverable.get", json!({ "id": id })).await;
    assert_eq!(read["deliverable"]["content"], "ready");
    assert_eq!(read["deliverable"]["head_sha"], "c".repeat(40));
    assert_eq!(read["document"], Value::Null);

    let approved = w
        .ok(
            "deliverable.review",
            json!({ "id": id, "decision": "approve" }),
        )
        .await;
    assert_eq!(approved["deliverable"]["state"], "approved");
    assert_eq!(approved["reviews"][0]["comment_id"], Value::Null);

    let by_person = w
        .ok(
            "deliverable.submit",
            json!({ "issue": issue, "kind": "branch", "title": "Again",
                "repository_id": w.repository(), "branch": branch }),
        )
        .await;
    assert_eq!(by_person["content"], "ready", "{by_person}");
    assert_eq!(
        by_person["submitted_by_member_id"],
        w.org.principal.member_id().to_string()
    );
    let withdrawn = w
        .ok("deliverable.withdraw", json!({ "id": by_person["id"] }))
        .await;
    assert_eq!(withdrawn["state"], "withdrawn");
}

/// What a submission refuses: a link to a pull request, which is submitted as one, a document
/// that is not one, a repository of another project, a pull request from a person, and another
/// issue's team.
#[tokio::test]
async fn a_submission_says_what_it_refuses() {
    let Some(w) = world().await else {
        return;
    };
    let issue = w.issue("Fix the login").await;
    let other = w.issue("Fix the signup").await;
    let tries = [
        (
            json!({ "kind": "link", "title": "PR", "url": "https://git.example.com/a/b/pull/7" }),
            "submitted with kind pull_request",
        ),
        (
            json!({ "kind": "link", "title": "Mail", "url": "mailto:a@example.com" }),
            "http or https",
        ),
        (
            json!({ "kind": "document", "title": "Code", "repository_id": w.repository(), "path": "src/main.rs" }),
            "a document's path ends in",
        ),
        (
            json!({ "kind": "document", "title": "Up", "repository_id": w.repository(), "path": "../secret.md" }),
            "stays inside it",
        ),
        (
            json!({ "kind": "link", "title": "Both", "url": "https://example.com", "path": "a.md" }),
            "takes no path",
        ),
    ];
    for (input, says) in tries {
        let mut input = input;
        input["issue"] = json!(issue);
        let refused = w
            .call("deliverable.submit", input.clone())
            .await
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidInput, "{input}: {refused}");
        assert!(refused.to_string().contains(says), "{input}: {refused}");
    }
    let elsewhere = w
        .call(
            "deliverable.submit",
            json!({ "issue": issue, "kind": "branch", "title": "Wrong",
                "repository_id": "rep_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "branch": "main" }),
        )
        .await
        .unwrap_err();
    assert_eq!(elsewhere.code, ErrorCode::NotFound, "{elsewhere}");
    let by_person = w
        .call(
            "deliverable.submit",
            json!({ "issue": issue, "kind": "pull_request", "title": "PR",
                "url": "https://git.example.com/a/b/pull/7" }),
        )
        .await
        .unwrap_err();
    assert_eq!(by_person.code, ErrorCode::Forbidden, "{by_person}");

    let run = w.start(&issue).await;
    let foreign = w
        .tool(
            &issue,
            run,
            "c-1",
            "deliverable_submit",
            json!({ "issue": other, "kind": "link", "title": "Elsewhere",
                "url": "https://example.com" }),
        )
        .await
        .unwrap_err();
    assert_eq!(foreign.code, ErrorCode::Forbidden, "{foreign}");
}
