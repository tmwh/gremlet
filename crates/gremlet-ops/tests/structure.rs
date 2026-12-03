//! The company structure through the operation registry: projects with a key prefix, the
//! tree of teams, and rosters (stories US-08, US-09, and US-10; their end-to-end parts wait
//! for the packages that start runs and instantiate templates).

use gremlet_core::ErrorCode;
use gremlet_core::model::{Role, Via};
use gremlet_core::principal::{Principal, TeamCaller};
use gremlet_ops::Registry;
use gremlet_ops::testing::{OneWorker, TestOrganization, TestPlatform};
use serde_json::{Value, json};
use sqlx::Row;

async fn call(
    test: &TestPlatform,
    principal: &Principal,
    name: &str,
    input: Value,
) -> gremlet_core::Result<Value> {
    test.platform
        .call(principal.clone(), Via::Api, name, input)
        .await
}

async fn ok(test: &TestPlatform, org: &TestOrganization, name: &str, input: Value) -> Value {
    call(test, &org.principal, name, input)
        .await
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

async fn refused(
    test: &TestPlatform,
    org: &TestOrganization,
    name: &str,
    input: Value,
    code: ErrorCode,
) -> String {
    let error = call(test, &org.principal, name, input)
        .await
        .expect_err(name);
    assert_eq!(error.code, code, "{name}: {error}");
    error.message
}

fn member_of(principal: &Principal) -> gremlet_core::id::MemberId {
    principal.member_id()
}

fn lead(name: &str) -> Value {
    json!({ "name": name, "role_description": "Leads.", "model": "claude-sonnet-5-5", "effort": "medium" })
}

/// A lead whose model names its provider, as oh-my-pi requires: the platform refuses a name that
/// does not say which credential could run it.
fn omp_lead(name: &str) -> Value {
    json!({ "name": name, "role_description": "Leads.", "model": "anthropic/claude-sonnet-5-5", "effort": "medium" })
}

/// US-08 test 1: a project with a repository gets a key prefix and a default pool; a project
/// without a repository is also possible.
#[tokio::test]
async fn us_08_1_a_project_has_a_key_a_default_pool_and_needs_no_repository() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;

    let gremlet = ok(
        &test,
        &org,
        "project.create",
        json!({ "name": "Gremlet", "key": "GRM", "default_pool": "linux",
            "repository": { "provider": "github", "remote_url": "https://github.com/acme/gremlet",
                "github_repository_id": 42, "default_branch": "master" } }),
    )
    .await;
    assert_eq!(gremlet["key"], "GRM");
    assert_eq!(gremlet["default_pool"], "linux");
    assert_eq!(gremlet["repositories"][0]["default_branch"], "master");
    assert_eq!(gremlet["repositories"][0]["github_repository_id"], 42);

    let notes = ok(
        &test,
        &org,
        "project.create",
        json!({ "name": "Field Notes" }),
    )
    .await;
    assert_eq!(notes["key"], "FN", "the key is the initials of the name");
    assert_eq!(notes["repositories"], json!([]));
    assert_eq!(notes["default_pool"], Value::Null);
    let second = ok(
        &test,
        &org,
        "project.create",
        json!({ "name": "Fresh News" }),
    )
    .await;
    assert_eq!(second["key"], "FN2", "a taken key gets a digit");
    let single = ok(&test, &org, "project.create", json!({ "name": "payments" })).await;
    assert_eq!(single["key"], "PAY");

    refused(
        &test,
        &org,
        "project.create",
        json!({ "name": "Other", "key": "GRM" }),
        ErrorCode::Conflict,
    )
    .await;
    for key in ["grm", "1GR", "TOOLONGKEY1", ""] {
        refused(
            &test,
            &org,
            "project.create",
            json!({ "name": "Bad", "key": key }),
            ErrorCode::InvalidInput,
        )
        .await;
    }
    refused(
        &test,
        &org,
        "project.create",
        json!({ "name": "  " }),
        ErrorCode::InvalidInput,
    )
    .await;
    refused(
        &test,
        &org,
        "project.create",
        json!({ "name": "X", "settings": ["not", "an", "object"] }),
        ErrorCode::InvalidInput,
    )
    .await;

    let id = gremlet["id"].clone();
    let fetched = ok(&test, &org, "project.get", json!({ "project_id": id })).await;
    assert_eq!(fetched, gremlet);
    let page = ok(&test, &org, "project.list", json!({ "limit": 3 })).await;
    let keys: Vec<&str> = page["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|p| p["key"].as_str().expect("key"))
        .collect();
    assert_eq!(keys, ["PAY", "FN2", "FN"]);
    let rest = ok(
        &test,
        &org,
        "project.list",
        json!({ "limit": 3, "cursor": page["next_cursor"] }),
    )
    .await;
    assert_eq!(rest["items"][0]["key"], "GRM");
    assert_eq!(rest["next_cursor"], Value::Null);

    let added = ok(
        &test,
        &org,
        "project_repository.add",
        json!({ "project_id": id, "provider": "git", "remote_url": "https://git.example.com/docs.git" }),
    )
    .await;
    assert_eq!(added["default_branch"], "main");
    refused(
        &test,
        &org,
        "project_repository.add",
        json!({ "project_id": id, "provider": "git", "remote_url": "https://git.example.com/docs.git" }),
        ErrorCode::Conflict,
    )
    .await;
    refused(
        &test,
        &org,
        "project_repository.add",
        json!({ "project_id": id, "provider": "git", "remote_url": "https://x/y.git", "github_repository_id": 1 }),
        ErrorCode::InvalidInput,
    )
    .await;
    let listed = ok(
        &test,
        &org,
        "project_repository.list",
        json!({ "project_id": id }),
    )
    .await;
    assert_eq!(listed["items"].as_array().map(Vec::len), Some(2));
    ok(
        &test,
        &org,
        "project_repository.remove",
        json!({ "repository_id": added["id"] }),
    )
    .await;
    refused(
        &test,
        &org,
        "project_repository.remove",
        json!({ "repository_id": added["id"] }),
        ErrorCode::NotFound,
    )
    .await;

    let renamed = ok(
        &test,
        &org,
        "project.update",
        json!({ "project_id": id, "key": "GREM", "default_pool": null, "instructions": "Small PRs." }),
    )
    .await;
    assert_eq!(renamed["key"], "GREM");
    assert_eq!(renamed["default_pool"], Value::Null);
    assert_eq!(renamed["instructions"], "Small PRs.");
    refused(
        &test,
        &org,
        "project.create",
        json!({ "name": "Again", "key": "GRM" }),
        ErrorCode::Conflict,
    )
    .await;
    refused(
        &test,
        &org,
        "project.update",
        json!({ "project_id": id, "key": "FN" }),
        ErrorCode::Conflict,
    )
    .await;
    let kept = ok(
        &test,
        &org,
        "project.update",
        json!({ "project_id": id, "name": "Gremlet 2" }),
    )
    .await;
    assert_eq!(
        kept["default_pool"],
        Value::Null,
        "an absent field stays as it is"
    );
    assert_eq!(kept["key"], "GREM");
    test.drop().await;
}

/// TEAM-1, TEAM-6, D58: the org chart is a tree across projects, checked in the database.
/// US-20.6, platform side (D69, AGT-23): a team's compaction threshold is a setting in tokens,
/// kept within its range, and cleared with null.
#[tokio::test]
async fn us_20_6_a_teams_compaction_threshold_is_a_checked_setting() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let project = ok(
        &test,
        &org,
        "project.create",
        json!({ "name": "First", "key": "ONE" }),
    )
    .await;
    let team = ok(
        &test,
        &org,
        "team.create",
        json!({ "project_id": project["id"], "name": "Development", "harness": "claude_code",
            "lead": lead("Pip"), "settings": { "compaction": { "threshold_tokens": 120_000 } } }),
    )
    .await;
    assert_eq!(team["settings"]["compaction"]["threshold_tokens"], 120_000);
    for compaction in [
        json!({ "threshold_tokens": 5 }),
        json!({ "threshold_tokens": 20_000_000 }),
        json!({ "threshold_tokens": "120000" }),
        json!({ "threshold_percent": 80 }),
        json!(120_000),
    ] {
        refused(
            &test,
            &org,
            "team.update",
            json!({ "team_id": team["id"], "settings": { "compaction": compaction } }),
            ErrorCode::InvalidInput,
        )
        .await;
    }
    let below = refused(
        &test,
        &org,
        "team.update",
        json!({ "team_id": team["id"], "settings": { "compaction": { "threshold_tokens": 29_999 } } }),
        ErrorCode::InvalidInput,
    )
    .await;
    assert!(below.contains("before every request"), "{below}");
    let lowest = ok(
        &test,
        &org,
        "team.update",
        json!({ "team_id": team["id"], "settings": { "compaction": { "threshold_tokens": 30_000 } } }),
    )
    .await;
    assert_eq!(lowest["settings"]["compaction"]["threshold_tokens"], 30_000);
    let cleared = ok(
        &test,
        &org,
        "team.update",
        json!({ "team_id": team["id"], "harness": "oh_my_pi",
            "settings": { "compaction": { "threshold_tokens": null } } }),
    )
    .await;
    assert!(cleared["settings"]["compaction"]["threshold_tokens"].is_null());
    test.drop().await;
}

