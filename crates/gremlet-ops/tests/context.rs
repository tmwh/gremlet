//! Context rules, the compiler, and the effective-context view through the operation registry
//! (story US-11; architecture section 20). Tests 1, 2, 3, and 6 of US-11 are covered here on
//! the platform side, and test 5 for versions and rollback; repository rules and proposals
//! arrive with a later compiler package.

use gremlet_core::ErrorCode;
use gremlet_core::id::RunId;
use gremlet_core::model::{Role, Via};
use gremlet_core::principal::Principal;
use gremlet_ops::Registry;
use gremlet_ops::context::{compile_run, context_for_attempt, recorded_context};
use gremlet_ops::testing::{TestOrganization, TestPlatform};
use serde_json::{Value, json};
use uuid::Uuid;

async fn call(
    test: &TestPlatform,
    who: &Principal,
    name: &str,
    input: Value,
) -> gremlet_core::Result<Value> {
    test.platform.call(who.clone(), Via::Api, name, input).await
}

async fn ok(test: &TestPlatform, who: &Principal, name: &str, input: Value) -> Value {
    call(test, who, name, input)
        .await
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

async fn refused(test: &TestPlatform, who: &Principal, name: &str, input: Value, code: ErrorCode) {
    let error = call(test, who, name, input).await.expect_err(name);
    assert_eq!(error.code, code, "{name}: {error}");
}

fn lead(name: &str) -> Value {
    json!({ "name": name, "role_description": "Leads.", "model": "claude-sonnet-5-5", "effort": "medium" })
}

struct Company {
    org: TestOrganization,
    project: Value,
    dev: Value,
    management: Value,
}

/// A project with a development team (engineering; a lead and a reviewer) and a management
/// team (management; a lead alone).
async fn company(test: &TestPlatform) -> Company {
    let org = test.organization("acme", "ACM").await;
    let owner = &org.principal;
    let project = ok(
        test,
        owner,
        "project.create",
        json!({ "name": "Gremlet", "key": "GRM" }),
    )
    .await;
    let dev = ok(
        test,
        owner,
        "team.create",
        json!({ "project_id": project["id"], "name": "Development",
        "harness": "codex", "disciplines": ["engineering"], "instructions": "Ship small changes.",
        "lead": lead("Dev Lead") }),
    )
    .await;
    ok(
        test,
        owner,
        "agent.add",
        json!({ "team_id": dev["id"], "name": "Reviewer", "handle": "reviewer",
        "role_description": "Reviews.", "model": "claude-sonnet-5-5", "effort": "medium" }),
    )
    .await;
    let management = ok(
        test,
        owner,
        "team.create",
        json!({ "project_id": project["id"],
        "name": "Management", "harness": "codex", "disciplines": ["management"],
        "lead": lead("Boss") }),
    )
    .await;
    Company {
        org,
        project,
        dev,
        management,
    }
}

fn agent<'a>(effective: &'a Value, handle: &str) -> &'a Value {
    effective["agents"]
        .as_array()
        .and_then(|agents| agents.iter().find(|a| a["handle"] == handle))
        .unwrap_or_else(|| panic!("agent {handle} in {effective}"))
}

fn applied<'a>(agent: &'a Value, key: &str) -> Option<&'a Value> {
    agent["applied"]
        .as_array()?
        .iter()
        .find(|a| a["rule"]["key"] == key)
}

fn excluded<'a>(agent: &'a Value, key: &str, owner: &str) -> Option<&'a Value> {
    agent["excluded"]
        .as_array()?
        .iter()
        .find(|e| e["rule"]["key"] == key && e["rule"]["owner"] == owner)
}

/// A run of `team` on a new issue with `labels`, stored directly as the orchestrator would.
async fn run_of(
    test: &TestPlatform,
    org: &TestOrganization,
    team: &Value,
    labels: Value,
) -> (RunId, Uuid) {
    let issue = ok(
        test,
        &org.principal,
        "issue.create",
        json!({ "title": "Work", "project_id": team["project_id"], "labels": labels }),
    )
    .await;
    let issue_id: gremlet_core::id::IssueId =
        serde_json::from_value(issue["id"].clone()).expect("id");
    let team_id: gremlet_core::id::TeamId = serde_json::from_value(team["id"].clone()).expect("id");
    let member_id = org.principal.member_id();
    let run = RunId::new();
    let mut tenant = test
        .database()
        .begin_tenant(org.id.uuid())
        .await
        .expect("tenant");
    tenant
        .insert_run(
            run.uuid(),
            issue_id.uuid(),
            team_id.uuid(),
            member_id.uuid(),
        )
        .await
        .expect("a run is stored");
    tenant.commit().await.expect("commit");
    (run, issue_id.uuid())
}

