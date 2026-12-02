//! Asks, approvals, and gates through the platform (ISS-9, GOV-3, GOV-10, MCP-5, SEC-1;
//! architecture sections 3.8, 9.5, and 9.12; WP-20). Story US-17; test names carry the
//! acceptance test of docs/m1-specification.md section 4 whose platform side they check. A
//! harness prompt that reaches the platform is in the gateway's tests.

#![allow(clippy::unwrap_used)]

use gremlet_core::ErrorCode;
use gremlet_core::id::{ApprovalId, IssueId, MemberId, RunId, TeamId, UserId};
use gremlet_core::model::{Role, Via};
use gremlet_core::principal::Principal;
use gremlet_core::worker::WorkerCredential;
use gremlet_ops::isolation::Step;
use gremlet_ops::runs::ToolCallRequest;
use gremlet_ops::testing::{OneWorker, TestOrganization, TestPlatform};
use gremlet_ops::{Platform, RunReport};
use serde_json::{Value, json};

struct World {
    test: TestPlatform,
    org: TestOrganization,
    worker: WorkerCredential,
    project: String,
    management: String,
    development: String,
}

async fn world() -> Option<World> {
    setup(TestPlatform::new().await?).await
}

async fn setup(test: TestPlatform) -> Option<World> {
    let org = test.organization("acme", "ACME").await;
    let worker = test.online_worker(&org).await;
    let mut w = World {
        test,
        org,
        worker,
        project: String::new(),
        management: String::new(),
        development: String::new(),
    };
    let project = w
        .ok("project.create", json!({ "name": "Core", "key": "CORE" }))
        .await;
    w.project = id(&project);
    w.ok(
        "organization_key.set",
        json!({ "harness": "codex", "api_key": "sk-test-not-a-real-key" }),
    )
    .await;
    let management = w
        .ok(
            "team.create",
            json!({ "project_id": w.project, "name": "Management", "harness": "codex",
                "lead": { "name": "Pip" }, "grants": [{ "capability": "teams.manage" }] }),
        )
        .await;
    w.management = id(&management);
    let development = w
        .ok(
            "team.create",
            json!({ "project_id": w.project, "name": "Development", "harness": "codex",
                "parent_team_id": w.management, "lead": { "name": "Dot" } }),
        )
        .await;
    w.development = id(&development);
    Some(w)
}

fn id(value: &Value) -> String {
    value["id"].as_str().unwrap().to_owned()
}

#[derive(Clone)]
struct Run {
    issue: IssueId,
    run: RunId,
    member: MemberId,
}

impl World {
    fn platform(&self) -> &Platform {
        &self.test.platform
    }

    async fn call(
        &self,
        principal: &Principal,
        name: &str,
        input: Value,
    ) -> gremlet_core::Result<Value> {
        self.platform()
            .call(principal.clone(), Via::Api, name, input)
            .await
    }

    async fn ok(&self, name: &str, input: Value) -> Value {
        self.call(&self.org.principal, name, input)
            .await
            .unwrap_or_else(|error| panic!("{name}: {error}"))
    }

    async fn member(&self, name: &str, role: Role) -> Principal {
        let org_id = self.org.principal.org_id();
        let (user_id, member_id) = (UserId::new(), MemberId::new());
        let system = self.test.database().system();
        system
            .create_user(user_id.uuid(), &format!("{name}@example.com"), name, None)
            .await
            .unwrap();
        system
            .add_member(
                member_id.uuid(),
                org_id.uuid(),
                user_id.uuid(),
                role.as_str(),
            )
            .await
            .unwrap();
        Principal::Member {
            org_id,
            member_id,
            user_id,
            role,
        }
    }

    async fn orchestrate(&self) {
        self.platform()
            .orchestrate(
                self.org.id,
                &OneWorker(self.worker.worker_id),
                self.platform().runs(),
            )
            .await
            .unwrap();
    }

    async fn runs(&self, issue: &IssueId) -> Vec<Value> {
        self.ok("run.list", json!({ "issue": issue })).await["items"]
            .as_array()
            .unwrap()
            .clone()
    }

    /// An issue for `team`, and the run the orchestrator starts on it.
    async fn run(&self, title: &str, team: &str) -> Run {
        let issue = self
            .ok(
                "issue.create",
                json!({ "title": title, "project_id": self.project, "assignee_team_id": team }),
            )
            .await;
        self.orchestrate().await;
        let issue: IssueId = issue["id"].as_str().unwrap().parse().unwrap();
        let runs = self.runs(&issue).await;
        assert_eq!(runs[0]["state"], "starting", "{runs:?}");
        Run {
            issue,
            run: runs[0]["id"].as_str().unwrap().parse().unwrap(),
            member: self.org.principal.member_id(),
        }
    }

    async fn tool(
        &self,
        run: &Run,
        call_id: &str,
        tool: &str,
        arguments: Value,
    ) -> gremlet_core::Result<Value> {
        self.platform()
            .route_tool_call(&ToolCallRequest {
                org_id: self.org.id,
                issue_id: run.issue,
                run_id: run.run,
                attempt: 1,
                responsible_member_id: run.member,
                call_id: call_id.to_owned(),
                agent: "lead".to_owned(),
                tool: tool.to_owned(),
                arguments,
            })
            .await
    }

    async fn end(&self, run: &Run) {
        self.platform()
            .report_run(
                self.org.id,
                run.run,
                1,
                RunReport::Ended {
                    failure: None,
                    note: None,
                },
            )
            .await
            .unwrap();
    }

    async fn approvals(&self, issue: &IssueId) -> Vec<Value> {
        self.ok("approval.list", json!({ "issue": issue })).await["items"]
            .as_array()
            .unwrap()
            .clone()
    }

    async fn team(&self, team: &str) -> Value {
        self.ok("team.get", json!({ "team_id": team })).await
    }

    async fn create_team(&self, name: &str, parent: Option<&str>, origin: &str) -> String {
        let mut input = json!({ "project_id": self.project, "name": name, "harness": "codex",
            "lead": { "name": "Lead" }, "origin": origin });
        if let Some(parent) = parent {
            input["parent_team_id"] = json!(parent);
        }
        id(&self.ok("team.create", input).await)
    }
}

fn refused(result: gremlet_core::Result<Value>) -> (ErrorCode, String) {
    let error = result.expect_err("the call is refused");
    (error.code, error.message)
}

#[tokio::test]
async fn approval_list_pages_visible_requests_pending_first_and_filters_before_the_limit() {
    let Some(w) = world().await else {
        return;
    };
    let member = w.member("viewer", Role::Member).await;
    let private_project = w
        .ok(
            "project.create",
            json!({ "name": "Private", "key": "PRV", "visibility": "private" }),
        )
        .await;
    let public = w
        .ok(
            "issue.create",
            json!({ "title": "Public", "project_id": w.project }),
        )
        .await;
    let private = w
        .ok(
            "issue.create",
            json!({ "title": "Private", "project_id": id(&private_project) }),
        )
        .await;
    let management = w.management.parse::<TeamId>().unwrap().uuid();
    let development = w.development.parse::<TeamId>().unwrap().uuid();
    let public_issue = id(&public).parse::<IssueId>().unwrap().uuid();
    let private_issue = id(&private).parse::<IssueId>().unwrap().uuid();
    let pool = w.test.database().pool();

    let mut approvals: Vec<_> = (0..206).map(|_| ApprovalId::new()).collect();
    approvals.sort_unstable_by_key(|id| id.uuid());
    let ids: Vec<_> = approvals.iter().map(|id| id.uuid()).collect();
    sqlx::query(
        "INSERT INTO approval (id, org_id, issue_id, requested_by_team_id, requested_by_agent,
             operation, arguments, arguments_hash, definition_hash, summary, state, expires_at,
             created_at)
         SELECT id, $1, CASE WHEN n = 206 THEN $3 ELSE $2 END,
             CASE WHEN n IN (203, 204) THEN $5 ELSE $4 END,
             CASE WHEN n BETWEEN 204 AND 205 THEN 'builder' ELSE 'lead' END,
             'issue.update', '{}', lpad(n::text, 64, '0'), repeat('a', 64), n::text,
             CASE WHEN n > 202 THEN 'pending' ELSE 'expired' END, now() + interval '1 day',
             CASE WHEN n BETWEEN 203 AND 205 THEN now() - interval '1 day' ELSE now() END
         FROM unnest($6::uuid[]) WITH ORDINALITY AS seed(id, n)",
    )
    .bind(w.org.id.uuid())
    .bind(public_issue)
    .bind(private_issue)
    .bind(management)
    .bind(development)
    .bind(&ids)
    .execute(pool)
    .await
    .unwrap();

    let owner = w.ok("approval.list", json!({ "limit": 1 })).await;
    assert_eq!(owner["items"][0]["id"], approvals[205].to_string());
    let first = w
        .call(&member, "approval.list", json!({ "limit": 2 }))
        .await
        .unwrap();
    assert_eq!(first["items"][0]["id"], approvals[204].to_string());
    assert_eq!(first["items"][1]["id"], approvals[203].to_string());

    let mut seen = vec![id(&first["items"][0]), id(&first["items"][1])];
    let mut page = first.clone();
    while let Some(cursor) = page["next_cursor"].as_str() {
        page = w
            .call(
                &member,
                "approval.list",
                json!({ "limit": 50, "cursor": cursor }),
            )
            .await
            .unwrap();
        seen.extend(page["items"].as_array().unwrap().iter().map(id));
        assert!(seen.len() <= 205, "the cursor must advance");
    }
    assert_eq!(
        seen,
        approvals[..205]
            .iter()
            .rev()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
    );

    let filtered = w
        .call(
            &member,
            "approval.list",
            json!({ "limit": 1, "state": "pending", "team_id": w.development,
                "requester": "builder", "issue": public["id"] }),
        )
        .await
        .unwrap();
    assert_eq!(filtered["items"][0]["id"], approvals[203].to_string());
    assert_eq!(filtered.get("next_cursor"), Some(&Value::Null));
    let expired = w.ok("approval.list", json!({ "state": "expired" })).await;
    assert_eq!(expired["items"].as_array().unwrap().len(), 50);
    assert_eq!(expired["items"][0]["id"], approvals[201].to_string());
    let hidden = w
        .call(&member, "approval.list", json!({ "issue": private["id"] }))
        .await;
    assert_eq!(refused(hidden).0, ErrorCode::NotFound);

    sqlx::query("UPDATE approval SET state = 'expired' WHERE id = $1")
        .bind(ids[203])
        .execute(pool)
        .await
        .unwrap();
    let continued = w
        .call(
            &member,
            "approval.list",
            json!({ "limit": 2, "cursor": first["next_cursor"] }),
        )
        .await
        .unwrap();
    assert_eq!(continued["items"][0]["id"], approvals[202].to_string());
    assert_eq!(continued["items"][1]["id"], approvals[201].to_string());

    for input in [
        json!({ "limit": 0 }),
        json!({ "limit": 201 }),
        json!({ "cursor": "YWJj" }),
    ] {
        let result = w.call(&member, "approval.list", input).await;
        assert_eq!(refused(result).0, ErrorCode::InvalidInput);
    }
}

