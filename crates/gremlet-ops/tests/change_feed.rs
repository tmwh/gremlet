//! The change feed's horizon (architecture section 11.3, ADR-0040): a transaction still
//! running in this database holds the feed back, so nothing is released out of order, and a
//! transaction running in another database on the same server does not.

use std::time::{Duration, Instant};

use gremlet_core::id::{IssueId, RunId};
use gremlet_core::model::{ClientKind, Role, Via};
use gremlet_core::principal::Principal;
use gremlet_ops::AcceptInvitationInput;
use gremlet_ops::runs::ToolCallRequest;
use gremlet_ops::testing::{OneWorker, TestOrganization, TestPlatform};
use serde_json::{Value, json};
use sqlx::{Connection, PgConnection};

/// A connection holding a transaction open with an id assigned, until it is dropped or
/// committed.
async fn held_transaction(url: &str) -> PgConnection {
    let mut connection = PgConnection::connect(url).await.expect("a connection");
    sqlx::query("BEGIN")
        .execute(&mut connection)
        .await
        .expect("begin");
    sqlx::query("SELECT pg_current_xact_id()")
        .execute(&mut connection)
        .await
        .expect("a transaction id");
    connection
}

/// The feed a moment after a write. A row is released once no earlier transaction of this
/// database can still write before it, so it can arrive just after the read that follows the
/// write. The deadline is a hang, not a tolerance: what comes back at the deadline is exactly
/// what the caller's own assertion then judges.
macro_rules! settled {
    ($read:expr, $done:expr) => {{
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let value = $read.await;
            if $done(&value) || Instant::now() >= deadline {
                break value;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }};
}

async fn create_issue(test: &TestPlatform, org: &TestOrganization, title: &str) -> String {
    let issue = test
        .platform
        .call(
            org.principal.clone(),
            Via::Api,
            "issue.create",
            json!({ "title": title }),
        )
        .await
        .expect("issue.create");
    issue["id"].as_str().expect("an id").to_owned()
}

async fn released(test: &TestPlatform, org: &TestOrganization, after: i64) -> Vec<String> {
    test.platform
        .feed(&org.principal, after)
        .await
        .expect("the feed")
        .changes
        .into_iter()
        .filter(|change| change.change.entity_type == "issue")
        .map(|change| change.change.entity_id)
        .collect()
}

#[tokio::test]
async fn a_transaction_open_in_another_database_does_not_hold_the_feed_back() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("alpha", "ALP").await;
    let elsewhere = std::env::var("DATABASE_URL").expect("DATABASE_URL is set");
    let held = held_transaction(&elsewhere).await;
    let start = test
        .platform
        .feed_start(&org.principal, None)
        .await
        .expect("a start");

    let issue = create_issue(&test, &org, "Released").await;
    let rows = settled!(released(&test, &org, start.position), |rows| rows
        == std::slice::from_ref(&issue));
    assert_eq!(
        rows,
        [issue],
        "a transaction of another database cannot write this feed, so it does not delay it"
    );
    drop(held);
    test.drop().await;
}

#[tokio::test]
async fn a_transaction_open_in_this_database_holds_the_feed_back_until_it_ends() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("alpha", "ALP").await;
    let start = test
        .platform
        .feed_start(&org.principal, None)
        .await
        .expect("a start");
    let held = held_transaction(&test.database_url()).await;

    let issue = create_issue(&test, &org, "Held back").await;
    assert_eq!(
        released(&test, &org, start.position).await,
        Vec::<String>::new(),
        "an older transaction of this database may still write a change before it"
    );
    held.close().await.expect("the held transaction ends");
    let rows = settled!(released(&test, &org, start.position), |rows| rows
        == std::slice::from_ref(&issue));
    assert_eq!(rows, [issue]);
    test.drop().await;
}