#[tokio::test]
async fn teams_form_a_tree_and_a_move_cannot_make_a_cycle() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let first = ok(
        &test,
        &org,
        "project.create",
        json!({ "name": "First", "key": "ONE" }),
    )
    .await;
    let second = ok(
        &test,
        &org,
        "project.create",
        json!({ "name": "Second", "key": "TWO" }),
    )
    .await;

    let management = ok(
        &test,
        &org,
        "team.create",
        json!({ "project_id": first["id"], "name": "Management", "harness": "claude_code",
            "grants": [{ "capability": "staffing" }], "lead": lead("Boss") }),
    )
    .await;
    assert_eq!(management["key"], "ONE/management");
    assert_eq!(management["agents"][0]["kind"], "lead");
    assert_eq!(management["agents"][0]["handle"], "lead");
    assert_eq!(
        management["grants"],
        json!([{ "capability": "staffing", "scope": "" }])
    );
    assert_eq!(management["config_revision"], 1);
    let member_id = org.principal.member_id();
    assert_eq!(
        management["reports_to_member_id"],
        json!(member_id.to_string())
    );
    assert_eq!(management["repo_access"], "none");

    let development = ok(
        &test,
        &org,
        "team.create",
        json!({ "project_id": second["id"], "name": "Development", "harness": "oh_my_pi",
            "parent_team_id": management["id"], "disciplines": ["engineering", "engineering"],
            "repo_access": "write", "target_pool": "linux", "lead": omp_lead("Pip") }),
    )
    .await;
    assert_eq!(
        development["parent_team_id"], management["id"],
        "a team reports across projects"
    );
    assert_eq!(development["disciplines"], json!(["engineering"]));
    assert_eq!(development["target_pool"], "linux");
    let child_filter = ok(
        &test,
        &org,
        "team.list",
        json!({ "parent_team_id": management["id"] }),
    )
    .await;
    assert_eq!(child_filter["items"].as_array().map(Vec::len), Some(1));
    let in_second = ok(
        &test,
        &org,
        "team.list",
        json!({ "project_id": second["id"] }),
    )
    .await;
    assert_eq!(in_second["items"][0]["id"], development["id"]);

    let message = refused(
        &test,
        &org,
        "team.move",
        json!({ "team_id": management["id"], "parent_team_id": development["id"] }),
        ErrorCode::Conflict,
    )
    .await;
    assert!(message.contains("subordinate"), "{message}");
    refused(
        &test,
        &org,
        "team.move",
        json!({ "team_id": management["id"], "parent_team_id": management["id"] }),
        ErrorCode::Conflict,
    )
    .await;
    refused(
        &test,
        &org,
        "team.move",
        json!({ "team_id": management["id"] }),
        ErrorCode::InvalidInput,
    )
    .await;
    refused(
        &test,
        &org,
        "team.move",
        json!({ "team_id": management["id"], "parent_team_id": development["id"],
            "reports_to_member_id": member_id.to_string() }),
        ErrorCode::InvalidInput,
    )
    .await;
    refused(
        &test,
        &org,
        "team.create",
        json!({ "project_id": first["id"], "name": "Management", "harness": "codex", "lead": lead("Dup") }),
        ErrorCode::Conflict,
    )
    .await;
    refused(
        &test,
        &org,
        "team.create",
        json!({ "project_id": first["id"], "name": "Lost", "harness": "codex",
            "parent_team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d99", "lead": lead("Lost") }),
        ErrorCode::NotFound,
    )
    .await;

    let moved = ok(
        &test,
        &org,
        "team.move",
        json!({ "team_id": development["id"], "reports_to_member_id": member_id.to_string() }),
    )
    .await;
    assert_eq!(moved["parent_team_id"], Value::Null);
    assert_eq!(moved["config_revision"], 2);
    ok(
        &test,
        &org,
        "team.create",
        json!({ "project_id": first["id"], "name": "Support", "harness": "codex",
            "parent_team_id": management["id"], "lead": lead("Sam") }),
    )
    .await;
    refused(
        &test,
        &org,
        "team.archive",
        json!({ "team_id": management["id"] }),
        ErrorCode::Conflict,
    )
    .await;
    ok(
        &test,
        &org,
        "team.archive",
        json!({ "team_id": development["id"] }),
    )
    .await;
    let archived = ok(
        &test,
        &org,
        "team.get",
        json!({ "team_id": development["id"] }),
    )
    .await;
    assert!(archived["archived_at"].is_string());
    assert_eq!(
        archived["agents"],
        json!([]),
        "an archived team has no active roster"
    );
    refused(
        &test,
        &org,
        "project.archive",
        json!({ "project_id": first["id"] }),
        ErrorCode::Conflict,
    )
    .await;
    ok(
        &test,
        &org,
        "project.archive",
        json!({ "project_id": second["id"] }),
    )
    .await;
    let visible = ok(&test, &org, "team.list", json!({})).await;
    assert_eq!(visible["items"].as_array().map(Vec::len), Some(2));
    test.drop().await;
}

