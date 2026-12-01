//! Issues through the operation registry (stories US-12, US-14, and US-21; their end-to-end
//! parts wait for the orchestrator and the run frames).

use gremlet_core::ErrorCode;
use gremlet_core::id::{MemberId, UserId};
use gremlet_core::model::{Role, Via};
use gremlet_core::principal::Principal;
use gremlet_ops::testing::{TestOrganization, TestPlatform};
use serde_json::{Value, json};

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

/// A second person in the organization, as an ordinary member.
async fn member(test: &TestPlatform, org: &TestOrganization, name: &str) -> Principal {
    let Principal::Member { org_id, .. } = org.principal;
    let (user_id, member_id) = (UserId::new(), MemberId::new());
    let system = test.database().system();
    system
        .create_user(user_id.uuid(), &format!("{name}@example.com"), name, None)
        .await
        .expect("user");
    system
        .add_member(member_id.uuid(), org_id.uuid(), user_id.uuid(), "member")
        .await
        .expect("member");
    Principal::Member {
        org_id,
        member_id,
        user_id,
        role: Role::Member,
    }
}

fn member_id(principal: &Principal) -> String {
    let Principal::Member { member_id, .. } = principal;
    member_id.to_string()
}

fn keys(page: &Value) -> Vec<&str> {
    page["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|issue| issue["key"].as_str().expect("key"))
        .collect()
}

fn lead(name: &str) -> Value {
    json!({ "name": name })
}

/// ISS-1, ISS-4: each project numbers its own issues, an issue assigned to a team belongs to
/// the team's project, and a moved issue is still found by its old key.
#[tokio::test]
async fn keys_are_per_project_and_survive_a_move_and_a_new_prefix() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let first = ok(
        &test,
        &org,
        "issue.create",
        json!({ "title": "In the default project" }),
    )
    .await;
    assert_eq!(
        first["key"], "ACM-1",
        "the organization's prefix is its first project's key"
    );

    let grm = ok(
        &test,
        &org,
        "project.create",
        json!({ "name": "Gremlet", "key": "GRM" }),
    )
    .await;
    refused(
        &test,
        &org,
        "issue.create",
        json!({ "title": "Which project?" }),
        ErrorCode::InvalidInput,
    )
    .await;
    let in_grm = ok(
        &test,
        &org,
        "issue.create",
        json!({ "title": "Two", "project_id": grm["id"] }),
    )
    .await;
    assert_eq!(in_grm["key"], "GRM-1");
    assert_eq!(in_grm["project_id"], grm["id"]);

    let team = ok(
        &test,
        &org,
        "team.create",
        json!({ "project_id": grm["id"], "name": "Development", "harness": "codex", "lead": lead("Pip") }),
    )
    .await;
    let assigned = ok(
        &test,
        &org,
        "issue.create",
        json!({ "title": "For the team", "assignee_team_id": team["id"] }),
    )
    .await;
    assert_eq!(
        assigned["key"], "GRM-2",
        "an issue for a team takes the team's project"
    );
    assert_eq!(assigned["assignee_team_id"], team["id"]);
    refused(
        &test,
        &org,
        "issue.create",
        json!({ "title": "x", "assignee_team_id": team["id"], "project_id": first["project_id"] }),
        ErrorCode::InvalidInput,
    )
    .await;
    refused(
        &test,
        &org,
        "issue.create",
        json!({ "title": "x", "project_id": grm["id"], "assignee_team_id": team["id"],
            "assignee_member_id": member_id(&org.principal) }),
        ErrorCode::InvalidInput,
    )
    .await;

    let by_key = ok(&test, &org, "issue.get", json!({ "issue": "grm-2" })).await;
    assert_eq!(by_key["id"], assigned["id"]);
    refused(
        &test,
        &org,
        "issue.get",
        json!({ "issue": "GRM-99" }),
        ErrorCode::NotFound,
    )
    .await;
    refused(
        &test,
        &org,
        "issue.get",
        json!({ "issue": "nonsense" }),
        ErrorCode::InvalidInput,
    )
    .await;

    refused(
        &test,
        &org,
        "issue.assign",
        json!({ "issue": "ACM-1", "team_id": team["id"] }),
        ErrorCode::Conflict,
    )
    .await;
    let moved = ok(
        &test,
        &org,
        "issue.move",
        json!({ "issue": "ACM-1", "project_id": grm["id"] }),
    )
    .await;
    assert_eq!(moved["key"], "GRM-3");
    assert_eq!(moved["id"], first["id"]);
    let old_key = ok(&test, &org, "issue.get", json!({ "issue": "ACM-1" })).await;
    assert_eq!(old_key["id"], first["id"]);
    assert_eq!(
        old_key["key"], "GRM-3",
        "the old key redirects to the current one"
    );
    refused(
        &test,
        &org,
        "issue.move",
        json!({ "issue": "GRM-3", "project_id": grm["id"] }),
        ErrorCode::InvalidInput,
    )
    .await;

    let team_issue = ok(
        &test,
        &org,
        "issue.move",
        json!({ "issue": "GRM-2", "project_id": first["project_id"] }),
    )
    .await;
    assert_eq!(team_issue["key"], "ACM-2");
    assert_eq!(
        team_issue["assignee_team_id"],
        Value::Null,
        "a team works in its own project"
    );

    ok(
        &test,
        &org,
        "project.update",
        json!({ "project_id": grm["id"], "key": "GREM" }),
    )
    .await;
    let renamed = ok(&test, &org, "issue.get", json!({ "issue": "GRM-1" })).await;
    assert_eq!(
        renamed["key"], "GREM-1",
        "a former prefix still finds the issue"
    );

    let archived_target = ok(
        &test,
        &org,
        "project.create",
        json!({ "name": "Old", "key": "OLD" }),
    )
    .await;
    ok(
        &test,
        &org,
        "project.archive",
        json!({ "project_id": archived_target["id"] }),
    )
    .await;
    refused(
        &test,
        &org,
        "issue.create",
        json!({ "title": "x", "project_id": archived_target["id"] }),
        ErrorCode::Conflict,
    )
    .await;
    test.drop().await;
}