/// US-11 test 1: a rule addressed to the engineering discipline reaches the development team's
/// lead and subagents and not the management team; a rule addressed to a label loads only on
/// issues with that label.
#[tokio::test]
async fn us_11_1_rules_reach_the_disciplines_and_labels_they_address() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let c = company(&test).await;
    let owner = &c.org.principal;
    ok(
        &test,
        owner,
        "rule.upsert",
        json!({ "owner_type": "organization", "key": "rust-style",
        "description": "How Rust errors are typed", "selector": { "disciplines": ["engineering"] },
        "load_mode": "always", "body": "Errors are thiserror enums." }),
    )
    .await;
    ok(
        &test,
        owner,
        "rule.upsert",
        json!({ "owner_type": "project", "project_id": c.project["id"],
        "key": "bug-triage", "description": "How to triage a bug",
        "selector": { "labels": ["bug"] }, "load_mode": "trigger", "body": "Reproduce it first." }),
    )
    .await;

    let dev = ok(
        &test,
        owner,
        "context.effective",
        json!({ "team_id": c.dev["id"] }),
    )
    .await;
    for handle in ["lead", "reviewer"] {
        let agent = agent(&dev, handle);
        assert!(applied(agent, "rust-style").is_some(), "{handle}: {agent}");
        assert_eq!(
            excluded(agent, "bug-triage", "project").expect("not applied")["reason"],
            "label"
        );
        assert!(
            agent["always_text"]
                .as_str()
                .expect("text")
                .contains("Errors are thiserror enums.")
        );
    }
    let management = ok(
        &test,
        owner,
        "context.effective",
        json!({ "team_id": c.management["id"] }),
    )
    .await;
    let boss = agent(&management, "lead");
    let reason = excluded(boss, "rust-style", "organization").expect("not applied");
    assert_eq!(reason["reason"], "discipline");
    assert_eq!(reason["agent_disciplines"], json!(["management"]));
    assert!(
        !boss["always_text"]
            .as_str()
            .expect("text")
            .contains("thiserror")
    );

    let labelled = ok(
        &test,
        owner,
        "context.effective",
        json!({ "team_id": c.dev["id"], "labels": "Bug" }),
    )
    .await;
    let triage = applied(agent(&labelled, "lead"), "bug-triage").expect("the label matches");
    assert_eq!(triage["delivered_as"], "trigger");

    let (bug_run, _) = run_of(&test, &c.org, &c.dev, json!(["bug"])).await;
    let (plain_run, _) = run_of(&test, &c.org, &c.management, json!([])).await;
    let mut tenant = test
        .database()
        .begin_tenant(c.org.id.uuid())
        .await
        .expect("tenant");
    let bug = compile_run(&mut tenant, bug_run).await.expect("compiled");
    let plain = compile_run(&mut tenant, plain_run).await.expect("compiled");
    tenant.commit().await.expect("commit");
    assert_eq!(bug.bundle.agents.len(), 2, "the lead and the reviewer");
    for agent in &bug.bundle.agents {
        assert!(
            agent.always_text.contains("Errors are thiserror enums."),
            "{}",
            agent.handle
        );
        assert!(
            agent
                .triggers
                .iter()
                .any(|t| t.key == "bug-triage" && t.now)
        );
        assert!(agent.items.iter().any(|i| i.body == "Reproduce it first."));
    }
    let boss = &plain.bundle.agents[0];
    assert!(!boss.always_text.contains("thiserror") && boss.triggers.is_empty());
    test.drop().await;
}