/// US-10 test 1 (the operations half): a subagent added with a name, a role, a model, and tools
/// is in the roster and raises the team's revision; the snapshot of each revision is kept.
#[tokio::test]
async fn us_10_1_the_roster_is_edited_and_every_change_is_a_revision() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let project = ok(
        &test,
        &org,
        "project.create",
        json!({ "name": "Gremlet", "key": "GRM" }),
    )
    .await;
    let team = ok(
        &test,
        &org,
        "team.create",
        json!({ "project_id": project["id"], "name": "Development", "harness": "oh_my_pi",
            "repo_access": "read", "lead": omp_lead("Pip") }),
    )
    .await;
    let team_id = team["id"].clone();

    let reviewer = ok(
        &test,
        &org,
        "agent.add",
        json!({ "team_id": team_id, "name": "Code Reviewer", "role_description": "Reviews diffs.",
            "model": "anthropic/claude-opus-5-5", "effort": "high", "tools": ["read", "grep"],
            "repo_access": "read" }),
    )
    .await;
    assert_eq!(reviewer["kind"], "subagent");
    assert_eq!(reviewer["handle"], "code-reviewer");
    assert_eq!(reviewer["position"], 1);
    assert_eq!(reviewer["tools"], json!(["read", "grep"]));
    assert!(
        reviewer["avatar_seed"]
            .as_str()
            .is_some_and(|seed| !seed.is_empty())
    );
    let after_add = ok(&test, &org, "team.get", json!({ "team_id": team_id })).await;
    assert_eq!(after_add["config_revision"], 2);
    assert_eq!(after_add["agents"].as_array().map(Vec::len), Some(2));
    assert_eq!(
        after_add["agents"][0]["kind"], "lead",
        "the lead comes first"
    );
    assert_eq!(after_add["agents"][1]["id"], reviewer["id"]);

    refused(
        &test,
        &org,
        "agent.add",
        json!({ "team_id": team_id, "name": "Code Reviewer" }),
        ErrorCode::Conflict,
    )
    .await;
    refused(
        &test,
        &org,
        "agent.add",
        json!({ "team_id": team_id, "name": "Writer", "repo_access": "write" }),
        ErrorCode::InvalidInput,
    )
    .await;
    refused(
        &test,
        &org,
        "agent.add",
        json!({ "team_id": team_id, "name": "!!!" }),
        ErrorCode::InvalidInput,
    )
    .await;

    let updated = ok(
        &test,
        &org,
        "agent.update",
        json!({ "agent_id": reviewer["id"], "model": "anthropic/claude-sonnet-5-5", "effort": null,
            "tools": null, "role_description": "Reviews diffs and tests." }),
    )
    .await;
    assert_eq!(updated["model"], "anthropic/claude-sonnet-5-5");
    assert_eq!(
        updated["effort"],
        Value::Null,
        "null clears to the harness default"
    );
    assert_eq!(updated["tools"], Value::Null);
    assert_eq!(updated["repo_access"], "read", "a field left out stays");
    assert_eq!(updated["handle"], "code-reviewer");
    refused(
        &test,
        &org,
        "agent.update",
        json!({ "agent_id": reviewer["id"], "repo_access": "write" }),
        ErrorCode::InvalidInput,
    )
    .await;

    let lead_id = after_add["agents"][0]["id"].clone();
    let message = refused(
        &test,
        &org,
        "agent.archive",
        json!({ "agent_id": lead_id }),
        ErrorCode::Conflict,
    )
    .await;
    assert!(message.contains("lead"), "{message}");
    ok(
        &test,
        &org,
        "agent.archive",
        json!({ "agent_id": reviewer["id"] }),
    )
    .await;
    let roster = ok(&test, &org, "agent.list", json!({ "team_id": team_id })).await;
    assert_eq!(roster["items"].as_array().map(Vec::len), Some(1));
    let everyone = ok(
        &test,
        &org,
        "agent.list",
        json!({ "team_id": team_id, "include_archived": true }),
    )
    .await;
    assert_eq!(everyone["items"].as_array().map(Vec::len), Some(2));
    refused(
        &test,
        &org,
        "agent.update",
        json!({ "agent_id": reviewer["id"], "name": "Zed" }),
        ErrorCode::Conflict,
    )
    .await;

    let edited = ok(
        &test,
        &org,
        "team.update",
        json!({ "team_id": team_id, "purpose": "Builds the product.", "repo_access": "write",
            "target_pool": "linux", "grants": [{ "capability": "pull_requests" }] }),
    )
    .await;
    assert_eq!(edited["config_revision"], 5);
    assert_eq!(edited["target_pool"], "linux");
    let to_worker = refused(
        &test,
        &org,
        "team.update",
        json!({ "team_id": team_id, "target_worker_id": "wkr_019ad6a0c3e47b2a9f1d5e8c4b7a6d99" }),
        ErrorCode::NotFound,
    )
    .await;
    assert!(to_worker.contains("worker"), "{to_worker}");
    refused(
        &test,
        &org,
        "team.update",
        json!({ "team_id": team_id, "grants": [{ "capability": "everything" }] }),
        ErrorCode::InvalidInput,
    )
    .await;
    let cleared = ok(
        &test,
        &org,
        "team.update",
        json!({ "team_id": team_id, "target_pool": null }),
    )
    .await;
    assert_eq!(cleared["target_pool"], Value::Null);
    assert_eq!(cleared["purpose"], "Builds the product.");

    let revisions = sqlx::query(
        "SELECT revision, snapshot -> 'agents' AS agents FROM team_revision ORDER BY revision",
    )
    .fetch_all(test.database().pool())
    .await
    .expect("revisions");
    assert_eq!(revisions.len(), 6, "creation and each of the five changes");
    let revision = |index: usize| revisions[index].get::<i64, _>("revision");
    assert_eq!((revision(0), revision(1), revision(5)), (1, 2, 6));
    let roster_at = |index: usize| {
        revisions[index]
            .get::<Value, _>("agents")
            .as_array()
            .map_or(0, Vec::len)
    };
    assert_eq!(roster_at(0), 1, "revision 1 is the lead alone");
    assert_eq!(roster_at(1), 2, "revision 2 added the reviewer");
    assert_eq!(roster_at(4), 1, "the reviewer was archived by revision 4");
    test.drop().await;
}