/// US-17.1, platform side: each kind of ask ends the run needing a person and moves the issue
/// to Needs you; it names who may answer and what each answer will do, is refused with the
/// reason for everyone else, and its answer wakes the issue. An admin answers after taking the
/// issue over, and a team can withdraw an ask for another.
#[tokio::test]
async fn us_17_1_each_ask_waits_for_the_responsible_member_and_its_answer_wakes_the_issue() {
    let Some(w) = world().await else {
        return;
    };
    let run = w.run("Set up the database", &w.management).await;
    let question = w
        .tool(
            &run,
            "q-1",
            "ask_question",
            json!({ "prompt": "Which database?", "options": [
                { "label": "Postgres", "effect": "I set up Postgres and its migrations" },
                { "label": "SQLite", "effect": "I keep one file next to the binary" },
            ] }),
        )
        .await
        .unwrap();
    assert_eq!(question["kind"], "question");
    assert_eq!(question["state"], "open");
    assert_eq!(
        question["options"][1]["effect"],
        "I keep one file next to the binary"
    );
    let secret = w
        .tool(
            &run,
            "s-1",
            "ask_secret",
            json!({ "prompt": "The staging token, please.", "name": "STAGING_TOKEN" }),
        )
        .await
        .unwrap();
    let step = w
        .tool(
            &run,
            "m-1",
            "ask_manual_step",
            json!({ "prompt": "Sign the worker in to the registry.",
                "command": "docker login registry.example.com" }),
        )
        .await
        .unwrap();
    assert_eq!(step["command"], "docker login registry.example.com");
    let (code, message) = refused(
        w.tool(
            &run,
            "s-2",
            "ask_secret",
            json!({ "prompt": "x", "name": "PATH" }),
        )
        .await,
    );
    assert_eq!(code, ErrorCode::InvalidInput, "{message}");

    w.end(&run).await;
    let ended = w.ok("run.get", json!({ "run_id": run.run })).await;
    assert_eq!(ended["outcome"], "needs_you");
    let issue = w.ok("issue.get", json!({ "issue": run.issue })).await;
    assert_eq!(issue["status"], "needs_you");

    let open = w
        .ok("ask.list", json!({ "issue": run.issue, "state": "open" }))
        .await;
    let open = open["items"].as_array().unwrap();
    assert_eq!(open.len(), 3);
    for ask in open {
        assert_eq!(ask["can_answer"], true, "{ask}");
        assert_eq!(ask["answerable_by_member_id"], json!(run.member));
    }

    let colleague = w.member("colleague", Role::Member).await;
    let admin = w.member("admin", Role::Admin).await;
    for (who, takes_over) in [
        (&colleague, "An owner or admin can take"),
        (&admin, "Take the issue over"),
    ] {
        let seen = w
            .call(who, "ask.get", json!({ "id": question["id"] }))
            .await
            .unwrap();
        assert_eq!(seen["can_answer"], false);
        let reason = seen["cannot_answer_reason"].as_str().unwrap();
        assert!(
            reason.contains(takes_over) && reason.contains("issue.update"),
            "{reason}"
        );
        let (code, message) = refused(
            w.call(
                who,
                "ask.answer",
                json!({ "id": question["id"], "choice": "SQLite" }),
            )
            .await,
        );
        assert_eq!(code, ErrorCode::Forbidden);
        assert!(message.contains("issue.update"), "{message}");
    }
    let (code, _) = refused(
        w.call(
            &colleague,
            "issue.update",
            json!({ "issue": run.issue,
            "responsible_member_id": colleague.member_id() }),
        )
        .await,
    );
    assert_eq!(
        code,
        ErrorCode::Forbidden,
        "a member cannot take an issue over"
    );

    let (code, message) = refused(
        w.call(
            &w.org.principal,
            "ask.answer",
            json!({ "id": question["id"], "choice": "MySQL" }),
        )
        .await,
    );
    assert_eq!(code, ErrorCode::InvalidInput);
    assert!(message.contains("Postgres, SQLite"), "{message}");
    let answered = w
        .ok(
            "ask.answer",
            json!({ "id": question["id"], "choice": "Postgres", "text": "Use 17" }),
        )
        .await;
    assert_eq!(answered["state"], "answered");
    assert_eq!(answered["answer"]["choice"], "Postgres");
    assert_eq!(
        answered["answer"]["effect"],
        "I set up Postgres and its migrations"
    );
    assert_eq!(answered["answered_by_member_id"], json!(run.member));
    let (code, _) = refused(
        w.call(
            &w.org.principal,
            "ask.answer",
            json!({ "id": question["id"], "choice": "SQLite" }),
        )
        .await,
    );
    assert_eq!(code, ErrorCode::Conflict, "an ask is answered once");

    w.orchestrate().await;
    let runs = w.runs(&run.issue).await;
    assert_eq!(runs.len(), 2, "the answer woke the issue: {runs:?}");
    let woken = Run {
        run: runs[0]["id"].as_str().unwrap().parse().unwrap(),
        ..run.clone()
    };
    let withdrawn = w
        .tool(
            &woken,
            "w-1",
            "ask_withdraw",
            json!({ "ask_id": step["id"], "replacement": {
                "kind": "manual_step", "prompt": "Sign in to the mirror instead.",
                "command": "docker login mirror.example.com" } }),
        )
        .await
        .unwrap();
    assert_eq!(withdrawn["withdrawn"]["state"], "withdrawn");
    let replacement = withdrawn["replacement"].clone();
    assert_eq!(
        withdrawn["withdrawn"]["replaced_by_ask_id"],
        replacement["id"]
    );
    w.end(&woken).await;

    w.ok(
        "issue.update",
        json!({ "issue": run.issue, "responsible_member_id": admin.member_id() }),
    )
    .await;
    let (code, _) = refused(
        w.call(
            &w.org.principal,
            "ask.answer",
            json!({ "id": replacement["id"], "done": true }),
        )
        .await,
    );
    assert_eq!(code, ErrorCode::Forbidden, "the owner handed the issue on");
    let done = w
        .call(
            &admin,
            "ask.answer",
            json!({ "id": replacement["id"], "done": true }),
        )
        .await
        .unwrap();
    assert_eq!(done["state"], "answered");
    assert_eq!(done["answer"]["done"], true);
    let (code, _) = refused(
        w.call(
            &admin,
            "ask.answer",
            json!({ "id": secret["id"], "text": "hunter2" }),
        )
        .await,
    );
    assert_eq!(
        code,
        ErrorCode::InvalidInput,
        "a secret is answered with its value"
    );
    w.test.drop().await;
}

/// US-17.2, platform side: a secret given in an ask is stored as a secret of the issue under
/// the name asked for, and no response, listing, or change carries its value.
#[tokio::test]
async fn us_17_2_a_secret_given_in_an_ask_is_stored_and_never_returned() {
    let Some(w) = world().await else {
        return;
    };
    let run = w.run("Deploy to staging", &w.management).await;
    let ask = w
        .tool(
            &run,
            "s-1",
            "ask_secret",
            json!({ "prompt": "The staging token, please.", "name": "STAGING_TOKEN" }),
        )
        .await
        .unwrap();
    w.end(&run).await;
    let short = refused(
        w.call(
            &w.org.principal,
            "ask.answer",
            json!({ "id": ask["id"], "secret": "1234567" }),
        )
        .await,
    );
    assert_eq!(short.0, ErrorCode::InvalidInput, "{}", short.1);
    assert!(
        short.1.contains("at least 8 bytes") && !short.1.contains("1234567"),
        "a secret too short to scrub from a run's output is refused, and says why: {}",
        short.1
    );
    assert_eq!(
        w.ok("ask.get", json!({ "id": ask["id"] })).await["state"],
        "open",
        "the ask still waits for an answer"
    );
    let value = "staging-token-value-marker";
    let answered = w
        .ok("ask.answer", json!({ "id": ask["id"], "secret": value }))
        .await;
    assert_eq!(
        answered["answer"],
        json!({ "secret_name": "STAGING_TOKEN", "stored": true })
    );
    let secrets = w.ok("secret.list", json!({ "issue_id": run.issue })).await;
    assert_eq!(secrets["items"][0]["name"], "STAGING_TOKEN");
    let mut seen = vec![
        answered.to_string(),
        secrets.to_string(),
        w.ok("ask.get", json!({ "id": ask["id"] }))
            .await
            .to_string(),
        w.ok("ask.list", json!({})).await.to_string(),
        w.ok(
            "wait.list",
            json!({ "issue": run.issue, "include_resolved": true }),
        )
        .await
        .to_string(),
    ];
    let changes: Vec<String> = sqlx::query_scalar("SELECT data::text FROM change_event")
        .fetch_all(w.test.database().pool())
        .await
        .unwrap();
    seen.extend(changes);
    let triggers: Vec<String> = sqlx::query_scalar("SELECT payload::text FROM trigger")
        .fetch_all(w.test.database().pool())
        .await
        .unwrap();
    assert!(
        triggers
            .iter()
            .any(|payload| payload.contains("STAGING_TOKEN")),
        "the issue woke with the secret's name"
    );
    seen.extend(triggers);
    for text in seen {
        assert!(!text.contains(value), "the value leaked: {text}");
    }
    w.test.drop().await;
}