/// A member of the organization with a role, made by an invitation as people are.
async fn colleague(
    test: &TestPlatform,
    org: &TestOrganization,
    name: &str,
    role: Role,
) -> Principal {
    let created = call(
        test,
        &org.principal,
        "invitation.create",
        json!({ "role": role.as_str() }),
    )
    .await;
    let email = format!("{name}@example.com");
    let signed_in = test
        .platform
        .accept_invitation(
            AcceptInvitationInput {
                token: created["token"].as_str().expect("a token").to_owned(),
                email: email.clone(),
                name: Some(name.to_owned()),
                password: "a long password 1".to_owned(),
                client: ClientKind::Cli,
                client_name: None,
            },
            "198.51.100.7",
        )
        .await
        .expect("accepted")
        .signed_in;
    let membership = signed_in
        .organizations
        .iter()
        .find(|membership| membership.id == org.id)
        .expect("a membership");
    Principal::Member {
        org_id: org.id,
        member_id: membership.member_id,
        user_id: signed_in.user.id,
        role: membership.role,
    }
}

/// What a reader receives from the feed after a position: each change as type and id.
async fn received(test: &TestPlatform, reader: &Principal, after: i64) -> Vec<(String, String)> {
    test.platform
        .feed(reader, after)
        .await
        .expect("the feed")
        .changes
        .into_iter()
        .map(|change| (change.change.entity_type, change.change.entity_id))
        .collect()
}