/// ISS-1, ISS-5, ISS-6: fields, labels, relations, sub-issues, and one assignee at a time.
#[tokio::test]
async fn fields_labels_relations_and_sub_issues() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let parent = ok(
        &test,
        &org,
        "issue.create",
        json!({ "title": "Parent", "description": "Details.", "priority": "high", "due_date": "2027-01-15",
            "labels": ["Backend", "backend", "bug"] }),
    )
    .await;
    assert_eq!(parent["labels"], json!(["Backend", "bug"]));
    assert_eq!(parent["due_date"], "2027-01-15");
    assert_eq!(parent["status_type"], "open");
    refused(
        &test,
        &org,
        "issue.create",
        json!({ "title": "x", "due_date": "15/01/2027" }),
        ErrorCode::InvalidInput,
    )
    .await;
    refused(
        &test,
        &org,
        "issue.create",
        json!({ "title": "x", "due_date": "2027-02-30" }),
        ErrorCode::InvalidInput,
    )
    .await;

    let child = ok(
        &test,
        &org,
        "issue.create",
        json!({ "title": "Child", "parent_issue": "ACM-1" }),
    )
    .await;
    assert_eq!(child["parent_issue_id"], parent["id"]);
    let message = refused(
        &test,
        &org,
        "issue.update",
        json!({ "issue": "ACM-1", "parent_issue": "ACM-2" }),
        ErrorCode::Conflict,
    )
    .await;
    assert!(message.contains("sub-issue"), "{message}");
    refused(
        &test,
        &org,
        "issue.update",
        json!({ "issue": "ACM-1", "parent_issue": "ACM-1" }),
        ErrorCode::Conflict,
    )
    .await;
    let subs = ok(
        &test,
        &org,
        "issue.list",
        json!({ "parent_issue": "ACM-1" }),
    )
    .await;
    assert_eq!(keys(&subs), ["ACM-2"]);

    let updated = ok(
        &test,
        &org,
        "issue.update",
        json!({ "issue": "ACM-1", "title": "Renamed", "due_date": null, "labels": ["bug"], "status": "in_progress" }),
    )
    .await;
    assert_eq!(updated["title"], "Renamed");
    assert_eq!(updated["due_date"], Value::Null);
    assert_eq!(updated["labels"], json!(["bug"]));
    assert_eq!(updated["priority"], "high", "a field left out stays");
    let labels = ok(&test, &org, "label.list", json!({})).await;
    assert_eq!(labels["items"], json!(["Backend", "bug"]));

    let closed = ok(
        &test,
        &org,
        "issue.update",
        json!({ "issue": "ACM-1", "status": "done" }),
    )
    .await;
    assert_eq!(closed["status_type"], "closed");
    assert!(closed["closed_at"].is_string());
    let reopened = ok(
        &test,
        &org,
        "issue.update",
        json!({ "issue": "ACM-1", "status": "todo" }),
    )
    .await;
    assert_eq!(reopened["closed_at"], Value::Null);

    let blocked = ok(
        &test,
        &org,
        "issue_relation.add",
        json!({ "issue": "ACM-1", "related_issue": "ACM-2", "kind": "blocks" }),
    )
    .await;
    assert_eq!(
        blocked["relations"],
        json!([{ "kind": "blocks", "issue_id": child["id"], "key": "ACM-2" }])
    );
    let other_side = ok(&test, &org, "issue.get", json!({ "issue": "ACM-2" })).await;
    assert_eq!(other_side["relations"][0]["kind"], "blocked_by");
    ok(
        &test,
        &org,
        "issue_relation.add",
        json!({ "issue": "ACM-2", "related_issue": "ACM-1", "kind": "relates" }),
    )
    .await;
    let both = ok(&test, &org, "issue.get", json!({ "issue": "ACM-1" })).await;
    assert_eq!(both["relations"].as_array().map(Vec::len), Some(2));
    refused(
        &test,
        &org,
        "issue_relation.add",
        json!({ "issue": "ACM-1", "related_issue": "ACM-1", "kind": "blocks" }),
        ErrorCode::InvalidInput,
    )
    .await;
    ok(
        &test,
        &org,
        "issue_relation.remove",
        json!({ "issue": "ACM-1", "related_issue": "ACM-2", "kind": "relates" }),
    )
    .await;
    refused(
        &test,
        &org,
        "issue_relation.remove",
        json!({ "issue": "ACM-1", "related_issue": "ACM-2", "kind": "relates" }),
        ErrorCode::NotFound,
    )
    .await;

    let Principal::Member { member_id: me, .. } = org.principal;
    let to_member = ok(
        &test,
        &org,
        "issue.assign",
        json!({ "issue": "ACM-1", "member_id": me.to_string() }),
    )
    .await;
    assert_eq!(to_member["assignee_member_id"], json!(me.to_string()));
    let project = ok(
        &test,
        &org,
        "project.get",
        json!({ "project_id": parent["project_id"] }),
    )
    .await;
    let team = ok(
        &test,
        &org,
        "team.create",
        json!({ "project_id": project["id"], "name": "Dev", "harness": "codex", "lead": lead("Pip") }),
    )
    .await;
    let to_team = ok(
        &test,
        &org,
        "issue.assign",
        json!({ "issue": "ACM-1", "team_id": team["id"] }),
    )
    .await;
    assert_eq!(to_team["assignee_team_id"], team["id"]);
    assert_eq!(
        to_team["assignee_member_id"],
        Value::Null,
        "one assignee at a time"
    );
    refused(
        &test,
        &org,
        "issue.assign",
        json!({ "issue": "ACM-1", "team_id": team["id"], "member_id": me.to_string() }),
        ErrorCode::InvalidInput,
    )
    .await;
    ok(
        &test,
        &org,
        "team.archive",
        json!({ "team_id": team["id"] }),
    )
    .await;
    refused(
        &test,
        &org,
        "issue.assign",
        json!({ "issue": "ACM-2", "team_id": team["id"] }),
        ErrorCode::Conflict,
    )
    .await;
    let unassigned = ok(&test, &org, "issue.assign", json!({ "issue": "ACM-1" })).await;
    assert_eq!(unassigned["assignee_team_id"], Value::Null);
    test.drop().await;
}