/// Owners and admins manage the structure; members read what they can see; a private project
/// and its teams are hidden from members until access grants arrive (IAM-4).
#[tokio::test]
async fn members_read_and_only_admins_manage_and_see_private_ones() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let Principal::Member {
        org_id,
        member_id,
        user_id,
        ..
    } = org.principal
    else {
        panic!("a test organization's principal is its owner");
    };
    let member = Principal::Member {
        org_id,
        member_id,
        user_id,
        role: Role::Member,
    };
    let public = ok(
        &test,
        &org,
        "project.create",
        json!({ "name": "Open", "key": "OPEN" }),
    )
    .await;
    let private = ok(
        &test,
        &org,
        "project.create",
        json!({ "name": "Closed", "key": "SHUT", "visibility": "private" }),
    )
    .await;
    let team = ok(
        &test,
        &org,
        "team.create",
        json!({ "project_id": private["id"], "name": "Quiet", "harness": "codex", "lead": lead("Hush") }),
    )
    .await;

    for (name, input) in [
        ("project.create", json!({ "name": "Nope" })),
        (
            "project.update",
            json!({ "project_id": public["id"], "name": "Nope" }),
        ),
        ("project.archive", json!({ "project_id": public["id"] })),
        (
            "team.create",
            json!({ "project_id": public["id"], "name": "Nope", "harness": "codex", "lead": lead("N") }),
        ),
        (
            "agent.add",
            json!({ "team_id": team["id"], "name": "Nope" }),
        ),
    ] {
        let error = call(&test, &member, name, input).await.expect_err(name);
        assert_eq!(error.code, ErrorCode::Forbidden, "{name}");
    }
    let projects = call(&test, &member, "project.list", json!({}))
        .await
        .expect("list");
    let keys: Vec<&str> = projects["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|p| p["key"].as_str().expect("key"))
        .collect();
    assert_eq!(keys, ["OPEN", "ACM"]);
    for (name, input) in [
        ("project.get", json!({ "project_id": private["id"] })),
        ("team.get", json!({ "team_id": team["id"] })),
        ("agent.list", json!({ "team_id": team["id"] })),
        ("agent.get", json!({ "agent_id": team["agents"][0]["id"] })),
    ] {
        let error = call(&test, &member, name, input).await.expect_err(name);
        assert_eq!(error.code, ErrorCode::NotFound, "{name}");
    }
    let teams = call(&test, &member, "team.list", json!({}))
        .await
        .expect("list");
    assert_eq!(teams["items"], json!([]));
    ok(&test, &org, "team.get", json!({ "team_id": team["id"] })).await;
    test.drop().await;
}

/// Every write reports each entity it changed: the audit row names the operation, and the change
/// feed carries the team, its lead, and the project.
#[tokio::test]
async fn structure_writes_are_audited_and_published_to_the_change_feed() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let project = ok(
        &test,
        &org,
        "project.create",
        json!({ "name": "Gremlet", "key": "GRM",
            "repository": { "provider": "git", "remote_url": "https://git.example.com/g.git" } }),
    )
    .await;
    let team = ok(
        &test,
        &org,
        "team.create",
        json!({ "project_id": project["id"], "name": "Dev", "harness": "codex", "lead": lead("Pip") }),
    )
    .await;
    ok(
        &test,
        &org,
        "agent.add",
        json!({ "team_id": team["id"], "name": "Helper" }),
    )
    .await;

    let changes: Vec<(String, String)> =
        sqlx::query("SELECT entity_type, operation FROM change_event ORDER BY id")
            .fetch_all(test.database().pool())
            .await
            .expect("change feed")
            .iter()
            .map(|row| (row.get("entity_type"), row.get("operation")))
            .collect();
    let expected: Vec<(String, String)> = [
        ("project_repository", "created"),
        ("project", "created"),
        ("agent", "created"),
        ("team", "created"),
        ("agent", "created"),
        ("team", "updated"),
    ]
    .into_iter()
    .map(|(entity, operation)| (entity.to_owned(), operation.to_owned()))
    .collect();
    assert_eq!(changes, expected);

    let audited: Vec<String> = sqlx::query_scalar("SELECT operation FROM audit_event ORDER BY seq")
        .fetch_all(test.database().pool())
        .await
        .expect("audit");
    assert_eq!(audited, ["project.create", "team.create", "agent.add"]);
    test.drop().await;
}

/// Path parameters of the generated routes reach the operation's input.
#[test]
fn the_routes_of_the_structure_operations_carry_their_identifiers() {
    let registry = Registry::standard();
    let path = [(
        "team_id".to_owned(),
        "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d30".to_owned(),
    )];
    let input = registry
        .decode_http("agent.add", &path, "", br#"{"name": "Helper"}"#)
        .expect("decoded");
    assert_eq!(
        input,
        json!({ "name": "Helper", "team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d30" })
    );
    let input = registry
        .decode_http("team.list", &[], "include_archived=true&limit=5", b"")
        .expect("decoded");
    assert_eq!(input["include_archived"], true);
    assert_eq!(input["limit"], 5);
    let input = registry
        .decode_http(
            "team.get",
            &[(
                "team_id".to_owned(),
                "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d30".to_owned(),
            )],
            "",
            b"",
        )
        .expect("decoded");
    assert_eq!(
        input,
        json!({ "team_id": "team_019ad6a0c3e47b2a9f1d5e8c4b7a6d30" })
    );
}

/// A grant is limited by its capability group alone. The team settings used to
/// offer a colon and a scope, which the write path stored without ever reading
/// it, so a grant written as limited was not limited.
#[tokio::test]
async fn a_grant_takes_no_scope_and_a_stored_one_is_shown_back_so_it_can_be_cleared() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let project = ok(
        &test,
        &org,
        "project.create",
        json!({ "name": "Gremlet", "key": "GRM" }),
    )
    .await;
    let team = ok(
        &test,
        &org,
        "team.create",
        json!({ "project_id": project["id"], "name": "Development", "harness": "oh_my_pi",
            "grants": [{ "capability": "pull_requests" }], "lead": omp_lead("Pip") }),
    )
    .await;
    let team_id = team["id"].clone();

    for (operation, input) in [
        (
            "team.create",
            json!({ "project_id": project["id"], "name": "Scoped", "harness": "oh_my_pi",
                "grants": [{ "capability": "pull_requests", "scope": "work" }], "lead": omp_lead("Pip") }),
        ),
        (
            "team.update",
            json!({ "team_id": team_id, "grants": [{ "capability": "pull_requests", "scope": "work" }] }),
        ),
    ] {
        let message = refused(&test, &org, operation, input, ErrorCode::InvalidInput).await;
        assert!(
            message.contains("limited by its capability group alone"),
            "{operation}: {message}"
        );
    }
    assert_eq!(
        ok(&test, &org, "team.get", json!({ "team_id": team_id })).await["grants"],
        json!([{ "capability": "pull_requests", "scope": "" }]),
        "the refused write changed nothing"
    );

    // A row an earlier version wrote with a scope reads back with it, so an
    // admin can see what is stored, and a write of the capability alone clears it.
    let bare = team_id.as_str().unwrap().trim_start_matches("team_");
    sqlx::query("UPDATE team_grant SET scope = 'work' WHERE team_id = $1::uuid")
        .bind(bare)
        .execute(test.database().pool())
        .await
        .unwrap();
    assert_eq!(
        ok(&test, &org, "team.get", json!({ "team_id": team_id })).await["grants"],
        json!([{ "capability": "pull_requests", "scope": "work" }])
    );
    let cleared = ok(
        &test,
        &org,
        "team.update",
        json!({ "team_id": team_id, "grants": [{ "capability": "pull_requests" }] }),
    )
    .await;
    assert_eq!(
        cleared["grants"],
        json!([{ "capability": "pull_requests", "scope": "" }])
    );
}