/// What a reader receives after a position, once the feed has caught up: a read comes back short
/// while a transaction that started before it is still open, because the feed releases a change
/// only past the oldest transaction in flight (architecture section 11.3). The change is never
/// lost, so the read is repeated to a deadline rather than taken once.
async fn settled(
    test: &TestPlatform,
    reader: &Principal,
    after: i64,
    wanted: impl Fn(&[(String, String)]) -> bool,
) -> Vec<(String, String)> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let got = received(test, reader, after).await;
        if wanted(&got) || std::time::Instant::now() >= deadline {
            return got;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

async fn call(test: &TestPlatform, who: &Principal, name: &str, input: Value) -> Value {
    test.platform
        .call(who.clone(), Via::Api, name, input)
        .await
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn id(value: &Value) -> String {
    value["id"].as_str().expect("an id").to_owned()
}

/// the feed applies each entity's read rule. A member without access to a private
/// project receives none of its changes, and a grant given or taken away changes what the
/// next read carries.
#[tokio::test]
async fn a_member_receives_no_change_of_a_private_project_they_cannot_see() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("alpha", "ALP").await;
    let owner = org.principal.clone();
    let member = colleague(&test, &org, "dana", Role::Member).await;
    let start = test
        .platform
        .feed_start(&owner, None)
        .await
        .expect("a start")
        .position;

    let open = call(
        &test,
        &owner,
        "project.create",
        json!({ "name": "Open", "key": "OPEN" }),
    )
    .await;
    let closed = call(
        &test,
        &owner,
        "project.create",
        json!({ "name": "Closed", "key": "SHUT", "visibility": "private" }),
    )
    .await;
    let team = call(
        &test,
        &owner,
        "team.create",
        json!({ "project_id": closed["id"], "name": "Quiet", "harness": "codex",
            "lead": { "name": "Hush" } }),
    )
    .await;
    let seen = call(
        &test,
        &owner,
        "issue.create",
        json!({ "title": "Open work", "project_id": open["id"] }),
    )
    .await;
    let hidden = call(
        &test,
        &owner,
        "issue.create",
        json!({ "title": "Closed work", "project_id": closed["id"] }),
    )
    .await;
    let comment = call(
        &test,
        &owner,
        "comment.add",
        json!({ "issue": hidden["id"], "body": "closed-comment-marker" }),
    )
    .await["comment"]
        .clone();

    let private_ids = [id(&closed), id(&team), id(&hidden), id(&comment)];
    let everything = settled(&test, &owner, start, |got| {
        private_ids
            .iter()
            .all(|wanted| got.iter().any(|(_, entity)| entity == wanted))
    })
    .await;
    for private in &private_ids {
        assert!(
            everything.iter().any(|(_, entity)| entity == private),
            "the owner receives {private}: {everything:?}"
        );
    }
    let visible = [id(&open), id(&seen)];
    let members = settled(&test, &member, start, |got| {
        visible
            .iter()
            .all(|wanted| got.iter().any(|(_, entity)| entity == wanted))
    })
    .await;
    for private in &private_ids {
        assert!(
            !members.iter().any(|(_, entity)| entity == private),
            "a member outside the project receives nothing of {private}: {members:?}"
        );
    }
    for visible in &visible {
        assert!(
            members.iter().any(|(_, entity)| entity == visible),
            "{visible}"
        );
    }

    let grant = json!({ "project_id": closed["id"], "member_id": member.member_id() });
    call(&test, &owner, "access_grant.add", grant.clone()).await;
    let granted = settled(&test, &member, start, |got| {
        private_ids
            .iter()
            .all(|wanted| got.iter().any(|(_, entity)| entity == wanted))
    })
    .await;
    for private in &private_ids {
        assert!(
            granted.iter().any(|(_, entity)| entity == private),
            "after the grant the next read carries {private}"
        );
    }
    call(&test, &owner, "access_grant.remove", grant).await;
    let lost = settled_removals(
        &test,
        &member,
        start,
        &[("project".to_owned(), id(&closed))],
    )
    .await;
    let removed: Vec<_> = received(&test, &member, start)
        .await
        .into_iter()
        .filter(|change| !lost.contains(change))
        .collect();
    for private in &private_ids {
        assert!(
            !removed.iter().any(|(_, entity)| entity == private),
            "after the grant is taken away the next read leaves out {private}"
        );
    }
    assert_eq!(
        lost,
        [("project".to_owned(), id(&closed))],
        "only the project's removal, by its id"
    );
    test.drop().await;
}

/// entities only owners and admins may read, such as enrollment tokens and
/// invitations, reach owners and admins only.
#[tokio::test]
async fn admin_only_changes_reach_owners_and_admins_only() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("alpha", "ALP").await;
    let owner = org.principal.clone();
    let admin = colleague(&test, &org, "ada", Role::Admin).await;
    let member = colleague(&test, &org, "dana", Role::Member).await;
    let start = test
        .platform
        .feed_start(&owner, None)
        .await
        .expect("a start")
        .position;

    let token = call(
        &test,
        &owner,
        "enrollment_token.create",
        json!({ "description": "build servers" }),
    )
    .await;
    let invitation = call(
        &test,
        &owner,
        "invitation.create",
        json!({ "role": "member" }),
    )
    .await;
    let issue = call(&test, &owner, "issue.create", json!({ "title": "Shared" })).await;
    let admin_only = [
        ("enrollment_token", id(&token["enrollment_token"])),
        ("invitation", id(&invitation["invitation"])),
    ];
    for reader in [&owner, &admin] {
        let changes = received(&test, reader, start).await;
        for (kind, entity) in &admin_only {
            assert!(
                changes
                    .iter()
                    .any(|change| change == &((*kind).to_owned(), entity.clone())),
                "{kind} reaches {:?}: {changes:?}",
                reader.role()
            );
        }
    }
    let changes = received(&test, &member, start).await;
    for (kind, _) in &admin_only {
        assert!(
            !changes.iter().any(|(entity_type, _)| entity_type == kind),
            "no {kind} reaches a member: {changes:?}"
        );
    }
    assert!(changes.iter().any(|(_, entity)| *entity == id(&issue)));
    test.drop().await;
}

/// Who a kind of change reaches, by the API's read rule for its entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reach {
    /// What every member reads, such as workers, members, and templates.
    Everyone,
    /// What only owners and admins read.
    Managers,
    /// What only the member it belongs to reads.
    ItsMember,
    /// Whoever sees its project, team, or issue; a secret, rule, budget, hold, or policy by
    /// its scope.
    WhoSeesIt,
}