/// US-21 test 3: list views per team, project, and member, with filters, showing statuses with
/// their open or closed type.
#[tokio::test]
async fn us_21_3_lists_filter_by_team_project_member_status_type_and_label() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let other = ok(
        &test,
        &org,
        "project.create",
        json!({ "name": "Other", "key": "OTH" }),
    )
    .await;
    let team = ok(
        &test,
        &org,
        "team.create",
        json!({ "project_id": other["id"], "name": "Dev", "harness": "codex", "lead": lead("Pip") }),
    )
    .await;
    let me = member_id(&org.principal);
    for input in [
        json!({ "title": "a", "status": "backlog", "labels": ["x"] }),
        json!({ "title": "b", "status": "done", "priority": "urgent" }),
        json!({ "title": "c", "status": "canceled", "assignee_member_id": me }),
        json!({ "title": "d", "status": "needs_you", "project_id": other["id"], "assignee_team_id": team["id"] }),
    ] {
        ok(&test, &org, "issue.create", {
            let mut input = input;
            if input.get("project_id").is_none() {
                let default = ok(&test, &org, "project.list", json!({})).await;
                let acm = default["items"]
                    .as_array()
                    .expect("items")
                    .iter()
                    .find(|p| p["key"] == "ACM")
                    .expect("the default project");
                input["project_id"] = acm["id"].clone();
            }
            input
        })
        .await;
    }
    let open = ok(&test, &org, "issue.list", json!({ "status_type": "open" })).await;
    assert_eq!(keys(&open), ["OTH-1", "ACM-1"]);
    assert_eq!(open["items"][0]["status_type"], "open");
    let closed = ok(
        &test,
        &org,
        "issue.list",
        json!({ "status_type": "closed" }),
    )
    .await;
    assert_eq!(keys(&closed), ["ACM-3", "ACM-2"]);
    assert_eq!(closed["items"][0]["status_type"], "closed");
    let one = ok(&test, &org, "issue.list", json!({ "status": "done" })).await;
    assert_eq!(keys(&one), ["ACM-2"]);
    let project = ok(
        &test,
        &org,
        "issue.list",
        json!({ "project_id": other["id"] }),
    )
    .await;
    assert_eq!(keys(&project), ["OTH-1"]);
    let by_team = ok(
        &test,
        &org,
        "issue.list",
        json!({ "assignee_team_id": team["id"] }),
    )
    .await;
    assert_eq!(keys(&by_team), ["OTH-1"]);
    let by_member = ok(
        &test,
        &org,
        "issue.list",
        json!({ "assignee_member_id": me }),
    )
    .await;
    assert_eq!(keys(&by_member), ["ACM-3"]);
    let by_label = ok(&test, &org, "issue.list", json!({ "label": "X" })).await;
    assert_eq!(keys(&by_label), ["ACM-1"]);
    let urgent = ok(&test, &org, "issue.list", json!({ "priority": "urgent" })).await;
    assert_eq!(keys(&urgent), ["ACM-2"]);
    let responsible = ok(
        &test,
        &org,
        "issue.list",
        json!({ "responsible_member_id": me, "limit": 2 }),
    )
    .await;
    assert_eq!(keys(&responsible), ["OTH-1", "ACM-3"]);
    let rest = ok(
        &test,
        &org,
        "issue.list",
        json!({ "responsible_member_id": me, "limit": 2, "cursor": responsible["next_cursor"] }),
    )
    .await;
    assert_eq!(keys(&rest), ["ACM-2", "ACM-1"]);
    assert_eq!(rest["next_cursor"], Value::Null);
    test.drop().await;
}