/// US-11 test 2: a team rule replaces a project rule of the same name within its scope;
/// switching a broader rule off is shown in the effective context with the reason.
#[tokio::test]
async fn us_11_2_a_narrower_rule_replaces_or_switches_off_a_broader_one() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let c = company(&test).await;
    let owner = &c.org.principal;
    ok(
        &test,
        owner,
        "rule.upsert",
        json!({ "owner_type": "project", "project_id": c.project["id"],
        "key": "review-style", "description": "How reviews are written", "load_mode": "always",
        "body": "Project reviews are long." }),
    )
    .await;
    ok(
        &test,
        owner,
        "rule.upsert",
        json!({ "owner_type": "team", "team_id": c.dev["id"],
        "key": "review-style", "description": "How this team reviews", "load_mode": "always",
        "body": "Team reviews are short." }),
    )
    .await;
    ok(
        &test,
        owner,
        "rule.upsert",
        json!({ "owner_type": "organization", "key": "tone",
        "description": "The tone of comments", "load_mode": "always", "body": "Be formal." }),
    )
    .await;
    ok(
        &test,
        owner,
        "rule.upsert",
        json!({ "owner_type": "team", "team_id": c.dev["id"],
        "key": "tone", "description": "No formal tone here", "load_mode": "always",
        "enabled": false }),
    )
    .await;

    let dev = ok(
        &test,
        owner,
        "context.effective",
        json!({ "team_id": c.dev["id"], "agent": "lead" }),
    )
    .await;
    let lead = agent(&dev, "lead");
    let style = applied(lead, "review-style").expect("the team's rule applies");
    assert_eq!(style["rule"]["owner"], "team");
    assert_eq!(style["replaces"], "project");
    let replaced = excluded(lead, "review-style", "project").expect("the project's rule");
    assert_eq!(
        (&replaced["reason"], &replaced["by"]),
        (&json!("replaced"), &json!("team"))
    );
    let off = excluded(lead, "tone", "organization").expect("the organization's rule");
    assert_eq!(
        (&off["reason"], &off["by"]),
        (&json!("switched_off"), &json!("team"))
    );
    assert_eq!(
        excluded(lead, "tone", "team").expect("the switch")["reason"],
        "disabled"
    );
    let text = lead["always_text"].as_str().expect("text");
    assert!(text.contains("Team reviews are short.") && !text.contains("Project reviews"));
    assert!(!text.contains("Be formal."));

    let management = ok(
        &test,
        owner,
        "context.effective",
        json!({ "team_id": c.management["id"] }),
    )
    .await;
    let boss = agent(&management, "lead");
    assert_eq!(
        applied(boss, "review-style").expect("outside the team's scope")["rule"]["owner"],
        "project"
    );
    assert!(applied(boss, "tone").is_some());
    test.drop().await;
}

/// US-11 test 5, versions and rollback (proposals arrive with the second compiler package):
/// every change is a new version, an earlier version stays readable, and one rule rolls back.
#[tokio::test]
async fn us_11_5_every_rule_has_versions_and_one_rolls_back() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let c = company(&test).await;
    let owner = &c.org.principal;
    let write = |body: &str| {
        json!({ "owner_type": "team", "team_id": c.dev["id"], "key": "testing",
        "description": "How to test", "load_mode": "always", "body": body })
    };
    let first = ok(&test, owner, "rule.upsert", write("Write unit tests.")).await;
    let id = first["id"].clone();
    assert_eq!(first["current_version"], 1);
    let second = ok(
        &test,
        owner,
        "rule.upsert",
        write("Write integration tests."),
    )
    .await;
    assert_eq!(
        (&second["id"], &second["current_version"]),
        (&id, &json!(2))
    );
    let same = ok(
        &test,
        owner,
        "rule.upsert",
        write("Write integration tests."),
    )
    .await;
    assert_eq!(
        same["current_version"], 2,
        "the same content adds no version"
    );
    let old = ok(
        &test,
        owner,
        "rule.get",
        json!({ "rule_id": id, "version": 1 }),
    )
    .await;
    assert_eq!(old["version"]["body"], "Write unit tests.");
    refused(
        &test,
        owner,
        "rule.get",
        json!({ "rule_id": id, "version": 9 }),
        ErrorCode::NotFound,
    )
    .await;

    let rolled = ok(
        &test,
        owner,
        "rule.rollback",
        json!({ "rule_id": id, "version": 1 }),
    )
    .await;
    assert_eq!(rolled["current_version"], 3);
    assert_eq!(rolled["version"]["body"], "Write unit tests.");
    assert_eq!(rolled["version"]["restored_from_version"], 1);
    let current = ok(&test, owner, "rule.get", json!({ "rule_id": id })).await;
    assert_eq!(current["version"]["version"], 3);
    let effective = ok(
        &test,
        owner,
        "context.effective",
        json!({ "team_id": c.dev["id"] }),
    )
    .await;
    let testing = applied(agent(&effective, "lead"), "testing").expect("applies");
    assert_eq!(testing["rule"]["version"], 3);

    let archived = ok(&test, owner, "rule.archive", json!({ "rule_id": id })).await;
    assert!(archived["archived_at"].is_string());
    let effective = ok(
        &test,
        owner,
        "context.effective",
        json!({ "team_id": c.dev["id"] }),
    )
    .await;
    let lead = agent(&effective, "lead");
    assert!(applied(lead, "testing").is_none() && excluded(lead, "testing", "team").is_none());
    let listed = ok(&test, owner, "rule.list", json!({ "team_id": c.dev["id"] })).await;
    assert_eq!(listed["items"].as_array().map(Vec::len), Some(0));
    let back = ok(&test, owner, "rule.upsert", write("Write unit tests.")).await;
    assert_eq!((&back["id"], &back["current_version"]), (&id, &json!(4)));
    assert!(back["archived_at"].is_null());
    test.drop().await;
}