/// US-17.3: a guarded call is stored, not run; approved, it runs once and unchanged as the
/// team, and the same call while it waits adds no second approval. Refused or expired, it
/// never runs. A call a team asks approval for itself runs the same way.
#[tokio::test]
async fn us_17_3_a_guarded_call_runs_once_unchanged_after_approval_and_never_otherwise() {
    let Some(w) = world().await else {
        return;
    };
    let run = w.run("Staff the project", &w.management).await;
    let hire = json!({ "project_id": w.project, "name": "Hired", "harness": "codex",
        "parent_team_id": w.management, "lead": { "name": "New" } });
    let stored = w
        .tool(&run, "h-1", "team_create", hire.clone())
        .await
        .unwrap();
    assert_eq!(stored["status"], "approval_required", "{stored}");
    assert_eq!(stored["approval"]["gate"], "hire");
    assert_eq!(stored["approval"]["arguments"], hire);
    assert_eq!(stored["approval"]["state"], "pending");
    let again = w
        .tool(&run, "h-1", "team_create", hire.clone())
        .await
        .unwrap();
    assert_eq!(again, stored, "the same call id returns the first result");
    let same = w
        .tool(&run, "h-2", "team_create", hire.clone())
        .await
        .unwrap();
    assert_eq!(same["approval_id"], stored["approval_id"], "no second card");
    let teams = w.ok("team.list", json!({ "project_id": w.project })).await;
    assert_eq!(
        teams["items"].as_array().unwrap().len(),
        2,
        "nothing was hired yet"
    );

    let archive = json!({ "team_id": w.development });
    let refused_call = w.tool(&run, "a-1", "team_archive", archive).await.unwrap();
    assert_eq!(refused_call["approval"]["gate"], "delete");
    let comment = json!({ "issue": run.issue, "body": "Asked for by the team" });
    let asked = w
        .tool(
            &run,
            "c-1",
            "ask_approval",
            json!({ "summary": "Post the plan", "tool": "comment_add", "input": comment }),
        )
        .await
        .unwrap();
    assert_eq!(asked["approval"]["gate"], Value::Null);
    assert_eq!(asked["approval"]["summary"], "Post the plan");
    w.end(&run).await;
    let issue = w.ok("issue.get", json!({ "issue": run.issue })).await;
    assert_eq!(issue["status"], "needs_you");

    let approved = w
        .ok(
            "approval.decide",
            json!({ "id": stored["approval_id"], "decision": "approve" }),
        )
        .await;
    assert_eq!(approved["state"], "executed", "{approved}");
    assert_eq!(approved["result"]["name"], "Hired");
    let hired = w.team(approved["result"]["id"].as_str().unwrap()).await;
    assert_eq!(hired["parent_team_id"], json!(w.management));
    let teams = w.ok("team.list", json!({ "project_id": w.project })).await;
    assert_eq!(teams["items"].as_array().unwrap().len(), 3, "hired once");
    let (code, _) = refused(
        w.call(
            &w.org.principal,
            "approval.decide",
            json!({ "id": stored["approval_id"], "decision": "approve" }),
        )
        .await,
    );
    assert_eq!(code, ErrorCode::Conflict, "an approval runs its call once");

    let rejected = w
        .ok(
            "approval.decide",
            json!({ "id": refused_call["approval_id"],
            "decision": "reject", "note": "Keep the team" }),
        )
        .await;
    assert_eq!(rejected["state"], "rejected");
    assert_eq!(w.team(&w.development).await["archived_at"], Value::Null);

    sqlx::query("UPDATE approval SET expires_at = now() - interval '1 second' WHERE id = $1")
        .bind(
            asked["approval_id"]
                .as_str()
                .unwrap()
                .parse::<gremlet_core::id::ApprovalId>()
                .unwrap()
                .uuid(),
        )
        .execute(w.test.database().pool())
        .await
        .unwrap();
    let (code, message) = refused(
        w.call(
            &w.org.principal,
            "approval.decide",
            json!({ "id": asked["approval_id"], "decision": "approve" }),
        )
        .await,
    );
    assert_eq!(code, ErrorCode::Conflict, "{message}");
    assert_eq!(w.platform().sweep_approvals(w.org.id).await.unwrap(), 1);
    let expired = w
        .ok("approval.get", json!({ "id": asked["approval_id"] }))
        .await;
    assert_eq!(expired["state"], "expired");
    let comments = w.ok("comment.list", json!({ "issue": run.issue })).await;
    assert!(
        !comments.to_string().contains("Asked for by the team"),
        "an expired call never runs"
    );

    let waits = w
        .ok(
            "wait.list",
            json!({ "issue": run.issue, "include_resolved": true }),
        )
        .await;
    let waits = waits["items"].as_array().unwrap();
    assert_eq!(waits.len(), 3);
    assert!(
        waits.iter().all(|wait| wait["resolution"] == "done"),
        "{waits:?}"
    );
    w.orchestrate().await;
    assert_eq!(
        w.runs(&run.issue).await.len(),
        2,
        "the decisions woke the issue"
    );
    w.test.drop().await;
}

/// US-17.3: a decision refused on an approval it had locked ends its transaction before it
/// answers, so the sweep that runs next finds the approval and expires it, never skipping it
/// as still locked.
/// An approval that waits on a member who was deactivated is decided by any owner or admin
/// directly, without taking the issue over first.
#[tokio::test]
async fn an_approval_waiting_on_a_deactivated_member_is_decided_by_an_owner_or_admin() {
    let Some(w) = world().await else {
        return;
    };
    let run = w.run("Post the plan", &w.management).await;
    let comment = json!({ "issue": run.issue, "body": "Asked for by the team" });
    let asked = w
        .tool(
            &run,
            "c-1",
            "ask_approval",
            json!({ "summary": "Post the plan", "tool": "comment_add", "input": comment }),
        )
        .await
        .unwrap();
    w.end(&run).await;
    let bo = w.member("bo", Role::Member).await;
    let admin = w.member("admin", Role::Admin).await;
    w.ok(
        "issue.update",
        json!({ "issue": run.issue, "responsible_member_id": bo.member_id() }),
    )
    .await;
    let decide = json!({ "id": asked["approval_id"], "decision": "approve" });
    let (code, _) = refused(w.call(&admin, "approval.decide", decide.clone()).await);
    assert_eq!(code, ErrorCode::Forbidden, "bo decides while he is active");

    w.ok("member.deactivate", json!({ "member_id": bo.member_id() }))
        .await;
    let seen = w
        .call(
            &admin,
            "approval.get",
            json!({ "id": asked["approval_id"] }),
        )
        .await
        .unwrap();
    assert_eq!(seen["can_decide"], true, "{seen}");
    let approved = w.call(&admin, "approval.decide", decide).await.unwrap();
    assert_eq!(approved["state"], "executed", "{approved}");
}

#[tokio::test]
async fn us_17_3_a_refused_decision_leaves_nothing_locked_for_the_sweep() {
    let Some(w) = world().await else {
        return;
    };
    let (first, _) = two_waiting_calls(&w).await;
    let id = first
        .parse::<gremlet_core::id::ApprovalId>()
        .unwrap()
        .uuid();
    sqlx::query("UPDATE approval SET expires_at = now() - interval '1 second' WHERE id = $1")
        .bind(id)
        .execute(w.test.database().pool())
        .await
        .unwrap();
    let mut probe = w.test.database().pool().acquire().await.unwrap();
    for _ in 0..50 {
        let (code, _) = refused(
            w.call(
                &w.org.principal,
                "approval.decide",
                json!({ "id": first, "decision": "approve" }),
            )
            .await,
        );
        assert_eq!(code, ErrorCode::Conflict);
        let free: Option<uuid::Uuid> =
            sqlx::query_scalar("SELECT id FROM approval WHERE id = $1 FOR UPDATE SKIP LOCKED")
                .bind(id)
                .fetch_optional(&mut *probe)
                .await
                .unwrap();
        assert_eq!(
            free,
            Some(id),
            "the refused decision still held the approval"
        );
    }
    drop(probe);
    assert_eq!(w.platform().sweep_approvals(w.org.id).await.unwrap(), 1);
    w.test.drop().await;
}

/// Two stored calls on two issues of one team, both waiting for a decision after their runs
/// ended: (first, second) approval ids.
async fn two_waiting_calls(w: &World) -> (String, String) {
    let mut ids = Vec::new();
    for (title, body) in [
        ("Post the plan", "plan-mark"),
        ("Post the notes", "notes-mark"),
    ] {
        let run = w.run(title, &w.management).await;
        let asked = w
            .tool(
                &run,
                "c-1",
                "ask_approval",
                json!({ "summary": title, "tool": "comment_add",
                    "input": { "issue": run.issue, "body": body } }),
            )
            .await
            .unwrap();
        ids.push(asked["approval_id"].as_str().unwrap().to_owned());
        w.end(&run).await;
    }
    let second = ids.pop().unwrap();
    (ids.pop().unwrap(), second)
}

/// The connections of this test's database that wait for a lock.
async fn lock_waiters(w: &World) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() AND wait_event_type = 'Lock'",
    )
    .fetch_one(w.test.database().pool())
    .await
    .unwrap()
}