/// US-14 tests 3 and 4, and the pending strip of test 1: authors, mentions, client keys, and
/// "too late" for a message a run already took.
#[tokio::test]
async fn us_14_comments_have_authors_mentions_client_keys_and_a_pending_window() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let bea = member(&test, &org, "bea").await;
    let issue = ok(&test, &org, "issue.create", json!({ "title": "Talk" })).await;
    let me = member_id(&org.principal);

    let first = ok(
        &test,
        &org,
        "comment.add",
        json!({ "issue": "ACM-1", "body": "Please look at this.", "mentions": [member_id(&bea), member_id(&bea)],
            "client_key": "key-1", "delivery": "steer" }),
    )
    .await;
    assert_eq!(first["duplicate"], false);
    assert_eq!(first["comment"]["author_member_id"], json!(me));
    assert_eq!(first["comment"]["delivery"], "steer");
    assert_eq!(first["comment"]["delivery_state"], "pending");
    assert_eq!(first["comment"]["mentions"], json!([member_id(&bea)]));
    let again = ok(
        &test,
        &org,
        "comment.add",
        json!({ "issue": "ACM-1", "body": "Please look at this.", "client_key": "key-1" }),
    )
    .await;
    assert_eq!(again["duplicate"], true);
    assert_eq!(again["comment"]["id"], first["comment"]["id"]);
    let replay = ok(
        &test,
        &org,
        "comment.add",
        json!({ "issue": "ACM-1", "body": "Other text", "client_key": "key-1" }),
    )
    .await;
    assert_eq!(replay["duplicate"], true);
    assert_eq!(
        replay["comment"]["body"], "Please look at this.",
        "the first result wins"
    );
    let other_issue = ok(&test, &org, "issue.create", json!({ "title": "Another" })).await;
    refused(
        &test,
        &org,
        "comment.add",
        json!({ "issue": other_issue["key"], "body": "x", "client_key": "key-1" }),
        ErrorCode::Conflict,
    )
    .await;
    refused(
        &test,
        &org,
        "comment.add",
        json!({ "issue": "ACM-1", "body": "  " }),
        ErrorCode::InvalidInput,
    )
    .await;
    refused(
        &test,
        &org,
        "comment.add",
        json!({ "issue": "ACM-1", "body": "x", "mentions": ["mem_019ad6a0c3e47b2a9f1d5e8c4b7a6d99"] }),
        ErrorCode::NotFound,
    )
    .await;

    let reply = call(
        &test,
        &bea,
        "comment.add",
        json!({ "issue": "ACM-1", "body": "On it." }),
    )
    .await
    .expect("bea comments");
    assert_eq!(reply["comment"]["author_member_id"], json!(member_id(&bea)));
    let page = ok(
        &test,
        &org,
        "comment.list",
        json!({ "issue": "ACM-1", "limit": 1 }),
    )
    .await;
    assert_eq!(page["items"][0]["body"], "Please look at this.");
    let rest = ok(
        &test,
        &org,
        "comment.list",
        json!({ "issue": "ACM-1", "cursor": page["next_cursor"] }),
    )
    .await;
    assert_eq!(rest["items"][0]["body"], "On it.");

    let edited = ok(
        &test,
        &org,
        "comment.update",
        json!({ "comment_id": first["comment"]["id"], "body": "Please look at this today.", "delivery": "interrupt" }),
    )
    .await;
    assert_eq!(edited["body"], "Please look at this today.");
    assert_eq!(edited["delivery"], "interrupt");
    assert!(edited["edited_at"].is_string());
    let forbidden = call(
        &test,
        &bea,
        "comment.update",
        json!({ "comment_id": first["comment"]["id"], "body": "Mine now" }),
    )
    .await
    .expect_err("only the author edits");
    assert_eq!(forbidden.code, ErrorCode::Forbidden);

    sqlx::query("UPDATE comment SET delivery_state = 'delivered'")
        .execute(test.database().pool())
        .await
        .expect("a run took the comments");
    let late = refused(
        &test,
        &org,
        "comment.update",
        json!({ "comment_id": first["comment"]["id"], "body": "Too late" }),
        ErrorCode::Conflict,
    )
    .await;
    assert!(late.contains("too late"), "{late}");
    refused(
        &test,
        &org,
        "comment.cancel",
        json!({ "comment_id": first["comment"]["id"] }),
        ErrorCode::Conflict,
    )
    .await;

    let pending = ok(
        &test,
        &org,
        "comment.add",
        json!({ "issue": "ACM-1", "body": "Never mind" }),
    )
    .await;
    let canceled = ok(
        &test,
        &org,
        "comment.cancel",
        json!({ "comment_id": pending["comment"]["id"] }),
    )
    .await;
    assert_eq!(canceled["delivery_state"], "canceled");
    refused(
        &test,
        &org,
        "comment.update",
        json!({ "comment_id": pending["comment"]["id"], "body": "Back" }),
        ErrorCode::Conflict,
    )
    .await;

    ok(
        &test,
        &org,
        "issue.update",
        json!({ "issue": "ACM-1", "status": "done" }),
    )
    .await;
    ok(
        &test,
        &org,
        "comment.add",
        json!({ "issue": "ACM-1", "body": "One more thing." }),
    )
    .await;
    let reopened = ok(&test, &org, "issue.get", json!({ "issue": issue["key"] })).await;
    assert_eq!(
        reopened["status"], "todo",
        "a person's comment reopens a closed issue"
    );
    assert_eq!(reopened["closed_at"], Value::Null);
    test.drop().await;
}