/// US-11 test 6, the platform's half (delivery per harness arrives with the second compiler
/// package): the effective context of any team and subagent lists every rule that applies with
/// its owner, source, version, selector, and load mode, and every rule that does not with the
/// reason; the same view is a toolset operation.
#[tokio::test]
async fn us_11_6_the_effective_context_explains_every_rule_and_is_a_toolset_operation() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let c = company(&test).await;
    let owner = &c.org.principal;
    let rule = ok(
        &test,
        owner,
        "rule.upsert",
        json!({ "owner_type": "organization", "key": "reviews",
        "description": "How reviews are done", "selector": { "roles": ["reviewer"] },
        "load_mode": "index", "body": "Check the tests first." }),
    )
    .await;

    let effective = ok(
        &test,
        owner,
        "context.effective",
        json!({ "team_id": c.dev["id"], "agent": "reviewer" }),
    )
    .await;
    assert_eq!(effective["agents"].as_array().map(Vec::len), Some(1));
    let reviewer = agent(&effective, "reviewer");
    let reviews = applied(reviewer, "reviews").expect("addressed to the reviewer");
    assert_eq!(reviews["rule"]["rule_id"], rule["id"]);
    assert_eq!(reviews["rule"]["owner"], "organization");
    assert_eq!(reviews["rule"]["source"], "platform");
    assert_eq!(reviews["rule"]["version"], 1);
    assert_eq!(
        reviews["rule"]["selector"],
        json!({ "roles": ["reviewer"] })
    );
    assert_eq!(reviews["rule"]["load_mode"], "index");
    assert_eq!(reviews["delivered_as"], "index");
    let roster = applied(reviewer, "team.instructions").expect("the team's instructions");
    assert_eq!(roster["rule"]["source"], "roster");
    assert!(roster["rule"]["rule_id"].is_null());
    assert_eq!(reviewer["always_limit_bytes"], 16 * 1024);
    assert!(
        effective["bundle_hash"]
            .as_str()
            .is_some_and(|hash| hash.len() == 64)
    );

    let everyone = ok(
        &test,
        owner,
        "context.effective",
        json!({ "team_id": c.dev["id"] }),
    )
    .await;
    assert_eq!(
        excluded(agent(&everyone, "lead"), "reviews", "organization").expect("not the lead")["reason"],
        "role"
    );
    refused(
        &test,
        owner,
        "context.effective",
        json!({ "team_id": c.dev["id"], "agent": "nobody" }),
        ErrorCode::NotFound,
    )
    .await;
    refused(
        &test,
        owner,
        "context.effective",
        json!({}),
        ErrorCode::InvalidInput,
    )
    .await;

    let registry = Registry::standard();
    let def = registry
        .definitions()
        .find(|def| def.name == "context.effective")
        .expect("registered");
    assert!(
        def.exposure.mcp_injected,
        "the view is in the injected toolset"
    );
    for name in ["rule.upsert", "rule.archive", "rule.rollback"] {
        let def = registry
            .definitions()
            .find(|def| def.name == name)
            .expect("registered");
        assert!(
            def.exposure.mcp_injected,
            "{name}: a team's call is a proposal under the context_change gate (D49)"
        );
    }
    test.drop().await;
}