/// US-10.2: a model is refused where it is chosen when the name is one the harness cannot take,
/// and the catalogue says plainly which parts of a model Gremlet checks. An oh-my-pi name must
/// name its provider, and a harness with one provider takes only that provider's models.
#[tokio::test]
async fn us_10_2_a_model_names_its_provider_and_the_catalogue_says_what_is_checked() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let project = ok(
        &test,
        &org,
        "project.create",
        json!({ "name": "Gremlet", "key": "GRM" }),
    )
    .await;

    let catalogue = ok(
        &test,
        &org,
        "model.catalogue",
        json!({ "harness": "oh_my_pi" }),
    )
    .await;
    assert_eq!(
        catalogue["shape"],
        "provider/model, such as openai-codex/gpt-6-luna"
    );
    let harnesses = ok(&test, &org, "harness.list", json!({})).await;
    let offered = harnesses["items"].as_array().expect("items");
    assert_eq!(offered.len(), gremlet_core::model::Harness::ALL.len());
    for entry in offered {
        let harness: gremlet_core::model::Harness = entry["harness"]
            .as_str()
            .expect("harness")
            .parse()
            .expect("a harness name");
        assert_eq!(
            entry["compaction_threshold"].as_bool(),
            Some(harness.compaction_threshold()),
            "the read follows the platform's own decision for {harness}"
        );
    }
    assert_eq!(catalogue["judges"]["provider"], true);
    assert_eq!(catalogue["judges"]["model"], false);
    assert_eq!(catalogue["judges"]["effort"], false);
    assert!(
        catalogue["note"]
            .as_str()
            .unwrap_or_default()
            .contains("cannot list the models"),
        "{catalogue}"
    );

    let team = ok(
        &test,
        &org,
        "team.create",
        json!({ "project_id": project["id"], "name": "Development", "harness": "oh_my_pi",
            "lead": omp_lead("Pip") }),
    )
    .await;
    for model in ["gpt-6-luna", "OpenAI Codex/gpt-6-luna", "anthropic/"] {
        refused(
            &test,
            &org,
            "agent.add",
            json!({ "team_id": team["id"], "name": "Reviewer", "model": model }),
            ErrorCode::InvalidInput,
        )
        .await;
    }
    let added = ok(
        &test,
        &org,
        "agent.add",
        json!({ "team_id": team["id"], "name": "Reviewer", "model": "anthropic/claude-haiku-5-5" }),
    )
    .await;
    assert_eq!(added["model"], "anthropic/claude-haiku-5-5");

    let claude = ok(
        &test,
        &org,
        "team.create",
        json!({ "project_id": project["id"], "name": "Claude", "harness": "claude_code",
            "lead": lead("Ada") }),
    )
    .await;
    refused(
        &test,
        &org,
        "agent.add",
        json!({ "team_id": claude["id"], "name": "Reviewer", "model": "openai/gpt-6-luna" }),
        ErrorCode::InvalidInput,
    )
    .await;
    test.drop().await;
}

/// US-10.2: an issue can run on a model of its own, judged against the harness of the team that
/// runs it and carried on the issue alone; clearing it puts the issue back on the team's model.
#[tokio::test]
async fn us_10_2_an_issue_runs_on_a_model_of_its_own_and_no_other_issue_does() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let project = ok(
        &test,
        &org,
        "project.create",
        json!({ "name": "Gremlet", "key": "GRM" }),
    )
    .await;
    let team = ok(
        &test,
        &org,
        "team.create",
        json!({ "project_id": project["id"], "name": "Development", "harness": "oh_my_pi",
            "lead": omp_lead("Pip") }),
    )
    .await;
    let issue = ok(
        &test,
        &org,
        "issue.create",
        json!({ "title": "One", "project_id": project["id"], "assignee_team_id": team["id"] }),
    )
    .await;
    let other = ok(
        &test,
        &org,
        "issue.create",
        json!({ "title": "Two", "project_id": project["id"], "assignee_team_id": team["id"] }),
    )
    .await;

    refused(
        &test,
        &org,
        "issue.update",
        json!({ "issue": issue["id"], "model": "claude-opus-5-5" }),
        ErrorCode::InvalidInput,
    )
    .await;

    let changed = ok(
        &test,
        &org,
        "issue.update",
        json!({ "issue": issue["id"], "model": "anthropic/claude-opus-5-5", "effort": "high" }),
    )
    .await;
    assert_eq!(changed["model"], "anthropic/claude-opus-5-5");
    assert_eq!(changed["effort"], "high");
    let untouched = ok(&test, &org, "issue.get", json!({ "issue": other["id"] })).await;
    assert_eq!(untouched["model"], Value::Null, "{untouched}");
    assert_eq!(untouched["effort"], Value::Null, "{untouched}");

    let cleared = ok(
        &test,
        &org,
        "issue.update",
        json!({ "issue": issue["id"], "model": null }),
    )
    .await;
    assert_eq!(cleared["model"], Value::Null);
    assert_eq!(
        cleared["effort"], "high",
        "clearing the model leaves the issue's effort alone"
    );

    let loose = ok(
        &test,
        &org,
        "issue.create",
        json!({ "title": "Three", "project_id": project["id"] }),
    )
    .await;
    let refused_model = refused(
        &test,
        &org,
        "issue.update",
        json!({ "issue": loose["id"], "model": "anthropic/claude-opus-5-5" }),
        ErrorCode::InvalidInput,
    )
    .await;
    assert!(refused_model.contains("assign a team"), "{refused_model}");
    test.drop().await;
}