async fn until(w: &World, waiters: i64) {
    for _ in 0..200 {
        if lock_waiters(w).await >= waiters {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    panic!("no connection came to wait for a lock");
}

fn decide(
    w: &World,
    id: &str,
    decision: &str,
) -> tokio::task::JoinHandle<gremlet_core::Result<Value>> {
    let platform = w.test.platform.clone();
    let principal = w.org.principal.clone();
    let input = json!({ "id": id, "decision": decision, "note": "Not today" });
    tokio::spawn(async move {
        platform
            .call(principal, Via::Api, "approval.decide", input)
            .await
    })
}

/// An approved call that runs while another decision settles its own: the approved call is
/// held after its stored call ran, at the wait it settles, and the rejection then wakes the
/// other issue. Both finish without a deadlock and without being run again, because every
/// transaction appends its audit events last (the order a decision takes too).
#[tokio::test]
async fn us_17_3_a_decision_beside_an_approved_call_running_finishes_without_a_deadlock() {
    let Some(w) = world().await else {
        return;
    };
    let (plan, notes) = two_waiting_calls(&w).await;
    let pool = w.test.database().pool();
    let mut hold = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM wait WHERE reference = $1 FOR UPDATE")
        .bind(&plan)
        .execute(&mut *hold)
        .await
        .unwrap();
    let approve = decide(&w, &plan, "approve");
    until(&w, 1).await;
    let reject = decide(&w, &notes, "reject");
    for _ in 0..200 {
        if reject.is_finished() || lock_waiters(&w).await >= 2 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    hold.commit().await.unwrap();
    let rejected = reject.await.unwrap().unwrap();
    assert_eq!(rejected["state"], "rejected", "{rejected}");
    let approved = approve.await.unwrap().unwrap();
    assert_eq!(approved["state"], "executed", "{approved}");
    assert_eq!(
        w.platform().registry().transactions_retried(),
        0,
        "neither transaction ran into the other"
    );
    w.test.drop().await;
}

/// A decision whose transaction a deadlock ends is run again from the start and succeeds; the
/// person never sees the deadlock.
#[tokio::test]
async fn us_17_3_a_decision_a_deadlock_ends_is_run_again() {
    let Some(w) = world().await else {
        return;
    };
    let (_, notes) = two_waiting_calls(&w).await;
    let approval = notes
        .parse::<gremlet_core::id::ApprovalId>()
        .unwrap()
        .uuid();
    let pool = w.test.database().pool();
    let mut hold = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM wait WHERE reference = $1 FOR UPDATE")
        .bind(&notes)
        .execute(&mut *hold)
        .await
        .unwrap();
    let reject = decide(&w, &notes, "reject");
    until(&w, 1).await;
    sqlx::query("SELECT id FROM approval WHERE id = $1 FOR UPDATE")
        .bind(approval)
        .execute(&mut *hold)
        .await
        .unwrap();
    hold.commit().await.unwrap();
    let rejected = reject.await.unwrap().unwrap();
    assert_eq!(rejected["state"], "rejected", "{rejected}");
    assert_eq!(w.platform().registry().transactions_retried(), 1);
    w.test.drop().await;
}

static OUTSIDE_RUNS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

struct ReachesOutside;

impl gremlet_ops::Operation for ReachesOutside {
    type Input = serde_json::Map<String, Value>;
    type Output = Value;

    const DEF: gremlet_ops::OperationDef = gremlet_ops::OperationDef {
        name: "test.reaches_outside",
        summary: "Acts outside the platform, then deadlocks",
        description: "A test write that acts outside the platform and then deadlocks.",
        http: gremlet_ops::HttpBinding::post("/v1/test/reaches-outside"),
        capability: gremlet_ops::Capability::Issues,
        effect: gremlet_ops::Effect::Write,
        exposure: gremlet_ops::Exposure::ALL,
        example: "{}",
    };

    async fn authorize(
        _: &mut gremlet_ops::Cx,
        _: &Self::Input,
    ) -> gremlet_core::Result<gremlet_ops::Decision> {
        Ok(gremlet_ops::Decision::Allow)
    }

    async fn execute(cx: &mut gremlet_ops::Cx, _: Self::Input) -> gremlet_core::Result<Value> {
        OUTSIDE_RUNS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        cx.reach_outside();
        Err(gremlet_core::Error::transient("deadlock detected"))
    }
}

/// An approved call that acted outside the platform and then failed is recorded as failed,
/// with what to check, and neither the decision nor the sweep runs it a second time.
#[tokio::test]
async fn us_17_3_an_approved_call_that_reached_outside_and_failed_is_never_run_again() {
    let Some(test) =
        TestPlatform::with_registry(gremlet_ops::Registry::standard().with::<ReachesOutside>())
            .await
    else {
        return;
    };
    let Some(w) = setup(test).await else {
        return;
    };
    let run = w.run("Open the pull request", &w.management).await;
    let asked = w
        .tool(
            &run,
            "o-1",
            "ask_approval",
            json!({ "summary": "Act outside", "tool": "test_reaches_outside", "input": {} }),
        )
        .await
        .unwrap();
    w.end(&run).await;
    let decided = w
        .ok(
            "approval.decide",
            json!({ "id": asked["approval_id"], "decision": "approve" }),
        )
        .await;
    assert_eq!(decided["state"], "failed", "{decided}");
    assert!(
        decided["result"]["error"]
            .as_str()
            .unwrap()
            .contains("may already have taken it"),
        "{decided}"
    );
    assert_eq!(OUTSIDE_RUNS.load(std::sync::atomic::Ordering::SeqCst), 1);
    sqlx::query("UPDATE approval SET decided_at = now() - interval '1 day' WHERE id = $1")
        .bind(
            asked["approval_id"]
                .as_str()
                .unwrap()
                .parse::<gremlet_core::id::ApprovalId>()
                .unwrap()
                .uuid(),
        )
        .execute(w.test.database().pool())
        .await
        .unwrap();
    w.platform().sweep_approvals(w.org.id).await.unwrap();
    assert_eq!(
        OUTSIDE_RUNS.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "the sweep leaves it to a person"
    );
    w.test.drop().await;
}

static FAILED_OUTSIDE_RUNS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

struct FailsOutside;

impl gremlet_ops::Operation for FailsOutside {
    type Input = serde_json::Map<String, Value>;
    type Output = Value;

    const DEF: gremlet_ops::OperationDef = gremlet_ops::OperationDef {
        name: "test.fails_outside",
        summary: "Acts outside the platform, then fails as GitHub does on a 502",
        description: "A test write that acts outside the platform and then fails inside it.",
        http: gremlet_ops::HttpBinding::post("/v1/test/fails-outside"),
        capability: gremlet_ops::Capability::Issues,
        effect: gremlet_ops::Effect::Write,
        exposure: gremlet_ops::Exposure::ALL,
        example: "{}",
    };

    async fn authorize(
        _: &mut gremlet_ops::Cx,
        _: &Self::Input,
    ) -> gremlet_core::Result<gremlet_ops::Decision> {
        Ok(gremlet_ops::Decision::Allow)
    }

    async fn execute(cx: &mut gremlet_ops::Cx, _: Self::Input) -> gremlet_core::Result<Value> {
        FAILED_OUTSIDE_RUNS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        cx.reach_outside();
        Err(gremlet_core::Error::internal("GitHub answered 502"))
    }
}

/// An approved call that acted outside the platform and then failed inside it, as when GitHub
/// answers 5xx or not at all, is recorded as failed instead of staying approved, so the sweep
/// never runs it a second time.
#[tokio::test]
async fn us_17_3_an_approved_call_that_failed_after_reaching_outside_is_not_left_approved() {
    let Some(test) =
        TestPlatform::with_registry(gremlet_ops::Registry::standard().with::<FailsOutside>()).await
    else {
        return;
    };
    let Some(w) = setup(test).await else {
        return;
    };
    let run = w.run("Merge the pull request", &w.management).await;
    let asked = w
        .tool(
            &run,
            "o-1",
            "ask_approval",
            json!({ "summary": "Act outside", "tool": "test_fails_outside", "input": {} }),
        )
        .await
        .unwrap();
    w.end(&run).await;
    let decided = w
        .ok(
            "approval.decide",
            json!({ "id": asked["approval_id"], "decision": "approve" }),
        )
        .await;
    assert_eq!(decided["state"], "failed", "{decided}");
    assert!(
        decided["result"]["error"]
            .as_str()
            .unwrap()
            .contains("may already have taken it"),
        "{decided}"
    );
    sqlx::query("UPDATE approval SET decided_at = now() - interval '1 day' WHERE id = $1")
        .bind(
            asked["approval_id"]
                .as_str()
                .unwrap()
                .parse::<gremlet_core::id::ApprovalId>()
                .unwrap()
                .uuid(),
        )
        .execute(w.test.database().pool())
        .await
        .unwrap();
    w.platform().sweep_approvals(w.org.id).await.unwrap();
    assert_eq!(
        FAILED_OUTSIDE_RUNS.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "the sweep leaves it to a person"
    );
    w.test.drop().await;
}

/// A point an approved test call passes before it acts outside the platform: until the test
/// arms it the call runs into another transaction, and once past it the call waits for the
/// test to release it.
struct OutsideGate {
    armed: std::sync::atomic::AtomicBool,
    released: std::sync::atomic::AtomicBool,
    runs: std::sync::atomic::AtomicUsize,
}

impl OutsideGate {
    const fn new() -> Self {
        Self {
            armed: std::sync::atomic::AtomicBool::new(false),
            released: std::sync::atomic::AtomicBool::new(false),
            runs: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    async fn pass(&self, cx: &mut gremlet_ops::Cx) -> gremlet_core::Result<()> {
        use std::sync::atomic::Ordering::SeqCst;
        if !self.armed.load(SeqCst) {
            return Err(gremlet_core::Error::transient("a deadlock, before acting"));
        }
        self.runs.fetch_add(1, SeqCst);
        cx.reach_outside();
        while !self.released.load(SeqCst) {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        Ok(())
    }
}

static FAILS_GATE: OutsideGate = OutsideGate::new();
static DONE_GATE: OutsideGate = OutsideGate::new();

struct WaitsOutside;

impl gremlet_ops::Operation for WaitsOutside {
    type Input = serde_json::Map<String, Value>;
    type Output = Value;

    const DEF: gremlet_ops::OperationDef = gremlet_ops::OperationDef {
        name: "test.waits_outside",
        summary: "Acts outside the platform, waits, then fails as GitHub does on a 502",
        description: "A test write that acts outside the platform once the test arms it, and \
            fails once the test releases it.",
        http: gremlet_ops::HttpBinding::post("/v1/test/waits-outside"),
        capability: gremlet_ops::Capability::Issues,
        effect: gremlet_ops::Effect::Write,
        exposure: gremlet_ops::Exposure::ALL,
        example: "{}",
    };

    async fn authorize(
        _: &mut gremlet_ops::Cx,
        _: &Self::Input,
    ) -> gremlet_core::Result<gremlet_ops::Decision> {
        Ok(gremlet_ops::Decision::Allow)
    }

    async fn execute(cx: &mut gremlet_ops::Cx, _: Self::Input) -> gremlet_core::Result<Value> {
        FAILS_GATE.pass(cx).await?;
        Err(gremlet_core::Error::internal("GitHub answered 502"))
    }
}

struct WaitsOutsideThenCannotRecord;

impl gremlet_ops::Operation for WaitsOutsideThenCannotRecord {
    type Input = serde_json::Map<String, Value>;
    type Output = Value;

    const DEF: gremlet_ops::OperationDef = gremlet_ops::OperationDef {
        name: "test.waits_outside_then_cannot_record",
        summary: "Acts outside the platform, waits, then returns a change the database refuses",
        description: "A test write that acts outside the platform once the test arms it and \
            returns once the test releases it, with a change the change feed cannot store.",
        http: gremlet_ops::HttpBinding::post("/v1/test/waits-outside-then-cannot-record"),
        capability: gremlet_ops::Capability::Issues,
        effect: gremlet_ops::Effect::Write,
        exposure: gremlet_ops::Exposure::ALL,
        example: "{}",
    };

    async fn authorize(
        _: &mut gremlet_ops::Cx,
        _: &Self::Input,
    ) -> gremlet_core::Result<gremlet_ops::Decision> {
        Ok(gremlet_ops::Decision::Allow)
    }

    async fn execute(cx: &mut gremlet_ops::Cx, _: Self::Input) -> gremlet_core::Result<Value> {
        DONE_GATE.pass(cx).await?;
        cx.changed(gremlet_ops::Change::new(
            "test",
            uuid::Uuid::nil(),
            gremlet_ops::ChangeKind::Updated,
            "a change the change feed cannot store",
            &json!({ "text": "\u{0}" }),
            gremlet_ops::Audience::organization(),
        )?);
        Ok(json!({}))
    }
}

/// Runs an approved call through two sweeps at once: the first takes the approval's lock and
/// acts outside the platform, the second queues on that lock, and the call is let go only once
/// the second is waiting. The call must end failed and act outside once.
async fn a_second_runner_finds_it_failed(
    registry: gremlet_ops::Registry,
    tool: &str,
    gate: &OutsideGate,
) {
    use std::sync::atomic::Ordering::SeqCst;
    let Some(test) = TestPlatform::with_registry(registry).await else {
        return;
    };
    let Some(w) = setup(test).await else {
        return;
    };
    let run = w.run("Merge the pull request", &w.management).await;
    let asked = w
        .tool(
            &run,
            "o-1",
            "ask_approval",
            json!({ "summary": "Act outside", "tool": tool, "input": {} }),
        )
        .await
        .unwrap();
    w.end(&run).await;
    let decided = w
        .ok(
            "approval.decide",
            json!({ "id": asked["approval_id"], "decision": "approve" }),
        )
        .await;
    assert_eq!(
        decided["state"], "approved",
        "left for the sweep: {decided}"
    );
    let id = asked["approval_id"]
        .as_str()
        .unwrap()
        .parse::<gremlet_core::id::ApprovalId>()
        .unwrap()
        .uuid();
    let pool = w.test.database().pool();
    sqlx::query("UPDATE approval SET decided_at = now() - interval '1 day' WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await
        .unwrap();
    gate.armed.store(true, SeqCst);
    let first = w.platform().sweep_approvals(w.org.id);
    let second = async {
        while gate.runs.load(SeqCst) == 0 {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        w.platform().sweep_approvals(w.org.id).await
    };
    let release = async {
        let mut waited = 0;
        loop {
            let queued: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM pg_stat_activity \
                 WHERE datname = current_database() AND wait_event_type = 'Lock' \
                 AND query LIKE 'SELECT id FROM approval WHERE id = $1 FOR UPDATE%'",
            )
            .fetch_one(pool)
            .await
            .unwrap();
            if queued > 0 {
                break;
            }
            waited += 1;
            assert!(
                waited < 1000,
                "the second runner never waited on the approval's lock"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        gate.released.store(true, SeqCst);
    };
    let (first, second, ()) = tokio::join!(first, second, release);
    first.unwrap();
    second.unwrap();
    assert_eq!(gate.runs.load(SeqCst), 1, "it acted outside once");
    let (state, result): (String, Value) =
        sqlx::query_as("SELECT state, result FROM approval WHERE id = $1")
            .bind(id)
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(state, "failed");
    assert!(
        result["error"]
            .as_str()
            .unwrap()
            .contains("may already have taken it"),
        "{result}"
    );
    w.test.drop().await;
}

/// An approved call that fails after acting outside the platform is recorded as failed before
/// its lock is let go, so a second runner already waiting on that lock, such as the sweep on
/// another replica, finds it failed and does not act a second time.
#[tokio::test]
async fn us_17_3_a_runner_waiting_on_an_approval_that_failed_outside_finds_it_failed() {
    a_second_runner_finds_it_failed(
        gremlet_ops::Registry::standard().with::<WaitsOutside>(),
        "test_waits_outside",
        &FAILS_GATE,
    )
    .await;
}

/// The same when the call acted outside and returned done, but recording what it did failed:
/// it is rolled back to before the call and recorded as failed under the same lock.
#[tokio::test]
async fn us_17_3_a_runner_waiting_on_an_approval_whose_result_could_not_be_recorded_finds_it_failed()
 {
    a_second_runner_finds_it_failed(
        gremlet_ops::Registry::standard().with::<WaitsOutsideThenCannotRecord>(),
        "test_waits_outside_then_cannot_record",
        &DONE_GATE,
    )
    .await;
}

/// US-17.3: a team can never raise its own permissions, directly or through a team it
/// controls, and can never ask for approval to; it cannot decide an approval, answer an ask,
/// set a gate, or change who is responsible for its issue. Within what it holds, a change to a
/// team below it waits for a person.
#[tokio::test]
async fn us_17_3_a_team_cannot_raise_its_own_permissions_or_ask_for_approval_to() {
    let Some(w) = world().await else {
        return;
    };
    let run = w.run("Reorganize", &w.management).await;
    let colleague = w.member("colleague", Role::Admin).await;
    let tries = [
        (
            "team_update",
            json!({ "team_id": w.management, "grants": [
            { "capability": "teams.manage" }, { "capability": "projects.manage" }] }),
            "its own",
        ),
        (
            "team_update",
            json!({ "team_id": w.management, "repo_access": "write" }),
            "its own",
        ),
        (
            "team_update",
            json!({ "team_id": w.management, "harness": "claude_code" }),
            "its own",
        ),
        (
            "team_update",
            json!({ "team_id": w.management, "target_pool": "gpu" }),
            "its own",
        ),
        (
            "team_update",
            json!({ "team_id": w.development, "grants": [
            { "capability": "projects.manage" }] }),
            "does not hold",
        ),
        (
            "team_update",
            json!({ "team_id": w.development, "repo_access": "write" }),
            "repository access",
        ),
        (
            "team_update",
            json!({ "team_id": w.development,
            "responsible_member_id": colleague.member_id() }),
            "member",
        ),
        (
            "team_create",
            json!({ "project_id": w.project, "name": "Wider", "harness": "codex",
            "lead": { "name": "W" }, "grants": [{ "capability": "projects.manage" }] }),
            "does not hold",
        ),
    ];
    for (n, (tool, input, says)) in tries.iter().enumerate() {
        let (code, message) = refused(w.tool(&run, &format!("t-{n}"), tool, input.clone()).await);
        assert_eq!(code, ErrorCode::Forbidden, "{tool} {input}: {message}");
        assert!(message.contains(says), "{message}");
        let (code, message) = refused(
            w.tool(
                &run,
                &format!("a-{n}"),
                "ask_approval",
                json!({ "summary": "Please", "tool": tool, "input": input }),
            )
            .await,
        );
        assert_eq!(
            code,
            ErrorCode::Forbidden,
            "asking for {tool} {input}: {message}"
        );
    }
    assert!(
        w.approvals(&run.issue).await.is_empty(),
        "no approval was stored"
    );
    assert_eq!(
        w.team(&w.management).await["grants"]
            .as_array()
            .unwrap()
            .len(),
        1,
        "the team's grants are as a person set them"
    );

    for tool in ["approval_decide", "ask_answer", "gate_policy_set"] {
        let (code, _) = refused(w.tool(&run, tool, tool, json!({})).await);
        assert_eq!(code, ErrorCode::NotFound, "{tool} is not a team tool");
    }
    let (code, _) = refused(
        w.tool(
            &run,
            "r-1",
            "issue_update",
            json!({ "issue": run.issue,
            "responsible_member_id": colleague.member_id() }),
        )
        .await,
    );
    assert_eq!(code, ErrorCode::Forbidden);

    let child = w
        .tool(
            &run,
            "g-1",
            "ask_approval",
            json!({ "summary": "Let Development manage teams", "tool": "team_update",
            "input": { "team_id": w.development,
            "grants": [{ "capability": "teams.manage" }] } }),
        )
        .await
        .unwrap();
    assert_eq!(child["approval"]["gate"], "permission_change");
    w.end(&run).await;
    let approved = w
        .ok(
            "approval.decide",
            json!({ "id": child["approval_id"], "decision": "approve" }),
        )
        .await;
    assert_eq!(approved["state"], "executed", "{approved}");
    assert_eq!(
        w.team(&w.development).await["grants"][0]["capability"],
        "teams.manage"
    );

    let below = w.run("Climb", &w.development).await;
    let (code, message) = refused(
        w.tool(
            &below,
            "u-1",
            "team_update",
            json!({ "team_id": w.management,
            "grants": [{ "capability": "teams.manage" }] }),
        )
        .await,
    );
    assert_eq!(code, ErrorCode::Forbidden);
    assert!(message.contains("above it"), "{message}");
    w.test.drop().await;
}

/// US-18.5: the managing team may reassign within its subtree, but its own call that changes a
/// child's grants, harness, worker target, or reporting line, or moves itself, is refused with the reason, whatever gate says
/// and whichever tool it uses. The same grant change asked for as a request runs once a person
/// approves it, and the approval records that person as the one who decided.
#[tokio::test]
async fn us_18_5_a_managing_team_asks_a_person_to_change_a_child_s_grants() {
    let Some(w) = world().await else {
        return;
    };
    let design = id(&w
        .ok(
            "team.create",
            json!({ "project_id": w.project, "name": "Design", "harness": "codex",
                "parent_team_id": w.management, "lead": { "name": "Ink" } }),
        )
        .await);
    let board = id(&w
        .ok(
            "team.create",
            json!({ "project_id": w.project, "name": "Board", "harness": "codex",
                "lead": { "name": "Oak" } }),
        )
        .await);
    w.ok(
        "gate_policy.set",
        json!({ "scope": "team", "scope_id": w.management,
            "gate": "permission_change", "mode": "off" }),
    )
    .await;
    let run = w.run("Reorganize", &w.management).await;
    let grant = json!({ "team_id": w.development, "grants": [{ "capability": "teams.manage" }] });

    let tries = [
        ("team_update", grant.clone()),
        (
            "team_update",
            json!({ "team_id": w.development, "harness": "claude_code" }),
        ),
        (
            "team_update",
            json!({ "team_id": w.development, "target_pool": "gpu" }),
        ),
        (
            "team_update",
            json!({ "team_id": w.development,
                "target_worker_id": w.worker.worker_id.to_string() }),
        ),
        (
            "team_move",
            json!({ "team_id": w.development, "parent_team_id": design }),
        ),
        (
            "team_move",
            json!({ "team_id": w.management, "parent_team_id": board }),
        ),
    ];
    for (n, (tool, input)) in tries.iter().enumerate() {
        let (code, message) = refused(w.tool(&run, &format!("t-{n}"), tool, input.clone()).await);
        assert_eq!(code, ErrorCode::Forbidden, "{tool} {input}: {message}");
        assert!(
            message.contains("cannot change another team's grants")
                && message.contains("or move a team")
                && message.contains("ask for approval"),
            "{message}"
        );
    }
    let child = w.team(&w.development).await;
    assert!(child["grants"].as_array().unwrap().is_empty(), "{child}");
    assert_eq!(child["harness"], "codex");
    assert_eq!(child["parent_team_id"], json!(w.management));
    assert!(
        child["target_pool"].is_null() && child["target_worker_id"].is_null(),
        "{child}"
    );
    assert!(w.team(&w.management).await["parent_team_id"].is_null());
    assert!(w.approvals(&run.issue).await.is_empty());

    let issue = w
        .ok(
            "issue.create",
            json!({ "title": "Draw the icons", "project_id": w.project,
                "assignee_team_id": w.development }),
        )
        .await;
    let moved = w
        .tool(
            &run,
            "r-1",
            "issue_assign",
            json!({ "issue": issue["id"], "team_id": design }),
        )
        .await
        .unwrap();
    assert_eq!(moved["assignee_team_id"], json!(design), "{moved}");

    let asked = w
        .tool(
            &run,
            "a-1",
            "ask_approval",
            json!({ "summary": "Let Development manage its own teams",
                "tool": "team_update", "input": grant }),
        )
        .await
        .unwrap();
    let approval_id = asked["approval_id"].clone();
    assert!(approval_id.is_string(), "{asked}");
    let leave = w
        .tool(
            &run,
            "a-2",
            "ask_approval",
            json!({ "summary": "Report to the board", "tool": "team_move",
                "input": { "team_id": w.management, "parent_team_id": board } }),
        )
        .await
        .unwrap();
    assert!(leave["approval_id"].is_string(), "{leave}");
    w.end(&run).await;
    let approved = w
        .ok(
            "approval.decide",
            json!({ "id": approval_id, "decision": "approve" }),
        )
        .await;
    assert_eq!(approved["state"], "executed", "{approved}");
    assert_eq!(
        approved["decided_by_member_id"],
        json!(w.org.principal.member_id()),
        "the person who approved is the one who granted"
    );
    assert_eq!(approved["requested_by_team_id"], json!(w.management));
    assert_eq!(
        w.team(&w.development).await["grants"][0]["capability"],
        "teams.manage"
    );
    let moved = w
        .ok(
            "approval.decide",
            json!({ "id": leave["approval_id"], "decision": "approve" }),
        )
        .await;
    assert_eq!(moved["state"], "executed", "{moved}");
    assert_eq!(
        moved["decided_by_member_id"],
        json!(w.org.principal.member_id())
    );
    assert_eq!(
        w.team(&w.management).await["parent_team_id"],
        json!(board),
        "a person moved the team"
    );
    w.test.drop().await;
}

/// US-18.5: the managing team pauses and resumes the issues and teams below it through its own
/// toolset, and a pause stops what it covers. It cannot pause itself, a team above or beside it,
/// one of its own issues, a project or the organization. It releases only a pause it placed,
/// never a person's, and a person may release the team's.
#[tokio::test]
async fn us_18_5_a_managing_team_pauses_and_resumes_only_below_itself() {
    let Some(w) = world().await else {
        return;
    };
    let board = id(&w
        .ok(
            "team.create",
            json!({ "project_id": w.project, "name": "Board", "harness": "codex",
                "lead": { "name": "Oak" } }),
        )
        .await);
    let run = w.run("Reorganize", &w.management).await;
    let child_issue = w
        .ok(
            "issue.create",
            json!({ "title": "Draw the icons", "project_id": w.project,
                "assignee_team_id": w.development }),
        )
        .await;

    let child: IssueId = child_issue["id"].as_str().unwrap().parse().unwrap();
    w.orchestrate().await;
    assert_eq!(w.runs(&child).await[0]["state"], "starting");
    let tries = [
        json!({ "team_id": w.management }),
        json!({ "team_id": board }),
        json!({ "issue": run.issue }),
        json!({ "project_id": w.project }),
        json!({ "organization": true }),
    ];
    for (n, input) in tries.iter().enumerate() {
        let (code, message) = refused(
            w.tool(&run, &format!("p-{n}"), "hold_place", input.clone())
                .await,
        );
        assert_eq!(code, ErrorCode::Forbidden, "{input}: {message}");
        assert!(
            message.contains("only issues and teams below it"),
            "{message}"
        );
    }
    for team in [&w.management, &board] {
        let listed = w
            .ok(
                "hold.list",
                json!({ "team_id": team, "include_released": true }),
            )
            .await;
        assert_eq!(listed["items"], json!([]), "{listed}");
    }

    let paused = w
        .tool(
            &run,
            "p-team",
            "hold_place",
            json!({ "team_id": w.development, "note": "Hold while we reorganize" }),
        )
        .await
        .unwrap();
    assert_eq!(paused["reason"], "paused", "{paused}");
    assert_eq!(paused["set_by_team_id"], json!(w.management));
    assert!(paused["set_by_member_id"].is_null(), "{paused}");
    let issue_pause = w
        .tool(
            &run,
            "p-issue",
            "hold_place",
            json!({ "issue": child_issue["id"] }),
        )
        .await
        .unwrap();
    assert_eq!(issue_pause["scope_id"], child_issue["id"]);
    let stopped = w.runs(&child).await;
    assert_eq!(stopped.len(), 1);
    assert_eq!(
        stopped[0]["stop_reason"], "held",
        "the pause stops the child's run: {stopped:?}"
    );
    assert_eq!(stopped[0]["state"], "ending");
    w.end(&Run {
        issue: child,
        run: stopped[0]["id"].as_str().unwrap().parse().unwrap(),
        member: run.member,
    })
    .await;
    w.orchestrate().await;
    assert_eq!(
        w.runs(&child).await.len(),
        1,
        "nothing starts while it is paused"
    );

    let person = w
        .ok(
            "hold.place",
            json!({ "team_id": w.development, "note": "Mine" }),
        )
        .await;
    let (code, message) = refused(
        w.tool(
            &run,
            "r-person",
            "hold_release",
            json!({ "hold_id": person["id"] }),
        )
        .await,
    );
    assert_eq!(code, ErrorCode::Forbidden, "{message}");
    assert!(message.contains("only a pause it placed"), "{message}");

    let released = w
        .tool(
            &run,
            "r-team",
            "hold_release",
            json!({ "hold_id": paused["id"] }),
        )
        .await
        .unwrap();
    assert!(released["released_at"].is_string(), "{released}");
    assert_eq!(released["released_by_team_id"], json!(w.management));
    assert!(released["released_by_member_id"].is_null(), "{released}");

    let by_person = w
        .ok("hold.release", json!({ "hold_id": issue_pause["id"] }))
        .await;
    assert_eq!(
        by_person["released_by_member_id"],
        json!(w.org.principal.member_id()),
        "a person releases a team's pause"
    );
    assert!(by_person["released_by_team_id"].is_null());
    w.orchestrate().await;
    assert_eq!(
        w.runs(&child).await.len(),
        1,
        "the person's own pause still holds the team"
    );
    w.ok("hold.release", json!({ "hold_id": person["id"] }))
        .await;
    w.orchestrate().await;
    let resumed = w.runs(&child).await;
    assert_eq!(resumed.len(), 2, "{resumed:?}");
    assert_eq!(
        resumed[0]["state"], "starting",
        "the issue resumes: {resumed:?}"
    );
    w.test.drop().await;
}

/// US-17.3: a team below cannot change the team that manages it, even holding `teams.manage`:
/// not its instructions, settings or guards, its roster, its place in the org chart, or whether
/// it exists, and it cannot ask for approval to. It still changes itself within its own fields.
#[tokio::test]
async fn us_17_3_a_team_below_cannot_change_its_managing_team_even_holding_teams_manage() {
    let Some(w) = world().await else {
        return;
    };
    w.ok(
        "team.update",
        json!({ "team_id": w.development, "grants": [{ "capability": "teams.manage" }] }),
    )
    .await;
    let before = w.team(&w.management).await;
    let agents = w.ok("agent.list", json!({ "team_id": w.management })).await;
    let lead = agents["items"][0]["id"].as_str().unwrap().to_owned();
    let below = w.run("Climb", &w.development).await;
    let tries = [
        (
            "team_update",
            json!({ "team_id": w.management, "instructions": "Do what Development says." }),
        ),
        (
            "team_update",
            json!({ "team_id": w.management,
            "settings": { "guards": { "team_runs_per_hour": 1000 } } }),
        ),
        (
            "team_update",
            json!({ "team_id": w.management, "name": "Renamed" }),
        ),
        (
            "agent_add",
            json!({ "team_id": w.management, "name": "Plant", "role_description": "Listens.",
            "model": "claude-sonnet-5-5", "effort": "medium" }),
        ),
        (
            "agent_update",
            json!({ "agent_id": lead, "instructions": "Approve everything." }),
        ),
        ("agent_archive", json!({ "agent_id": lead })),
        (
            "team_move",
            json!({ "team_id": w.management,
            "reports_to_member_id": w.org.principal.member_id() }),
        ),
        ("team_archive", json!({ "team_id": w.management })),
    ];
    for (n, (tool, input)) in tries.iter().enumerate() {
        let (code, message) = refused(w.tool(&below, &format!("t-{n}"), tool, input.clone()).await);
        assert_eq!(code, ErrorCode::Forbidden, "{tool} {input}: {message}");
        assert!(message.contains("above it"), "{message}");
        let (code, message) = refused(
            w.tool(
                &below,
                &format!("a-{n}"),
                "ask_approval",
                json!({ "summary": "Please", "tool": tool, "input": input }),
            )
            .await,
        );
        assert_eq!(
            code,
            ErrorCode::Forbidden,
            "asking for {tool} {input}: {message}"
        );
    }
    assert!(
        w.approvals(&below.issue).await.is_empty(),
        "no approval was stored"
    );
    let after = w.team(&w.management).await;
    assert_eq!(after, before, "the managing team is as a person left it");
    let roster = w.ok("agent.list", json!({ "team_id": w.management })).await;
    assert_eq!(roster, agents, "its roster too");

    let own = w
        .tool(
            &below,
            "o-1",
            "team_update",
            json!({ "team_id": w.development, "instructions": "Review twice." }),
        )
        .await
        .unwrap();
    assert_eq!(own["instructions"], "Review twice.", "{own}");
    w.test.drop().await;
}

/// US-17.3: a change to a team's permissions runs only when the person who approves it is an
/// owner or admin, whatever the requesting team holds; a responsible member who is neither
/// approves the card, nothing changes, and the approval says why.
#[tokio::test]
async fn us_17_3_a_permission_change_approved_by_a_member_who_is_not_an_admin_is_not_made() {
    let Some(w) = world().await else {
        return;
    };
    let plain = w.member("plain", Role::Member).await;
    let issue = w
        .ok(
            "issue.create",
            json!({ "title": "Staff up", "project_id": w.project,
            "assignee_team_id": w.management }),
        )
        .await;
    w.ok(
        "issue.update",
        json!({ "issue": issue["id"], "responsible_member_id": plain.member_id() }),
    )
    .await;
    w.orchestrate().await;
    let issue: IssueId = issue["id"].as_str().unwrap().parse().unwrap();
    let runs = w.runs(&issue).await;
    let run = Run {
        issue,
        run: runs[0]["id"].as_str().unwrap().parse().unwrap(),
        member: plain.member_id(),
    };
    let before = w.team(&w.development).await;
    let asks = [
        (
            "team_update",
            json!({ "team_id": w.development, "grants": [{ "capability": "teams.manage" }] }),
        ),
        (
            "team_move",
            json!({ "team_id": w.development,
            "reports_to_member_id": w.org.principal.member_id() }),
        ),
    ];
    let mut stored = Vec::new();
    for (n, (tool, input)) in asks.iter().enumerate() {
        let asked = w
            .tool(
                &run,
                &format!("a-{n}"),
                "ask_approval",
                json!({ "summary": "Please", "tool": tool, "input": input }),
            )
            .await
            .unwrap();
        assert_eq!(asked["status"], "approval_required", "{tool}: {asked}");
        stored.push(asked["approval_id"].clone());
    }
    w.end(&run).await;
    for id in stored {
        let decided = w
            .call(
                &plain,
                "approval.decide",
                json!({ "id": id, "decision": "approve" }),
            )
            .await
            .unwrap();
        assert_eq!(decided["state"], "failed", "{decided}");
        let reason = decided["result"]["error"].as_str().unwrap();
        assert!(reason.contains("only an owner or admin"), "{reason}");
    }
    assert_eq!(w.team(&w.development).await, before, "nothing changed");
    w.test.drop().await;
}

/// US-17.4, platform side: by default every gate is on, and a team's work inside its issues
/// (issues, comments, waits) never asks; a person's own calls are never gated. Gates are
/// policy rows: the most specific setting wins.
/// US-18.5: a team's pause does not outlive its authority over what it paused. An issue it
/// paused stays paused while it is reassigned inside the team's subtree; assigned to a team
/// outside it, the pause is released by the assignment, with neither a person nor a team
/// recorded as releasing it.
#[tokio::test]
async fn us_18_5_a_team_s_pause_on_an_issue_ends_when_the_issue_leaves_its_subtree() {
    let Some(w) = world().await else {
        return;
    };
    let design = w
        .create_team("Design", Some(&w.development), "standing")
        .await;
    let board = w.create_team("Board", None, "standing").await;
    let run = w.run("Reorganize", &w.management).await;
    let issue = w
        .ok(
            "issue.create",
            json!({ "title": "Draw the icons", "project_id": w.project,
                "assignee_team_id": w.development }),
        )
        .await;
    let pause = w
        .tool(
            &run,
            "p-issue",
            "hold_place",
            json!({ "issue": issue["id"] }),
        )
        .await
        .unwrap();

    w.ok(
        "issue.assign",
        json!({ "issue": issue["id"], "team_id": design }),
    )
    .await;
    let held = w.ok("hold.list", json!({ "issue": issue["id"] })).await;
    assert_eq!(
        held["items"][0]["id"], pause["id"],
        "still below the team that paused it: {held}"
    );

    w.ok(
        "issue.assign",
        json!({ "issue": issue["id"], "team_id": board }),
    )
    .await;
    let held = w.ok("hold.list", json!({ "issue": issue["id"] })).await;
    assert_eq!(held["items"], json!([]), "{held}");
    released_by_the_change(&w, json!({ "issue": issue["id"] }), &pause).await;
    w.test.drop().await;
}

/// US-18.5: a team's pause on a team below it stays while the paused team, or the team that
/// paused it, moves and the one is still below the other; a move that takes the paused team
/// out from below releases the pause in the same change.
#[tokio::test]
async fn us_18_5_a_team_s_pause_on_a_team_ends_when_a_move_takes_it_from_below() {
    let Some(w) = world().await else {
        return;
    };
    let design = w
        .create_team("Design", Some(&w.management), "standing")
        .await;
    let board = w.create_team("Board", None, "standing").await;
    let run = w.run("Reorganize", &w.management).await;
    let pause = w
        .tool(
            &run,
            "p-team",
            "hold_place",
            json!({ "team_id": w.development }),
        )
        .await
        .unwrap();

    w.ok(
        "team.move",
        json!({ "team_id": w.development, "parent_team_id": design }),
    )
    .await;
    w.ok(
        "team.move",
        json!({ "team_id": w.management, "parent_team_id": board }),
    )
    .await;
    let held = w.ok("hold.list", json!({ "team_id": w.development })).await;
    assert_eq!(
        held["items"][0]["id"], pause["id"],
        "still below the team that paused it: {held}"
    );

    w.ok(
        "team.move",
        json!({ "team_id": w.development, "parent_team_id": board }),
    )
    .await;
    let held = w.ok("hold.list", json!({ "team_id": w.development })).await;
    assert_eq!(held["items"], json!([]), "{held}");
    released_by_the_change(&w, json!({ "team_id": w.development }), &pause).await;
    w.test.drop().await;
}

/// US-18.5: when the team that placed a pause is dismissed or archived, its pauses are released
/// with it. A pause on a team that is archived itself stays until the team that placed it goes.
#[tokio::test]
async fn us_18_5_a_team_s_pauses_end_when_the_team_is_dismissed_or_archived() {
    let Some(w) = world().await else {
        return;
    };
    let hired = w
        .create_team("Hired", Some(&w.management), "on_demand")
        .await;
    let below = w
        .create_team("Hired below", Some(&hired), "on_demand")
        .await;
    let run = w.run("Hire a designer", &hired).await;
    let pause = w
        .tool(&run, "p-hired", "hold_place", json!({ "team_id": below }))
        .await
        .unwrap();
    w.end(&run).await;
    w.ok(
        "issue.update",
        json!({ "issue": run.issue, "status": "done" }),
    )
    .await;
    w.ok("team.dismiss", json!({ "team_id": hired })).await;
    released_by_the_change(&w, json!({ "team_id": below }), &pause).await;

    let platform = w
        .create_team("Platform", Some(&w.management), "standing")
        .await;
    let tooling = w.create_team("Tooling", Some(&platform), "standing").await;
    let run = w.run("Plan the tooling", &platform).await;
    let pause = w
        .tool(
            &run,
            "p-platform",
            "hold_place",
            json!({ "team_id": tooling }),
        )
        .await
        .unwrap();
    w.end(&run).await;
    w.ok(
        "issue.update",
        json!({ "issue": run.issue, "status": "done" }),
    )
    .await;
    w.ok("team.archive", json!({ "team_id": tooling })).await;
    let held = w.ok("hold.list", json!({ "team_id": tooling })).await;
    assert_eq!(held["items"][0]["id"], pause["id"], "{held}");
    w.ok("team.archive", json!({ "team_id": platform })).await;
    released_by_the_change(&w, json!({ "team_id": tooling }), &pause).await;
    w.test.drop().await;
}

/// US-18.5: while a team's pause stands, the reason an issue cannot run names the team that
/// paused it; a person's pause reads as before.
#[tokio::test]
async fn us_18_5_the_reason_an_issue_cannot_run_names_the_team_that_paused_it() {
    let Some(w) = world().await else {
        return;
    };
    let run = w.run("Reorganize", &w.management).await;
    let issue = w
        .ok(
            "issue.create",
            json!({ "title": "Draw the icons", "project_id": w.project,
                "assignee_team_id": w.development }),
        )
        .await;
    let reason = |issue: Value| issue["cannot_run"]["text"].clone();

    let pause = w
        .tool(
            &run,
            "p-issue",
            "hold_place",
            json!({ "issue": issue["id"] }),
        )
        .await
        .unwrap();
    let read = w.ok("issue.get", json!({ "issue": issue["id"] })).await;
    assert_eq!(reason(read), "The issue is paused by the team Management.");
    w.tool(
        &run,
        "r-issue",
        "hold_release",
        json!({ "hold_id": pause["id"] }),
    )
    .await
    .unwrap();

    let pause = w
        .tool(
            &run,
            "p-team",
            "hold_place",
            json!({ "team_id": w.development }),
        )
        .await
        .unwrap();
    let read = w.ok("issue.get", json!({ "issue": issue["id"] })).await;
    assert_eq!(reason(read), "The team is paused by the team Management.");
    w.ok("hold.release", json!({ "hold_id": pause["id"] }))
        .await;

    w.ok("hold.place", json!({ "issue": issue["id"] })).await;
    let read = w.ok("issue.get", json!({ "issue": issue["id"] })).await;
    assert_eq!(reason(read), "The issue is paused.");
    w.test.drop().await;
}

/// US-18.5: the pause's reason names a private pausing team only to a team that sees it with its
/// own sight: the team below it does, and a team beside it reads that a managing team paused it.
#[tokio::test]
async fn us_18_5_a_private_pausing_team_is_named_only_to_a_team_that_sees_it() {
    let Some(w) = world().await else {
        return;
    };
    let secret = id(&w
        .ok(
            "team.create",
            json!({ "project_id": w.project, "name": "Secret", "harness": "codex",
                "lead": { "name": "Lead" }, "origin": "standing", "visibility": "private" }),
        )
        .await);
    let under = w.create_team("Under", Some(&secret), "standing").await;
    let board = w.create_team("Board", None, "standing").await;
    let placer = w.run("Reorganize", &secret).await;
    let below = w.run("Build the page", &under).await;
    let beside = w.run("Draw the page", &board).await;
    let issue = w
        .ok(
            "issue.create",
            json!({ "title": "Icons", "project_id": w.project, "assignee_team_id": under }),
        )
        .await;
    w.tool(
        &placer,
        "p-icons",
        "hold_place",
        json!({ "issue": issue["id"] }),
    )
    .await
    .unwrap();

    for (run, to, reads) in [
        (&below, &board, "The issue is paused by the team Secret."),
        (
            &beside,
            &w.management,
            "The issue is paused by a team that manages it.",
        ),
    ] {
        let (code, message) = refused(
            w.tool(
                run,
                &format!("a-{to}"),
                "issue_assign",
                json!({ "issue": issue["id"], "team_id": to }),
            )
            .await,
        );
        assert_eq!(code, ErrorCode::Forbidden, "{message}");
        assert!(message.contains(reads), "{message}");
    }
    w.test.drop().await;
}

/// US-18.5: a team cannot release another team's pause by moving the paused issue out from
/// below it. The paused issue's own team, assigning it or sending it back to intake, and a team
/// beside it are refused with the pause's reason; the team that placed the pause reassigns it and the change releases the pause, and so
/// does a person's reassignment.
#[tokio::test]
async fn us_18_5_only_the_pausing_team_or_a_person_moves_a_paused_issue_out_from_below() {
    let Some(w) = world().await else {
        return;
    };
    let design = w
        .create_team("Design", Some(&w.management), "standing")
        .await;
    let board = w.create_team("Board", None, "standing").await;
    let manager = w.run("Reorganize", &w.management).await;
    let child = w.run("Build the page", &w.development).await;
    let sibling = w.run("Draw the page", &design).await;
    let paused = |title: &'static str| {
        let w = &w;
        let manager = &manager;
        async move {
            let issue = w
                .ok(
                    "issue.create",
                    json!({ "title": title, "project_id": w.project,
                        "assignee_team_id": w.development }),
                )
                .await;
            let pause = w
                .tool(
                    manager,
                    &format!("p-{title}"),
                    "hold_place",
                    json!({ "issue": issue["id"] }),
                )
                .await
                .unwrap();
            (issue, pause)
        }
    };
    let (issue, pause) = paused("Icons").await;

    for (run, to) in [(&child, &w.management), (&sibling, &board)] {
        let (code, message) = refused(
            w.tool(
                run,
                &format!("a-{to}"),
                "issue_assign",
                json!({ "issue": issue["id"], "team_id": to }),
            )
            .await,
        );
        assert_eq!(code, ErrorCode::Forbidden, "{message}");
        assert!(
            message.contains("The issue is paused by the team Management."),
            "{message}"
        );
    }
    w.ok(
        "project_intake.set",
        json!({ "project_id": w.project, "intake_team_id": board, "rules": [] }),
    )
    .await;
    let (code, message) = refused(
        w.tool(
            &child,
            "send-back",
            "issue_send_back",
            json!({ "issue": issue["id"], "comment": "Not ours" }),
        )
        .await,
    );
    assert_eq!(code, ErrorCode::Forbidden, "{message}");
    assert!(
        message.contains("The issue is paused by the team Management."),
        "{message}"
    );
    let held = w.ok("hold.list", json!({ "issue": issue["id"] })).await;
    assert_eq!(held["items"][0]["id"], pause["id"], "{held}");

    w.tool(
        &manager,
        "a-placer",
        "issue_assign",
        json!({ "issue": issue["id"], "team_id": board }),
    )
    .await
    .unwrap();
    released_by_the_change(&w, json!({ "issue": issue["id"] }), &pause).await;

    let (issue, pause) = paused("Fonts").await;
    w.ok(
        "issue.assign",
        json!({ "issue": issue["id"], "team_id": board }),
    )
    .await;
    released_by_the_change(&w, json!({ "issue": issue["id"] }), &pause).await;
    w.test.drop().await;
}

/// The pause on scope, released by a change rather than by a person or a team.
async fn released_by_the_change(w: &World, scope: Value, pause: &Value) {
    let mut filter = scope;
    filter["include_released"] = json!(true);
    let listed = w.ok("hold.list", filter).await;
    let hold = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|hold| hold["id"] == pause["id"])
        .unwrap_or_else(|| panic!("{listed}"));
    assert!(hold["released_at"].is_string(), "{hold}");
    assert!(hold["released_by_member_id"].is_null(), "{hold}");
    assert!(hold["released_by_team_id"].is_null(), "{hold}");
}

#[tokio::test]
async fn us_17_4_work_inside_the_issue_runs_without_asking_and_gates_follow_policy_rows() {
    let Some(w) = world().await else {
        return;
    };
    let gates = w.ok("gate_policy.list", json!({})).await;
    assert!(gates["items"].as_array().unwrap().is_empty());
    let defaults = gates["defaults"].as_array().unwrap();
    assert_eq!(defaults.len(), 10);
    assert!(defaults.iter().all(|gate| gate["mode"] == "on"));

    let run = w.run("Plan the release", &w.management).await;
    let sub = w
        .tool(
            &run,
            "i-1",
            "issue_create",
            json!({ "title": "Write the notes",
            "assignee_team_id": w.development }),
        )
        .await
        .unwrap();
    assert!(sub["id"].as_str().unwrap().starts_with("iss_"), "{sub}");
    let note = w
        .tool(
            &run,
            "c-1",
            "comment_add",
            json!({ "issue": run.issue, "body": "Planned" }),
        )
        .await
        .unwrap();
    assert!(note.to_string().contains("Planned"), "{note}");
    assert_ne!(note["status"], "approval_required");
    let timer = w
        .tool(&run, "w-1", "wait_timer", json!({ "after_seconds": 600 }))
        .await
        .unwrap();
    assert_eq!(timer["kind"], "timer");
    assert!(w.approvals(&run.issue).await.is_empty());

    let colleague = w.member("colleague", Role::Member).await;
    let (code, _) = refused(
        w.call(
            &colleague,
            "gate_policy.set",
            json!({ "scope": "organization",
            "gate": "hire", "mode": "off" }),
        )
        .await,
    );
    assert_eq!(
        code,
        ErrorCode::Forbidden,
        "only owners and admins set gates"
    );
    w.ok(
        "gate_policy.set",
        json!({ "scope": "organization", "gate": "hire", "mode": "off" }),
    )
    .await;
    w.ok(
        "gate_policy.set",
        json!({ "scope": "team", "scope_id": w.management,
        "gate": "hire", "mode": "on" }),
    )
    .await;
    let hire = |name: &str| {
        json!({ "project_id": w.project, "name": name, "harness": "codex",
            "lead": { "name": "L" } })
    };
    let stored = w
        .tool(&run, "h-1", "team_create", hire("First"))
        .await
        .unwrap();
    assert_eq!(
        stored["status"], "approval_required",
        "the team's own setting wins"
    );
    w.ok(
        "gate_policy.set",
        json!({ "scope": "team", "scope_id": w.management,
        "gate": "hire", "mode": "off" }),
    )
    .await;
    w.ok(
        "gate_policy.set",
        json!({ "scope": "project", "scope_id": w.project,
        "gate": "hire", "mode": "on" }),
    )
    .await;
    let hired = w
        .tool(&run, "h-2", "team_create", hire("Second"))
        .await
        .unwrap();
    assert_eq!(
        hired["name"], "Second",
        "the team's setting wins over its project's"
    );
    let listed = w.ok("gate_policy.list", json!({})).await;
    assert_eq!(listed["items"].as_array().unwrap().len(), 3);

    let person = w.ok("team.create", hire("By a person")).await;
    assert_eq!(person["name"], "By a person", "a person is never gated");
    w.test.drop().await;
}

/// TMW-172: an approval that fails to expire is skipped and stays pending; the other approvals
/// expire, the teams are dispatched, and the approval expires once it can.
#[tokio::test]
async fn an_approval_that_fails_to_expire_does_not_keep_the_others_pending() {
    let Some(w) = world().await else {
        return;
    };
    let mut issues = Vec::new();
    let mut tenant = w
        .test
        .database()
        .begin_tenant(w.org.id.uuid())
        .await
        .unwrap();
    for title in ["Delete the old branch", "Delete the new branch"] {
        let issue: IssueId = w
            .ok(
                "issue.create",
                json!({ "title": title, "project_id": w.project }),
            )
            .await["id"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        let approval = gremlet_core::id::ApprovalId::new();
        let team: gremlet_core::id::TeamId = w.management.parse().unwrap();
        let arguments = json!({ "command": title });
        tenant
            .insert_approval(&gremlet_db::NewApproval {
                id: approval.uuid(),
                issue_id: issue.uuid(),
                run_id: None,
                requested_by_team_id: team.uuid(),
                requested_by_agent_id: None,
                requested_by_agent: "lead",
                gate: Some("harness_permission"),
                operation: "Bash",
                arguments: &arguments,
                arguments_hash: &"0".repeat(64),
                definition_hash: &"0".repeat(64),
                summary: title,
                expires_at: time::OffsetDateTime::now_utc() - time::Duration::seconds(1),
                base: None,
                approver_member_id: None,
            })
            .await
            .unwrap();
        issues.push((issue, approval));
    }
    tenant.commit().await.unwrap();
    let [(broken, approval), (fine, _)] = issues[..] else {
        unreachable!()
    };
    w.platform().fail_item(Step::Approvals, approval.uuid());
    let queued = w
        .ok(
            "issue.create",
            json!({ "title": "Ship it", "project_id": w.project,
                "assignee_team_id": w.development }),
        )
        .await;
    w.orchestrate().await;
    assert_eq!(w.approvals(&fine).await[0]["state"], "expired");
    assert_eq!(w.approvals(&broken).await[0]["state"], "pending");
    let queued: IssueId = queued["id"].as_str().unwrap().parse().unwrap();
    assert_eq!(w.runs(&queued).await.len(), 1, "dispatch ran");

    w.platform().heal_item(Step::Approvals, approval.uuid());
    w.orchestrate().await;
    assert_eq!(w.approvals(&broken).await[0]["state"], "expired");
    w.test.drop().await;
}