/// The run assignment's call: a run's bundle is stored once by its hash, named on the attempt,
/// and read back unchanged; unchanged inputs compile to the same hash.
#[tokio::test]
async fn a_runs_bundle_is_recorded_on_its_attempt_by_hash() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let c = company(&test).await;
    test.account_fixtures(&c.org).await;
    let owner = &c.org.principal;
    ok(
        &test,
        owner,
        "rule.upsert",
        json!({ "owner_type": "organization", "key": "greeting",
        "description": "How to greet", "load_mode": "always", "body": "Say hello." }),
    )
    .await;
    let (run, issue) = run_of(&test, &c.org, &c.dev, json!([])).await;
    let team: gremlet_core::id::TeamId = serde_json::from_value(c.dev["id"].clone()).expect("id");
    let worker: gremlet_core::id::WorkerId =
        "wkr_019ad6a0c3e47b2a9f1d5e8c4b7a6d30".parse().expect("id");

    let mut tenant = test
        .database()
        .begin_tenant(c.org.id.uuid())
        .await
        .expect("tenant");
    let session = tenant
        .session_for(issue, team.uuid(), "codex")
        .await
        .expect("session");
    tenant
        .insert_attempt(run.uuid(), 1, worker.uuid(), session.id, "ws-1")
        .await
        .expect("attempt");
    let recorded = context_for_attempt(&mut tenant, run, 1)
        .await
        .expect("compiled");
    let again = compile_run(&mut tenant, run).await.expect("compiled");
    assert_eq!(
        again, recorded,
        "the same inputs give the same bundle and hash"
    );
    assert_eq!(
        recorded_context(&mut tenant, run, 1).await.expect("read"),
        Some(recorded.clone())
    );
    let missing = context_for_attempt(&mut tenant, run, 2)
        .await
        .expect_err("no attempt 2");
    assert_eq!(missing.code, ErrorCode::NotFound);
    tenant.commit().await.expect("commit");

    ok(
        &test,
        owner,
        "rule.upsert",
        json!({ "owner_type": "organization", "key": "greeting",
        "description": "How to greet", "load_mode": "always", "body": "Say hi." }),
    )
    .await;
    let mut tenant = test
        .database()
        .begin_tenant(c.org.id.uuid())
        .await
        .expect("tenant");
    let changed = compile_run(&mut tenant, run).await.expect("compiled");
    assert_ne!(changed.hash, recorded.hash);
    assert_eq!(
        recorded_context(&mut tenant, run, 1)
            .await
            .expect("read")
            .map(|c| c.hash),
        Some(recorded.hash),
        "the attempt keeps the bundle it started with"
    );
    let manifest = &changed.bundle.agents[0].manifest;
    let greeting = manifest
        .iter()
        .find(|m| m.key == "greeting")
        .expect("attributed");
    assert_eq!(greeting.version, 2);
    tenant.commit().await.expect("commit");
    test.drop().await;
}