/// Every kind of change the platform writes, with who it reaches. A kind missing here fails
/// `every_kind_of_change_reaches_only_who_may_read_it`, so a new kind is classified when it
/// is added.
const KINDS: &[(&str, Reach)] = &[
    ("access_grant", Reach::WhoSeesIt),
    ("account_acknowledgement", Reach::Everyone),
    ("agent", Reach::WhoSeesIt),
    ("approval", Reach::WhoSeesIt),
    ("ask", Reach::WhoSeesIt),
    ("attachment", Reach::WhoSeesIt),
    ("budget", Reach::WhoSeesIt),
    ("comment", Reach::WhoSeesIt),
    ("deliverable", Reach::WhoSeesIt),
    ("enrollment_token", Reach::Managers),
    ("gate_policy", Reach::WhoSeesIt),
    ("github_setup", Reach::ItsMember),
    ("harness_account", Reach::Everyone),
    ("hire_request", Reach::WhoSeesIt),
    ("hiring_policy", Reach::WhoSeesIt),
    ("hold", Reach::WhoSeesIt),
    ("invitation", Reach::Managers),
    ("api_token", Reach::ItsMember),
    ("authorization_request", Reach::ItsMember),
    ("device_request", Reach::ItsMember),
    ("drive_file", Reach::WhoSeesIt),
    ("member_credentials", Reach::ItsMember),
    ("notification", Reach::ItsMember),
    ("notification_count", Reach::ItsMember),
    ("notification_rules", Reach::ItsMember),
    ("oauth_authorization", Reach::ItsMember),
    ("password_reset", Reach::Managers),
    ("push_subscription", Reach::ItsMember),
    ("relocation", Reach::WhoSeesIt),
    ("issue", Reach::WhoSeesIt),
    ("issue_read_state", Reach::ItsMember),
    ("member", Reach::Everyone),
    ("model_price", Reach::Everyone),
    ("organization", Reach::Everyone),
    ("organization_harness_key", Reach::Everyone),
    ("project", Reach::WhoSeesIt),
    ("project_intake", Reach::WhoSeesIt),
    ("project_repository", Reach::WhoSeesIt),
    ("pull_request", Reach::WhoSeesIt),
    ("rule", Reach::WhoSeesIt),
    ("run", Reach::WhoSeesIt),
    ("secret", Reach::WhoSeesIt),
    ("session_run", Reach::WhoSeesIt),
    ("sign_in_terminal", Reach::ItsMember),
    ("team", Reach::WhoSeesIt),
    ("team_template", Reach::Everyone),
    ("terminal", Reach::ItsMember),
    ("wait", Reach::WhoSeesIt),
    ("worker", Reach::Everyone),
    ("worker_pool", Reach::Everyone),
    ("workspace_policy", Reach::WhoSeesIt),
];

fn reach(kind: &str) -> Reach {
    KINDS
        .iter()
        .find(|(name, _)| *name == kind)
        .unwrap_or_else(|| panic!("classify the change kind {kind} in KINDS"))
        .1
}

/// The kinds the platform's sources name as the first argument of `Change::new`.
fn kinds_in_sources() -> Vec<String> {
    let mut kinds = Vec::new();
    let mut dirs = vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).expect("the sources") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            let source = std::fs::read_to_string(&path).expect("a source");
            for call in source.split("Change::new(").skip(1) {
                let call = call.trim_start();
                if let Some(kind) = call
                    .strip_prefix('"')
                    .and_then(|rest| rest.split('"').next())
                {
                    kinds.push(kind.to_owned());
                }
            }
        }
    }
    kinds.sort();
    kinds.dedup();
    kinds
}