/// AGT-6: an organization allows and denies models, and a name it refuses cannot be set on a
/// team's lead, a subagent, or an issue, with the policy named in the refusal; a name an allow
/// list does not hold is refused too, and clearing the lists allows every name again.
#[tokio::test]
async fn agt_6_an_organization_allows_and_denies_the_models_a_team_runs_on() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let project = ok(
        &test,
        &org,
        "project.create",
        json!({ "name": "Gremlet", "key": "GRM" }),
    )
    .await;

    let denied = ok(
        &test,
        &org,
        "organization_settings.update",
        json!({ "models": { "deny": ["anthropic/claude-opus-5-5"] } }),
    )
    .await;
    assert_eq!(
        denied["models"]["deny"],
        json!(["anthropic/claude-opus-5-5"])
    );
    assert_eq!(
        denied["models"]["allow"],
        json!([]),
        "an allow list no one set allows the rest"
    );

    let shown = ok(
        &test,
        &org,
        "model.catalogue",
        json!({ "harness": "oh_my_pi" }),
    )
    .await;
    assert_eq!(
        shown["models"]["deny"],
        json!(["anthropic/claude-opus-5-5"]),
        "the catalogue says what the organization denies, so the roster offers only what it allows"
    );

    let message = refused(
        &test,
        &org,
        "team.create",
        json!({ "project_id": project["id"], "name": "Development", "harness": "oh_my_pi",
            "lead": { "name": "Pip", "model": "anthropic/claude-opus-5-5" } }),
        ErrorCode::InvalidInput,
    )
    .await;
    assert!(
        message.contains("the organization denies anthropic/claude-opus-5-5"),
        "{message}"
    );

    let team = ok(
        &test,
        &org,
        "team.create",
        json!({ "project_id": project["id"], "name": "Development", "harness": "oh_my_pi",
            "lead": { "name": "Pip", "model": "anthropic/claude-sonnet-5-5" } }),
    )
    .await;

    let message = refused(
        &test,
        &org,
        "agent.add",
        json!({ "team_id": team["id"], "name": "Qa", "model": "anthropic/claude-opus-5-5" }),
        ErrorCode::InvalidInput,
    )
    .await;
    assert!(
        message.contains("the organization denies anthropic/claude-opus-5-5"),
        "{message}"
    );

    ok(
        &test,
        &org,
        "organization_settings.update",
        json!({ "models": { "allow": ["anthropic/claude-sonnet-5-5"] } }),
    )
    .await;
    let message = refused(
        &test,
        &org,
        "agent.add",
        json!({ "team_id": team["id"], "name": "Qa", "model": "anthropic/claude-haiku-5-5" }),
        ErrorCode::InvalidInput,
    )
    .await;
    assert!(
        message.contains("the organization allows only anthropic/claude-sonnet-5-5"),
        "{message}"
    );
    ok(
        &test,
        &org,
        "agent.add",
        json!({ "team_id": team["id"], "name": "Qa", "model": "anthropic/claude-sonnet-5-5" }),
    )
    .await;

    let issue = ok(
        &test,
        &org,
        "issue.create",
        json!({ "title": "One", "assignee_team_id": team["id"] }),
    )
    .await;
    let message = refused(
        &test,
        &org,
        "issue.update",
        json!({ "issue": issue["id"], "model": "anthropic/claude-haiku-5-5" }),
        ErrorCode::InvalidInput,
    )
    .await;
    assert!(message.contains("allows only"), "{message}");

    let cleared = ok(
        &test,
        &org,
        "organization_settings.update",
        json!({ "models": { "allow": null, "deny": null } }),
    )
    .await;
    assert_eq!(cleared["models"]["allow"], json!([]));
    assert_eq!(cleared["models"]["deny"], json!([]));
    ok(
        &test,
        &org,
        "issue.update",
        json!({ "issue": issue["id"], "model": "anthropic/claude-haiku-5-5" }),
    )
    .await;
    test.drop().await;
}