/// Reading follows what a member can see and editing follows the rule's owner (CTX-2): a
/// member writes their own rules and those of the teams they are responsible for, and nobody
/// else reads or changes a member's own rules.
#[tokio::test]
async fn members_read_and_change_only_the_rules_they_may() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let c = company(&test).await;
    let owner = &c.org.principal;
    let system = test.database().system();
    let (user, member) = (Uuid::now_v7(), Uuid::now_v7());
    system
        .create_user(user, "mia@acme.example", "Mia", None)
        .await
        .expect("user");
    system
        .add_member(member, c.org.id.uuid(), user, Role::Member.as_str())
        .await
        .expect("member");
    let mia = Principal::Member {
        org_id: c.org.id,
        member_id: gremlet_core::id::MemberId::from_uuid(member),
        user_id: gremlet_core::id::UserId::from_uuid(user),
        role: Role::Member,
    };
    let mia_id = gremlet_core::id::MemberId::from_uuid(member).to_string();

    let org_rule = ok(
        &test,
        owner,
        "rule.upsert",
        json!({ "owner_type": "organization", "key": "org-rule",
        "description": "An organization rule", "load_mode": "always", "body": "For everyone." }),
    )
    .await;
    let forbidden = [
        json!({ "owner_type": "organization", "key": "mine", "description": "No", "load_mode": "always", "body": "No." }),
        json!({ "owner_type": "team", "team_id": c.dev["id"], "key": "mine", "description": "No", "load_mode": "always", "body": "No." }),
        json!({ "owner_type": "project", "project_id": c.project["id"], "key": "mine", "description": "No", "load_mode": "always", "body": "No." }),
    ];
    for input in forbidden {
        refused(&test, &mia, "rule.upsert", input, ErrorCode::Forbidden).await;
    }
    refused(
        &test,
        &mia,
        "rule.archive",
        json!({ "rule_id": org_rule["id"] }),
        ErrorCode::Forbidden,
    )
    .await;
    refused(
        &test,
        &mia,
        "rule.rollback",
        json!({ "rule_id": org_rule["id"], "version": 1 }),
        ErrorCode::Forbidden,
    )
    .await;
    assert_eq!(
        ok(
            &test,
            &mia,
            "rule.get",
            json!({ "rule_id": org_rule["id"] })
        )
        .await["key"],
        "org-rule"
    );

    let hers = ok(
        &test,
        owner,
        "team.create",
        json!({ "project_id": c.project["id"], "name": "Mia's Team",
        "harness": "codex", "disciplines": ["writing"], "responsible_member_id": mia_id,
        "lead": lead("Scribe") }),
    )
    .await;
    ok(
        &test,
        &mia,
        "rule.upsert",
        json!({ "owner_type": "team", "team_id": hers["id"], "key": "voice",
        "description": "The team's voice", "load_mode": "always", "body": "Plain words." }),
    )
    .await;
    let own = ok(&test, &mia, "rule.upsert", json!({ "owner_type": "member", "key": "my-habit",
        "description": "How Mia likes reports", "load_mode": "always", "body": "mia-private-marker" })).await;
    assert_eq!(own["member_id"], json!(mia_id));
    refused(
        &test,
        owner,
        "rule.get",
        json!({ "rule_id": own["id"] }),
        ErrorCode::NotFound,
    )
    .await;
    refused(
        &test,
        owner,
        "rule.archive",
        json!({ "rule_id": own["id"] }),
        ErrorCode::NotFound,
    )
    .await;
    refused(
        &test,
        owner,
        "rule.upsert",
        json!({ "owner_type": "member", "member_id": mia_id, "key": "my-habit",
        "description": "Overwrite", "load_mode": "always", "body": "No." }),
        ErrorCode::Forbidden,
    )
    .await;
    let listed = ok(&test, owner, "rule.list", json!({ "owner_type": "member" })).await;
    assert_eq!(listed["items"].as_array().map(Vec::len), Some(0));
    let mine = ok(&test, &mia, "rule.list", json!({ "owner_type": "member" })).await;
    assert_eq!(mine["items"][0]["id"], own["id"]);

    let effective = ok(
        &test,
        owner,
        "context.effective",
        json!({ "team_id": hers["id"] }),
    )
    .await;
    let scribe = agent(&effective, "lead");
    assert_eq!(
        applied(scribe, "my-habit").expect("Mia is responsible")["rule"]["owner"],
        "member"
    );
    assert!(
        scribe["always_text"].is_null(),
        "only Mia reads her own rule's text"
    );
    assert!(!effective.to_string().contains("mia-private-marker"));
    let hers_view = ok(
        &test,
        &mia,
        "context.effective",
        json!({ "team_id": hers["id"] }),
    )
    .await;
    assert!(
        agent(&hers_view, "lead")["always_text"]
            .as_str()
            .expect("text")
            .contains("mia-private-marker")
    );

    let private = ok(
        &test,
        owner,
        "project.create",
        json!({ "name": "Closed", "key": "SHUT", "visibility": "private" }),
    )
    .await;
    let secret = ok(&test, owner, "rule.upsert", json!({ "owner_type": "project", "project_id": private["id"],
        "key": "hidden", "description": "A private project's rule", "load_mode": "always", "body": "Hidden." })).await;
    refused(
        &test,
        &mia,
        "rule.get",
        json!({ "rule_id": secret["id"] }),
        ErrorCode::NotFound,
    )
    .await;
    refused(
        &test,
        &mia,
        "rule.upsert",
        json!({ "owner_type": "project", "project_id": private["id"], "key": "x",
        "description": "No", "load_mode": "always", "body": "No." }),
        ErrorCode::NotFound,
    )
    .await;
    let visible = ok(&test, &mia, "rule.list", json!({ "owner_type": "project" })).await;
    assert!(!visible.to_string().contains("Hidden."));
    assert!(
        ok(
            &test,
            owner,
            "rule.list",
            json!({ "owner_type": "project" })
        )
        .await
        .to_string()
        .contains("Hidden.")
    );
    test.drop().await;
}