/// every kind of change reaches only who may read its entity through the API. The
/// owner writes one of nearly every kind inside a private project and its private team, with
/// a run, its asks, waits, and approval; a plain member without access receives only the kinds
/// every member reads, and another member's grant and the owner's read state reach neither.
#[tokio::test]
async fn every_kind_of_change_reaches_only_who_may_read_it() {
    for kind in kinds_in_sources() {
        reach(&kind);
    }
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("alpha", "ALP").await;
    let owner = org.principal.clone();
    let member = colleague(&test, &org, "dana", Role::Member).await;
    let other = colleague(&test, &org, "erin", Role::Member).await;
    let worker = test.online_worker(&org).await;
    call(
        &test,
        &owner,
        "organization_key.set",
        json!({ "harness": "codex", "api_key": "sk-test-not-a-real-key" }),
    )
    .await;
    let start = test
        .platform
        .feed_start(&owner, None)
        .await
        .expect("a start")
        .position;

    let write = |name: &'static str, input: Value| call(&test, &owner, name, input);
    let closed = write(
        "project.create",
        json!({ "name": "Closed", "key": "SHUT", "visibility": "private" }),
    )
    .await;
    let quiet = write(
        "team.create",
        json!({ "project_id": closed["id"], "name": "Quiet", "harness": "codex",
            "visibility": "private", "lead": { "name": "Hush" } }),
    )
    .await;
    write(
        "agent.add",
        json!({ "team_id": quiet["id"], "name": "Mute", "handle": "g-mute" }),
    )
    .await;
    write(
        "project_intake.set",
        json!({ "project_id": closed["id"], "intake_team_id": quiet["id"], "rules": [] }),
    )
    .await;
    write(
        "project_repository.add",
        json!({ "project_id": closed["id"], "provider": "git",
            "remote_url": "https://git.example.com/closed.git" }),
    )
    .await;
    let first = write(
        "issue.create",
        json!({ "title": "Closed work", "project_id": closed["id"] }),
    )
    .await;
    let second = write(
        "issue.create",
        json!({ "title": "More closed work", "project_id": closed["id"] }),
    )
    .await;
    write(
        "issue_relation.add",
        json!({ "issue": first["key"], "related_issue": second["key"], "kind": "blocks" }),
    )
    .await;
    write(
        "comment.add",
        json!({ "issue": first["id"], "body": "closed-comment-marker" }),
    )
    .await;
    write(
        "attachment.add",
        json!({ "issue": first["key"], "filename": "note.txt", "media_type": "text/plain",
            "content_base64": "aGVsbG8=" }),
    )
    .await;
    write(
        "rule.upsert",
        json!({ "owner_type": "project", "project_id": closed["id"], "key": "closed-style",
            "description": "How closed work is written", "load_mode": "always",
            "body": "Quietly." }),
    )
    .await;
    write(
        "secret.set",
        json!({ "name": "CLOSED_TOKEN", "value": "closed-token-1", "project_id": closed["id"] }),
    )
    .await;
    write(
        "budget.set",
        json!({ "project_id": closed["id"], "metric": "run_seconds", "period": "week",
            "limit": 72000 }),
    )
    .await;
    write(
        "gate_policy.set",
        json!({ "scope": "project", "scope_id": closed["id"], "gate": "hire", "mode": "off" }),
    )
    .await;
    write(
        "hiring_policy.set",
        json!({ "team_id": quiet["id"], "mode": "propose", "max_on_demand_teams": 3 }),
    )
    .await;
    write(
        "workspace_policy.set",
        json!({ "project_id": closed["id"], "worker_id": worker.worker_id, "mode": "shared" }),
    )
    .await;
    write(
        "access_grant.add",
        json!({ "project_id": closed["id"], "member_id": other.member_id() }),
    )
    .await;
    write("issue.mark_read", json!({ "issue": first["id"] })).await;
    write(
        "issue.assign",
        json!({ "issue": first["id"], "team_id": quiet["id"] }),
    )
    .await;
    test.platform
        .orchestrate(org.id, &OneWorker(worker.worker_id), test.platform.runs())
        .await
        .expect("orchestrated");
    let runs = write("run.list", json!({ "issue": first["id"] })).await;
    let run: RunId = runs["items"][0]["id"]
        .as_str()
        .expect("a run")
        .parse()
        .expect("a run id");
    let issue: IssueId = id(&first).parse().expect("an issue id");
    for (call_id, tool, arguments) in [
        (
            "k-1",
            "ask_question",
            json!({ "prompt": "Which database?", "options": [
                { "label": "Postgres", "effect": "Postgres it is" },
                { "label": "SQLite", "effect": "One file" }] }),
        ),
        ("k-2", "wait_timer", json!({ "after_seconds": 600 })),
        (
            "k-3",
            "ask_approval",
            json!({ "summary": "Post the plan", "tool": "comment_add",
                "input": { "issue": first["id"], "body": "The plan" } }),
        ),
    ] {
        test.platform
            .route_tool_call(&ToolCallRequest {
                org_id: org.id,
                issue_id: issue,
                run_id: run,
                attempt: 1,
                responsible_member_id: owner.member_id(),
                call_id: call_id.to_owned(),
                agent: "lead".to_owned(),
                tool: tool.to_owned(),
                arguments,
            })
            .await
            .unwrap_or_else(|error| panic!("{tool}: {error}"));
    }

    let written = received(&test, &owner, start).await;
    for kind in [
        "project",
        "team",
        "agent",
        "project_intake",
        "project_repository",
        "issue",
        "comment",
        "attachment",
        "rule",
        "secret",
        "budget",
        "gate_policy",
        "hiring_policy",
        "workspace_policy",
        "access_grant",
        "issue_read_state",
        "run",
        "ask",
        "wait",
        "approval",
    ] {
        assert!(
            written.iter().any(|(entity_type, _)| entity_type == kind),
            "the owner receives a {kind} change: {written:?}"
        );
    }
    for (kind, _) in &written {
        reach(kind);
    }
    for reader in [&member, &other] {
        let changes = received(&test, reader, start).await;
        for (kind, entity) in &changes {
            let allowed = match reach(kind) {
                Reach::Everyone => true,
                Reach::WhoSeesIt => std::ptr::eq(reader, &other),
                Reach::Managers | Reach::ItsMember => false,
            };
            assert!(
                allowed,
                "{kind} {entity} reaches {}: {changes:?}",
                reader.member_id()
            );
        }
    }
    let members = received(&test, &member, start).await;
    assert!(
        members
            .iter()
            .all(|(kind, _)| reach(kind) == Reach::Everyone),
        "{members:?}"
    );
    test.drop().await;
}