/// TEAM-20 test 1: a team's access is set per repository, and only a person changes it.
#[tokio::test]
async fn team_20_a_teams_access_is_set_per_repository_and_only_a_person_changes_it() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let project = ok(
        &test,
        &org,
        "project.create",
        json!({ "name": "Gremlet", "key": "GRM",
            "repository": { "provider": "github", "remote_url": "https://github.com/acme/app",
                "github_repository_id": 42, "default_branch": "master" } }),
    )
    .await;
    let app = project["repositories"][0]["id"]
        .as_str()
        .expect("a repository")
        .to_owned();
    let docs = ok(
        &test,
        &org,
        "project_repository.add",
        json!({ "project_id": project["id"], "provider": "git",
            "remote_url": "https://git.example.com/acme/docs.git" }),
    )
    .await;
    let docs = docs["id"].as_str().expect("a repository").to_owned();
    let elsewhere = ok(
        &test,
        &org,
        "project.create",
        json!({ "name": "Other",
            "repository": { "provider": "git",
                "remote_url": "https://git.example.com/acme/elsewhere.git" } }),
    )
    .await;
    let elsewhere = elsewhere["repositories"][0]["id"]
        .as_str()
        .expect("a repository")
        .to_owned();

    let team = ok(
        &test,
        &org,
        "team.create",
        json!({ "project_id": project["id"], "name": "Development", "harness": "claude_code",
            "repo_access": "read",
            "repositories": [
                { "repository_id": app, "repo_access": "write" },
                { "repository_id": docs, "repo_access": "none" }],
            "lead": lead("Pip") }),
    )
    .await;
    assert_eq!(
        team["repo_access"], "read",
        "the team's default holds where no row names a repository"
    );
    assert_eq!(
        team["repositories"][&app], "write",
        "a team widens on one repository and narrows on another"
    );
    assert_eq!(team["repositories"][&docs], "none");
    let shown = ok(&test, &org, "team.get", json!({ "team_id": team["id"] })).await;
    assert_eq!(
        shown["repositories"][&app], "write",
        "the team page reads them back"
    );

    let message = refused(
        &test,
        &org,
        "team.update",
        json!({ "team_id": team["id"],
            "repositories": [{ "repository_id": elsewhere, "repo_access": "read" }] }),
        ErrorCode::NotFound,
    )
    .await;
    assert!(
        message.contains(&format!(
            "no repository of the project has the id {elsewhere}"
        )),
        "{message}"
    );
    let message = refused(
        &test,
        &org,
        "team.update",
        json!({ "team_id": team["id"], "repositories": [
            { "repository_id": app, "repo_access": "read" },
            { "repository_id": app, "repo_access": "none" }] }),
        ErrorCode::InvalidInput,
    )
    .await;
    assert!(message.contains("twice"), "{message}");
    refused(
        &test,
        &org,
        "team.update",
        json!({ "team_id": team["id"],
            "repositories": [{ "repository_id": app, "repo_access": "admin" }] }),
        ErrorCode::InvalidInput,
    )
    .await;

    // A team that holds teams.manage says what its purpose is, and never what its access is.
    let worker = test.online_worker(&org).await;
    ok(
        &test,
        &org,
        "organization_key.set",
        json!({ "harness": "codex", "api_key": "sk-test-not-a-real-key" }),
    )
    .await;
    let guarded = ok(
        &test,
        &org,
        "team.create",
        json!({ "project_id": project["id"], "name": "Guarded", "harness": "codex",
            "grants": [{ "capability": "teams.manage" }],
            "repositories": [{ "repository_id": app, "repo_access": "write" }],
            "lead": { "name": "Wren" } }),
    )
    .await;
    let issue = ok(
        &test,
        &org,
        "issue.create",
        json!({ "title": "Set the access", "project_id": project["id"],
            "assignee_team_id": guarded["id"] }),
    )
    .await;
    test.platform
        .orchestrate(org.id, &OneWorker(worker.worker_id), test.platform.runs())
        .await
        .expect("the run is placed");
    let runs = ok(&test, &org, "run.list", json!({ "issue": issue["id"] })).await;
    let caller = Principal::Team(Box::new(TeamCaller {
        org_id: org.principal.org_id(),
        team_id: guarded["id"]
            .as_str()
            .expect("a team")
            .parse()
            .expect("a team id"),
        agent_id: guarded["agents"][0]["id"]
            .as_str()
            .expect("the lead")
            .parse()
            .expect("an agent id"),
        agent: "lead".to_owned(),
        lead: true,
        extra_tools: Vec::new(),
        run_id: runs["items"][0]["id"]
            .as_str()
            .expect("a run")
            .parse()
            .expect("a run id"),
        attempt: 1,
        issue_id: issue["id"]
            .as_str()
            .expect("an issue")
            .parse()
            .expect("an issue id"),
        member_id: member_of(&org.principal),
        groups: vec!["teams.manage".to_owned()],
        projects: Vec::new(),
        teams: Vec::new(),
    }));
    for (index, input) in [
        json!({ "team_id": guarded["id"], "repo_access": "read" }),
        json!({ "team_id": guarded["id"],
            "repositories": [{ "repository_id": app, "repo_access": "none" }] }),
    ]
    .into_iter()
    .enumerate()
    {
        let error = test
            .platform
            .call_tool(
                caller.clone(),
                "team.update",
                input,
                &format!("call-{index}"),
            )
            .await
            .expect_err("a team cannot change access");
        assert_eq!(error.code, ErrorCode::Forbidden, "{error}");
        assert!(
            error.message.contains("repository access")
                && error.message.contains("a person changes them"),
            "{error}"
        );
    }
    test.platform
        .call_tool(
            caller.clone(),
            "team.update",
            json!({ "team_id": guarded["id"], "purpose": "Guards the access." }),
            "call-purpose",
        )
        .await
        .expect("a team edits what is not access");
    let kept = ok(&test, &org, "team.get", json!({ "team_id": guarded["id"] })).await;
    assert_eq!(kept["purpose"], "Guards the access.");

    let cleared = ok(
        &test,
        &org,
        "team.update",
        json!({ "team_id": team["id"], "repositories": [] }),
    )
    .await;
    assert_eq!(
        cleared["repositories"],
        json!({}),
        "an empty list clears every row and the team falls back to its default"
    );
    assert_eq!(cleared["repo_access"], "read");
    test.drop().await;
}

/// TEAM-20 test 2: a subagent has its team's access or a narrower one, per repository.
#[tokio::test]
async fn team_20_a_subagent_has_its_teams_access_or_a_narrower_one_per_repository() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let project = ok(
        &test,
        &org,
        "project.create",
        json!({ "name": "Gremlet", "key": "GRM",
            "repository": { "provider": "github", "remote_url": "https://github.com/acme/app",
                "github_repository_id": 42, "default_branch": "master" } }),
    )
    .await;
    let app = project["repositories"][0]["id"]
        .as_str()
        .expect("a repository")
        .to_owned();
    let docs = ok(
        &test,
        &org,
        "project_repository.add",
        json!({ "project_id": project["id"], "provider": "git",
            "remote_url": "https://git.example.com/acme/docs.git" }),
    )
    .await;
    let docs = docs["id"].as_str().expect("a repository").to_owned();

    let team = ok(
        &test,
        &org,
        "team.create",
        json!({ "project_id": project["id"], "name": "Development", "harness": "claude_code",
            "repo_access": "read",
            "repositories": [{ "repository_id": app, "repo_access": "write" }],
            "lead": lead("Pip") }),
    )
    .await;
    let agent = ok(
        &test,
        &org,
        "agent.add",
        json!({ "team_id": team["id"], "name": "Qa", "role_description": "Tests the change.",
            "repositories": [{ "repository_id": app, "repo_access": "write" }] }),
    )
    .await;
    assert_eq!(
        agent["repositories"][&app], "write",
        "a subagent may hold the team's level on a repository"
    );

    let message = refused(
        &test,
        &org,
        "agent.add",
        json!({ "team_id": team["id"], "name": "Writer", "role_description": "Writes the docs.",
            "repositories": [{ "repository_id": docs, "repo_access": "write" }] }),
        ErrorCode::InvalidInput,
    )
    .await;
    assert!(
        message.contains(&format!(
            "an agent's access to {docs} cannot be above its team's read"
        )),
        "{message}"
    );

    let narrowed = ok(
        &test,
        &org,
        "agent.update",
        json!({ "agent_id": agent["id"],
            "repositories": [{ "repository_id": app, "repo_access": "read" }] }),
    )
    .await;
    assert_eq!(
        narrowed["repositories"][&app], "read",
        "a subagent narrows below its team's level on a repository"
    );
    assert_eq!(
        agent["repo_access"],
        Value::Null,
        "the agent keeps no level of its own until it sets one"
    );
    test.drop().await;
}