/// A rule is checked when it is written: its key, its one-line description, its selector
/// against its load mode, and its body's size.
#[tokio::test]
async fn a_rule_that_could_not_be_compiled_is_refused_when_written() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let c = company(&test).await;
    let owner = &c.org.principal;
    let base = json!({ "owner_type": "organization", "key": "ok", "description": "Fine",
        "load_mode": "always", "body": "Fine." });
    let with = |patch: Value| {
        let mut input = base.clone();
        input
            .as_object_mut()
            .expect("object")
            .extend(patch.as_object().expect("object").clone());
        input
    };
    for patch in [
        json!({ "key": "Not A Key" }),
        json!({ "description": "two\nlines" }),
        json!({ "description": "d".repeat(201) }),
        json!({ "selector": { "paths": ["src/**"] } }),
        json!({ "selector": { "roles": [] } }),
        json!({ "load_mode": "trigger" }),
        json!({ "body": "" }),
        json!({ "body": "b".repeat(32 * 1024 + 1) }),
        json!({ "owner_type": "team" }),
    ] {
        refused(
            &test,
            owner,
            "rule.upsert",
            with(patch),
            ErrorCode::InvalidInput,
        )
        .await;
    }
    let colour = call(
        &test,
        owner,
        "rule.upsert",
        with(json!({ "selector": { "colour": ["red"] } })),
    )
    .await;
    assert_eq!(
        colour.expect_err("an unknown dimension").code,
        ErrorCode::InvalidInput
    );
    ok(
        &test,
        owner,
        "rule.upsert",
        with(json!({ "load_mode": "trigger", "selector": { "paths": ["src/**"] } })),
    )
    .await;
    test.drop().await;
}

/// US-09.2: a team with no repository access gets no checkout and reads none of the project's
/// repository on its own, whatever the instruction addressee says; a team with write access is
/// given the checkout and the repository's own instruction files.
#[tokio::test]
async fn us_09_2_a_team_with_no_repository_access_gets_no_checkout() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let company = company(&test).await;
    let owner = &company.org.principal;
    let effective = |team: &Value| json!({ "team_id": team["id"] });
    ok(
        &test,
        owner,
        "project_repository.add",
        json!({ "project_id": company.project["id"], "provider": "git",
            "remote_url": "https://git.example.com/gremlet.git" }),
    )
    .await;
    ok(
        &test,
        owner,
        "team.update",
        json!({ "team_id": company.dev["id"], "repo_access": "none" }),
    )
    .await;
    let dev = ok(&test, owner, "context.effective", effective(&company.dev)).await;
    let notice = dev["without_checkout"]
        .as_str()
        .unwrap_or_else(|| panic!("a team with no access works without a checkout: {dev}"));
    assert!(notice.contains("no repository access"), "{notice}");
    assert!(
        applied(agent(&dev, "lead"), "native-instructions").is_none(),
        "a team that reads none of the repository is given none of its files: {dev}"
    );

    ok(
        &test,
        owner,
        "team.update",
        json!({ "team_id": company.dev["id"], "repo_access": "write" }),
    )
    .await;
    let dev = ok(&test, owner, "context.effective", effective(&company.dev)).await;
    assert!(dev["without_checkout"].is_null(), "{dev}");
    assert!(
        applied(agent(&dev, "lead"), "native-instructions").is_some(),
        "a team with write access is given the checkout and its files: {dev}"
    );
    test.drop().await;
}