/// a payload carries only what its reader could read through the API. An issue the
/// member sees is related to one in a private project and commented on with a mention of
/// someone else; the member's feed carries the issue with the relations and unread counts the
/// member's own `issue.get` shows, and the owner's carries the related issue.
#[tokio::test]
async fn a_payload_carries_only_what_its_reader_may_read() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("alpha", "ALP").await;
    let owner = org.principal.clone();
    let member = colleague(&test, &org, "dana", Role::Member).await;
    let closed = call(
        &test,
        &owner,
        "project.create",
        json!({ "name": "Closed", "key": "SHUT", "visibility": "private" }),
    )
    .await;
    let shared = call(
        &test,
        &owner,
        "project.create",
        json!({ "name": "Shared", "key": "SHRD" }),
    )
    .await;
    let open = call(
        &test,
        &owner,
        "issue.create",
        json!({ "title": "Open work", "project_id": shared["id"] }),
    )
    .await;
    let hidden = call(
        &test,
        &owner,
        "issue.create",
        json!({ "title": "Closed work", "project_id": closed["id"] }),
    )
    .await;
    let start = test
        .platform
        .feed_start(&owner, None)
        .await
        .expect("a start")
        .position;
    call(
        &test,
        &owner,
        "issue_relation.add",
        json!({ "issue": open["key"], "related_issue": hidden["key"], "kind": "blocks" }),
    )
    .await;
    call(
        &test,
        &owner,
        "comment.add",
        json!({ "issue": open["id"], "body": "Look at this" }),
    )
    .await;

    // A read comes back short while a transaction that started before it is still open, because
    // the feed releases a change only past the oldest transaction in flight (architecture
    // section 11.3). The change is never lost, so read again to a deadline and let the caller's
    // assertions judge what arrived; a hang still fails with this test's own words.
    let last_issue = |reader: &Principal| {
        let reader = reader.clone();
        let test = &test;
        let open = id(&open);
        async move {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                let change = test
                    .platform
                    .feed(&reader, start)
                    .await
                    .expect("the feed")
                    .changes
                    .into_iter()
                    .rev()
                    .find(|change| {
                        change.change.entity_type == "issue" && change.change.entity_id == open
                    });
                if let Some(change) = change {
                    return change.change.data;
                }
                assert!(Instant::now() < deadline, "the issue's change");
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }
    };
    let owners = last_issue(&owner).await;
    assert_eq!(
        owners["relations"][0]["issue_id"], hidden["id"],
        "the owner sees the related issue: {owners}"
    );
    let members = last_issue(&member).await;
    let api = call(&test, &member, "issue.get", json!({ "issue": open["id"] })).await;
    assert_eq!(members["relations"], api["relations"], "{members}");
    assert_eq!(members["relations"], json!([]), "{members}");
    assert!(
        !members
            .to_string()
            .contains(hidden["key"].as_str().expect("a key")),
        "{members}"
    );
    for count in ["unread_comments", "unread_mentions"] {
        assert_eq!(members[count], api[count], "{count}: {members}");
    }
    test.drop().await;
}