/// US-21 test 1 (the read-state half): unread and mention counts are per member and the same
/// in every client; the inbox filter lists issues with unread comments.
#[tokio::test]
async fn us_21_1_read_state_is_per_member() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let bea = member(&test, &org, "bea").await;
    ok(&test, &org, "issue.create", json!({ "title": "Quiet" })).await;
    ok(&test, &org, "issue.create", json!({ "title": "Busy" })).await;
    ok(
        &test,
        &org,
        "comment.add",
        json!({ "issue": "ACM-2", "body": "Bea, look.", "mentions": [member_id(&bea)] }),
    )
    .await;
    ok(
        &test,
        &org,
        "comment.add",
        json!({ "issue": "ACM-2", "body": "And again." }),
    )
    .await;

    let for_bea = call(&test, &bea, "issue.get", json!({ "issue": "ACM-2" }))
        .await
        .expect("get");
    assert_eq!(for_bea["unread_comments"], 2);
    assert_eq!(for_bea["unread_mentions"], 1);
    let for_me = ok(&test, &org, "issue.get", json!({ "issue": "ACM-2" })).await;
    assert_eq!(
        for_me["unread_comments"], 0,
        "a member's own comments are never unread"
    );
    let unread = call(&test, &bea, "issue.list", json!({ "unread": true }))
        .await
        .expect("list");
    assert_eq!(keys(&unread), ["ACM-2"]);

    call(&test, &bea, "issue.mark_read", json!({ "issue": "ACM-2" }))
        .await
        .expect("mark read");
    let after = call(&test, &bea, "issue.get", json!({ "issue": "ACM-2" }))
        .await
        .expect("get");
    assert_eq!(
        (
            after["unread_comments"].clone(),
            after["unread_mentions"].clone()
        ),
        (json!(0), json!(0))
    );
    let none = call(&test, &bea, "issue.list", json!({ "unread": true }))
        .await
        .expect("list");
    assert_eq!(keys(&none), Vec::<&str>::new());

    ok(
        &test,
        &org,
        "comment.add",
        json!({ "issue": "ACM-2", "body": "New news." }),
    )
    .await;
    let again = call(&test, &bea, "issue.get", json!({ "issue": "ACM-2" }))
        .await
        .expect("get");
    assert_eq!(again["unread_comments"], 1);
    let mine = ok(&test, &org, "issue.list", json!({ "unread": true })).await;
    assert_eq!(
        keys(&mine),
        Vec::<&str>::new(),
        "bea's reading does not change mine"
    );
    test.drop().await;
}