/// TEAM-20 test 5: a repository of another organization is not confirmed to exist.
#[tokio::test]
async fn team_20_a_repository_of_another_organization_is_refused_as_not_found() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let acme = test.organization("acme", "ACM").await;
    let other = test.organization("other", "OTH").await;
    let theirs = ok(
        &test,
        &other,
        "project.create",
        json!({ "name": "Theirs", "key": "THR",
            "repository": { "provider": "git",
                "remote_url": "https://git.example.com/other/theirs.git" } }),
    )
    .await;
    let theirs = theirs["repositories"][0]["id"]
        .as_str()
        .expect("a repository")
        .to_owned();
    let project = ok(
        &test,
        &acme,
        "project.create",
        json!({ "name": "Gremlet", "key": "GRM",
            "repository": { "provider": "git",
                "remote_url": "https://git.example.com/acme/gremlet.git" } }),
    )
    .await;
    let team = ok(
        &test,
        &acme,
        "team.create",
        json!({ "project_id": project["id"], "name": "Development", "harness": "claude_code",
            "lead": lead("Pip") }),
    )
    .await;

    let message = refused(
        &test,
        &acme,
        "team.update",
        json!({ "team_id": team["id"],
            "repositories": [{ "repository_id": theirs, "repo_access": "read" }] }),
        ErrorCode::NotFound,
    )
    .await;
    assert!(
        message.contains(&format!("no repository of the project has the id {theirs}")),
        "an id from elsewhere is not confirmed to exist: {message}"
    );
    let teams = ok(
        &test,
        &acme,
        "team.list",
        json!({ "project_id": project["id"] }),
    )
    .await;
    assert_eq!(
        teams["items"].as_array().map(Vec::len),
        Some(1),
        "a listing of one organization's teams carries only its own"
    );
    test.drop().await;
}

/// The assignment `worker` holds for `issue`, as the queue carries it.
async fn assignment(
    test: &TestPlatform,
    org: &TestOrganization,
    worker: gremlet_core::id::WorkerId,
    issue: &Value,
) -> Value {
    let platform = &*test.platform;
    platform
        .orchestrate(org.id, &OneWorker(worker), platform.runs())
        .await
        .expect("the run is placed");
    let mut tenant = test
        .database()
        .begin_tenant(org.id.uuid())
        .await
        .expect("tenant");
    let runs = ok(test, org, "run.list", json!({ "issue": issue["id"] })).await;
    let run = runs["items"][0]["id"]
        .as_str()
        .expect("a run")
        .parse::<gremlet_core::id::RunId>()
        .expect("a run id");
    let outbox = tenant
        .worker_outbox(worker.uuid(), 50)
        .await
        .expect("the outbox");
    let assign = outbox
        .iter()
        .find(|row| row.kind == "assign" && row.run_id == Some(run.uuid()))
        .unwrap_or_else(|| panic!("no assignment for {}: {outbox:?}", issue["id"]));
    assign.payload.clone()
}

/// TEAM-20 test 3: a run is told each checkout's own level, and reads only when everything it
/// checks out is read.
#[tokio::test]
async fn team_20_a_run_is_told_each_checkouts_own_level_and_reads_only_when_everything_is_read() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let worker = test.online_worker(&org).await;
    ok(
        &test,
        &org,
        "organization_key.set",
        json!({ "harness": "codex", "api_key": "sk-test-not-a-real-key" }),
    )
    .await;
    let project = ok(
        &test,
        &org,
        "project.create",
        json!({ "name": "Gremlet", "key": "GRM",
            "repository": { "provider": "github", "remote_url": "https://github.com/acme/app",
                "github_repository_id": 42, "default_branch": "master" } }),
    )
    .await;
    let app = project["repositories"][0]["id"]
        .as_str()
        .expect("a repository")
        .to_owned();
    let docs = ok(
        &test,
        &org,
        "project_repository.add",
        json!({ "project_id": project["id"], "provider": "git",
            "remote_url": "https://git.example.com/acme/docs.git" }),
    )
    .await;
    let docs = docs["id"].as_str().expect("a repository").to_owned();
    let app_url = project["repositories"][0]["remote_url"]
        .as_str()
        .expect("a url")
        .to_owned();
    let docs_url = ok(
        &test,
        &org,
        "project_repository.list",
        json!({ "project_id": project["id"] }),
    )
    .await["items"]
        .as_array()
        .expect("repositories")
        .iter()
        .find(|repository| repository["id"] == json!(docs))
        .and_then(|repository| repository["remote_url"].as_str())
        .expect("a url")
        .to_owned();

    let mixed = ok(
        &test,
        &org,
        "team.create",
        json!({ "project_id": project["id"], "name": "Development", "harness": "codex",
            "repo_access": "read",
            "repositories": [{ "repository_id": app, "repo_access": "write" }],
            "lead": { "name": "Pip" } }),
    )
    .await;
    let issue = ok(
        &test,
        &org,
        "issue.create",
        json!({ "title": "Write the code", "project_id": project["id"],
            "assignee_team_id": mixed["id"] }),
    )
    .await;
    let assigned = assignment(&test, &org, worker.worker_id, &issue).await;
    let team = &assigned["team"];
    assert_eq!(
        team["repo_access"], "write",
        "a run that may commit to one repository is a writer run"
    );
    assert_eq!(
        team["repositories"][&app_url], "write",
        "the map names the repository it may commit to, by its remote URL"
    );
    assert_eq!(
        team["repositories"][&docs_url],
        Value::Null,
        "a repository it does not name takes the team's level"
    );
    let checked: Vec<&str> = assigned["workspace"]["repositories"]
        .as_array()
        .expect("checkouts")
        .iter()
        .map(|repository| repository["url"].as_str().expect("a url"))
        .collect();
    assert_eq!(
        checked,
        [app_url.as_str(), docs_url.as_str()],
        "both repositories are checked out: neither is at none"
    );

    let reading = ok(
        &test,
        &org,
        "team.create",
        json!({ "project_id": project["id"], "name": "Research", "harness": "codex",
            "repo_access": "read", "lead": { "name": "Wren" } }),
    )
    .await;
    let read_issue = ok(
        &test,
        &org,
        "issue.create",
        json!({ "title": "Read the code", "project_id": project["id"],
            "assignee_team_id": reading["id"] }),
    )
    .await;
    let assigned = assignment(&test, &org, worker.worker_id, &read_issue).await;
    assert_eq!(
        assigned["team"]["repo_access"], "read",
        "a run whose checkouts are all read is a reader run"
    );

    let closing = ok(
        &test,
        &org,
        "team.create",
        json!({ "project_id": project["id"], "name": "Docs", "harness": "codex",
            "repo_access": "read",
            "repositories": [{ "repository_id": docs, "repo_access": "none" }],
            "lead": { "name": "Quill" } }),
    )
    .await;
    let closing_issue = ok(
        &test,
        &org,
        "issue.create",
        json!({ "title": "Write the notes", "project_id": project["id"],
            "assignee_team_id": closing["id"] }),
    )
    .await;
    let assigned = assignment(&test, &org, worker.worker_id, &closing_issue).await;
    let checked: Vec<&str> = assigned["workspace"]["repositories"]
        .as_array()
        .expect("checkouts")
        .iter()
        .map(|repository| repository["url"].as_str().expect("a url"))
        .collect();
    assert_eq!(
        checked,
        [app_url.as_str()],
        "a repository at none is absent from the checkouts"
    );
    test.drop().await;
}