/// The entities a reader is told they no longer see after a position, as type and id.
async fn removals(test: &TestPlatform, reader: &Principal, after: i64) -> Vec<(String, String)> {
    test.platform
        .feed(reader, after)
        .await
        .expect("the feed")
        .changes
        .into_iter()
        .filter(|change| change.change.operation == "removed")
        .map(|change| (change.change.entity_type, change.change.entity_id))
        .collect()
}

/// The removals a reader receives, read the way `settled` reads: taken again until the ones
/// written before the call have arrived or the deadline passes.
async fn settled_removals(
    test: &TestPlatform,
    reader: &Principal,
    after: i64,
    wanted: &[(String, String)],
) -> Vec<(String, String)> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let got = removals(test, reader, after).await;
        if wanted.iter().all(|entry| got.contains(entry)) || std::time::Instant::now() >= deadline {
            return got;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

/// a reader who loses sight of a project, a team, or an issue is told so by its id
/// alone, and readers who still see it are not: a grant taken away, a shared project or team
/// made private, and an issue moved into a private project.
#[tokio::test]
async fn a_reader_who_loses_sight_of_an_entity_receives_its_removal() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("alpha", "ALP").await;
    let owner = org.principal.clone();
    let admin = colleague(&test, &org, "ada", Role::Admin).await;
    let member = colleague(&test, &org, "dana", Role::Member).await;
    let write = |name: &'static str, input: Value| call(&test, &owner, name, input);
    let granted = write(
        "project.create",
        json!({ "name": "Granted", "key": "GRNT", "visibility": "private" }),
    )
    .await;
    let shared = write("project.create", json!({ "name": "Shared", "key": "SHRD" })).await;
    let closed = write(
        "project.create",
        json!({ "name": "Closed", "key": "SHUT", "visibility": "private" }),
    )
    .await;
    let team = write(
        "team.create",
        json!({ "project_id": shared["id"], "name": "Open team", "harness": "codex",
            "lead": { "name": "Ola" } }),
    )
    .await;
    let issue = write(
        "issue.create",
        json!({ "title": "Moving work", "project_id": shared["id"] }),
    )
    .await;
    let grant = json!({ "project_id": granted["id"], "member_id": member.member_id() });
    write("access_grant.add", grant.clone()).await;
    let start = test
        .platform
        .feed_start(&owner, None)
        .await
        .expect("a start")
        .position;

    write("access_grant.remove", grant).await;
    write(
        "team.update",
        json!({ "team_id": team["id"], "visibility": "private" }),
    )
    .await;
    write(
        "issue.move",
        json!({ "issue": issue["id"], "project_id": closed["id"] }),
    )
    .await;
    let other = write(
        "project.create",
        json!({ "name": "Soon closed", "key": "SOON" }),
    )
    .await;
    write(
        "project.update",
        json!({ "project_id": other["id"], "visibility": "private" }),
    )
    .await;

    let lost = settled!(removals(&test, &member, start), |lost: &Vec<(
        String,
        String
    )>| lost.len() == 4);
    for (kind, entity) in [
        ("project", id(&granted)),
        ("team", id(&team)),
        ("issue", id(&issue)),
        ("project", id(&other)),
    ] {
        assert!(
            lost.contains(&(kind.to_owned(), entity.clone())),
            "the member is told {kind} {entity} is gone: {lost:?}"
        );
    }
    assert_eq!(lost.len(), 4, "{lost:?}");
    for reader in [&owner, &admin] {
        let lost = removals(&test, reader, start).await;
        assert!(
            lost.is_empty(),
            "who still sees everything loses nothing: {lost:?}"
        );
    }
    test.drop().await;
}