/// A private project hides its issues and their comments from members.
#[tokio::test]
async fn issues_of_a_private_project_are_hidden_from_members() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let bea = member(&test, &org, "bea").await;
    let private = ok(
        &test,
        &org,
        "project.create",
        json!({ "name": "Closed", "key": "SHUT", "visibility": "private" }),
    )
    .await;
    let issue = ok(
        &test,
        &org,
        "issue.create",
        json!({ "title": "Secret", "project_id": private["id"] }),
    )
    .await;
    for (name, input) in [
        ("issue.get", json!({ "issue": "SHUT-1" })),
        ("comment.list", json!({ "issue": "SHUT-1" })),
        ("comment.add", json!({ "issue": "SHUT-1", "body": "hi" })),
        (
            "issue.update",
            json!({ "issue": "SHUT-1", "title": "Mine" }),
        ),
    ] {
        let error = call(&test, &bea, name, input).await.expect_err(name);
        assert_eq!(error.code, ErrorCode::NotFound, "{name}");
    }
    let list = call(&test, &bea, "issue.list", json!({}))
        .await
        .expect("list");
    assert_eq!(keys(&list), Vec::<&str>::new());
    let admin_list = ok(&test, &org, "issue.list", json!({})).await;
    assert_eq!(keys(&admin_list), [issue["key"].as_str().expect("key")]);
    test.drop().await;
}