/// US-11.3, platform side: the repository's own instruction files are one project rule addressed
/// to engineering by default. The development team gets them and a checkout; the management
/// team, outside the addressee, works without a checkout, and the view says so. A team without
/// discipline tags counts as inside the default; an addressee the project sets is strict; `off`
/// leaves every team its checkout with the files hidden.
#[tokio::test]
async fn us_11_3_native_instruction_files_reach_only_their_addressee() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let company = company(&test).await;
    let owner = &company.org.principal;
    let effective = |team: &Value| json!({ "team_id": team["id"] });
    let view = ok(&test, owner, "context.effective", effective(&company.dev)).await;
    assert!(
        applied(agent(&view, "lead"), "native-instructions").is_none(),
        "a project without a repository has no native instruction files"
    );
    ok(
        &test,
        owner,
        "project_repository.add",
        json!({ "project_id": company.project["id"], "provider": "git",
            "remote_url": "https://git.example.com/gremlet.git" }),
    )
    .await;
    for team in [&company.dev, &company.management] {
        ok(
            &test,
            owner,
            "team.update",
            json!({ "team_id": team["id"], "repo_access": "read" }),
        )
        .await;
    }

    let dev = ok(&test, owner, "context.effective", effective(&company.dev)).await;
    let native = applied(agent(&dev, "lead"), "native-instructions").expect("admitted to the lead");
    assert_eq!(native["rule"]["source"], "native_file");
    assert!(applied(agent(&dev, "reviewer"), "native-instructions").is_some());
    assert!(dev["without_checkout"].is_null());

    let management = ok(
        &test,
        owner,
        "context.effective",
        effective(&company.management),
    )
    .await;
    let kept_out = excluded(agent(&management, "lead"), "native-instructions", "project")
        .expect("kept out of management");
    assert_eq!(kept_out["reason"], "discipline");
    let notice = management["without_checkout"].as_str().expect("a notice");
    assert!(notice.contains("without a checkout"), "{notice}");

    let untagged = ok(
        &test,
        owner,
        "team.create",
        json!({ "project_id": company.project["id"], "name": "Untagged", "harness": "codex",
            "repo_access": "read", "lead": lead("Plain") }),
    )
    .await;
    let view = ok(&test, owner, "context.effective", effective(&untagged)).await;
    assert!(applied(agent(&view, "lead"), "native-instructions").is_some());
    assert!(view["without_checkout"].is_null());

    let set = |mode: Value| {
        let mut input = json!({ "project_id": company.project["id"] });
        input
            .as_object_mut()
            .unwrap()
            .extend(mode.as_object().unwrap().clone());
        input
    };
    ok(
        &test,
        owner,
        "native_instructions.set",
        set(json!({ "mode": "to", "to": { "disciplines": ["management"] } })),
    )
    .await;
    let view = ok(&test, owner, "context.effective", effective(&untagged)).await;
    assert!(
        !view["without_checkout"].is_null(),
        "an addressee the project sets is strict"
    );
    let view = ok(
        &test,
        owner,
        "context.effective",
        effective(&company.management),
    )
    .await;
    assert!(view["without_checkout"].is_null());

    let project = ok(
        &test,
        owner,
        "native_instructions.set",
        set(json!({ "mode": "off" })),
    )
    .await;
    assert_eq!(project["settings"]["native_instructions"], "off");
    for team in [&company.dev, &company.management, &untagged] {
        let view = ok(&test, owner, "context.effective", effective(team)).await;
        assert!(view["without_checkout"].is_null());
        assert!(applied(agent(&view, "lead"), "native-instructions").is_none());
    }

    refused(
        &test,
        owner,
        "native_instructions.set",
        set(json!({ "mode": "to" })),
        ErrorCode::InvalidInput,
    )
    .await;
    refused(
        &test,
        owner,
        "native_instructions.set",
        set(json!({ "mode": "to", "to": { "labels": ["bug"] } })),
        ErrorCode::InvalidInput,
    )
    .await;
    let project = ok(
        &test,
        owner,
        "native_instructions.set",
        set(json!({ "mode": "default" })),
    )
    .await;
    assert!(project["settings"].get("native_instructions").is_none());
    test.drop().await;
}
