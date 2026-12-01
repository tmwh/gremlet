//! The workspace terminal's operations against Postgres (US-13.7, US-13.9; architecture section
//! 7.8, D71): who may open a terminal into an issue's workspace, the limits per person and per
//! worker, the single-use ticket, the reattach, and the audit record of every open and close.
//! The relay itself, the shell, and the idle time and grace are in the gateway's terminal suite.

use std::sync::Arc;
use std::time::SystemTime;

use gremlet_core::ErrorCode;
use gremlet_core::id::{AgentId, IssueId, MemberId, RunId, TeamId, TerminalId, UserId, WorkerId};
use gremlet_core::model::{Role, Via, WorkerAvailability};
use gremlet_core::principal::{Principal, TeamCaller};
use gremlet_core::worker::{Connection, WorkerCredential, WorkerStore, parse_terminal_ticket};
use gremlet_ops::terminals::TerminalSettings;
use gremlet_ops::testing::{TestOrganization, TestPlatform, master_key};
use gremlet_ops::{Keyring, Platform, Registry, TERMINAL_FEATURE};
use serde_json::{Value, json};
use uuid::Uuid;

async fn call(
    platform: &Platform,
    principal: &Principal,
    name: &str,
    input: Value,
) -> gremlet_core::Result<Value> {
    platform
        .call(principal.clone(), Via::Api, name, input)
        .await
}

async fn ok(platform: &Platform, principal: &Principal, name: &str, input: Value) -> Value {
    call(platform, principal, name, input)
        .await
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

async fn refused(
    platform: &Platform,
    principal: &Principal,
    name: &str,
    input: Value,
    code: ErrorCode,
) -> String {
    let error = call(platform, principal, name, input)
        .await
        .expect_err(name);
    assert_eq!(error.code, code, "{name}: {error}");
    error.message
}

async fn member(test: &TestPlatform, org: &TestOrganization, name: &str, role: Role) -> Principal {
    let org_id = org.principal.org_id();
    let (user_id, member_id) = (UserId::new(), MemberId::new());
    let system = test.database().system();
    system
        .create_user(user_id.uuid(), &format!("{name}@example.com"), name, None)
        .await
        .expect("user");
    system
        .add_member(
            member_id.uuid(),
            org_id.uuid(),
            user_id.uuid(),
            role.as_str(),
        )
        .await
        .expect("member");
    Principal::Member {
        org_id,
        member_id,
        user_id,
        role,
    }
}

/// The worker's connection as the gateway records it, with the features it offers.
async fn connect(test: &TestPlatform, worker: WorkerId, features: &[&str]) -> WorkerCredential {
    let db = test.database();
    let credential = db
        .credential(worker)
        .await
        .expect("credential")
        .expect("a registered worker");
    db.connected(
        &credential,
        Connection {
            connection_id: Uuid::now_v7(),
            gateway_replica: "test".to_owned(),
            at: SystemTime::now(),
            worker_version: "0.0.0".to_owned(),
            availability: WorkerAvailability::Accepting,
            features: features.iter().map(|f| (*f).to_owned()).collect(),
            protocol_minor: 1,
        },
    )
    .await
    .expect("connected");
    credential
}

/// A shared worker of the organization, connected and opening terminals.
async fn shared_worker(test: &TestPlatform, org: &TestOrganization) -> WorkerCredential {
    let worker = test.online_worker(org).await;
    connect(test, worker.worker_id, &[TERMINAL_FEATURE]).await
}

/// A personal worker of `principal`, paired with `code` (eight letters and digits), connected
/// and opening terminals.
async fn personal_worker(
    test: &TestPlatform,
    principal: &Principal,
    code: &str,
) -> WorkerCredential {
    test.open_worker_pairing(code, &format!("{code}-laptop"))
        .await;
    let worker = ok(
        &test.platform,
        principal,
        "worker_pairing.confirm",
        json!({ "code": format!("{}-{}", &code[..4], &code[4..]), "owner": "me" }),
    )
    .await;
    let worker = worker["id"]
        .as_str()
        .expect("id")
        .parse()
        .expect("a worker id");
    connect(test, worker, &[TERMINAL_FEATURE]).await
}

/// An issue `principal` creates, and so is responsible for, whose workspace `worker` holds.
async fn issue_on(test: &TestPlatform, principal: &Principal, worker: WorkerId) -> IssueId {
    let issue = ok(
        &test.platform,
        principal,
        "issue.create",
        json!({ "title": "Look around" }),
    )
    .await;
    let issue: IssueId = issue["id"]
        .as_str()
        .expect("id")
        .parse()
        .expect("an issue id");
    let mut tenant = test
        .database()
        .begin_tenant(principal.org_id().uuid())
        .await
        .expect("tenant");
    tenant
        .hold_workspace(issue.uuid(), worker.uuid())
        .await
        .expect("the workspace is held");
    tenant.commit().await.expect("commit");
    issue
}

fn team(org: &TestOrganization) -> Principal {
    Principal::Team(Box::new(TeamCaller {
        org_id: org.principal.org_id(),
        team_id: TeamId::new(),
        agent_id: AgentId::new(),
        agent: "lead".to_owned(),
        lead: true,
        extra_tools: Vec::new(),
        run_id: RunId::new(),
        attempt: 1,
        issue_id: IssueId::new(),
        member_id: org.principal.member_id(),
        groups: Vec::new(),
        projects: Vec::new(),
        teams: Vec::new(),
    }))
}

fn terminal_of(opened: &Value) -> TerminalId {
    opened["terminal_id"]
        .as_str()
        .expect("id")
        .parse()
        .expect("a terminal id")
}

fn hash_of(opened: &Value) -> [u8; 32] {
    parse_terminal_ticket(opened["ticket"].as_str().expect("ticket"))
        .expect("a ticket")
        .1
}

fn open(issue: IssueId) -> Value {
    json!({ "issue": issue.to_string() })
}

/// Why the terminal closed, as its row says; None while it is open.
async fn close_reason(
    test: &TestPlatform,
    org: &TestOrganization,
    terminal: TerminalId,
) -> Option<String> {
    let mut tenant = test
        .database()
        .begin_tenant(org.id.uuid())
        .await
        .expect("tenant");
    tenant
        .workspace_terminal(terminal.uuid())
        .await
        .expect("read")
        .expect("the terminal exists")
        .close_reason
}

/// Every audit event about workspace terminals, each row as text, oldest first.
async fn audit(test: &TestPlatform, org: &TestOrganization) -> Vec<String> {
    let mut tenant = test
        .database()
        .begin_tenant(org.id.uuid())
        .await
        .expect("tenant");
    sqlx::query_scalar(
        "SELECT a::text FROM audit_event a WHERE operation LIKE 'workspace_terminal.%' \
         ORDER BY occurred_at, id",
    )
    .fetch_all(tenant.connection())
    .await
    .expect("audit")
}

/// US-13.7: on a shared worker the issue's responsible member, owners, and admins open a terminal
/// into its workspace and a member who only sees the issue does not; on a personal worker only
/// its owner does, an owner or admin of the organization included; a team never does, and only
/// the member who opened a terminal reattaches to or closes it.
#[tokio::test]
async fn us_13_7_only_who_may_open_a_terminal_into_a_workspace_does() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let platform = &test.platform;
    let org = test.organization("acme", "ACM").await;
    let owner = org.principal.clone();
    let admin = member(&test, &org, "ada", Role::Admin).await;
    let viewer = member(&test, &org, "vic", Role::Member).await;
    let responsible = member(&test, &org, "rae", Role::Member).await;

    let shared = shared_worker(&test, &org).await.worker_id;
    let owners_issue = issue_on(&test, &owner, shared).await;
    let message = refused(
        platform,
        &viewer,
        "workspace_terminal.open",
        open(owners_issue),
        ErrorCode::Forbidden,
    )
    .await;
    assert!(message.contains("responsible member"), "{message}");
    for principal in [&owner, &admin] {
        let opened = ok(
            platform,
            principal,
            "workspace_terminal.open",
            open(owners_issue),
        )
        .await;
        assert_eq!(opened["worker_id"], json!(shared), "{opened}");
    }
    let own_issue = issue_on(&test, &responsible, shared).await;
    let opened = ok(
        platform,
        &responsible,
        "workspace_terminal.open",
        open(own_issue),
    )
    .await;
    assert_eq!(opened["issue_id"], json!(own_issue));
    assert_eq!(
        opened["stream_path"],
        json!(format!("/terminal/v1/workspace/{}", terminal_of(&opened)))
    );

    let laptop = personal_worker(&test, &viewer, "VKD23456").await.worker_id;
    let on_laptop = issue_on(&test, &owner, laptop).await;
    for principal in [&owner, &admin, &responsible] {
        let message = refused(
            platform,
            principal,
            "workspace_terminal.open",
            open(on_laptop),
            ErrorCode::Forbidden,
        )
        .await;
        assert!(message.contains("only its owner"), "{message}");
    }
    ok(
        platform,
        &viewer,
        "workspace_terminal.open",
        open(on_laptop),
    )
    .await;

    let own = json!({ "terminal_id": terminal_of(&opened) });
    let team = team(&org);
    for (name, input) in [
        ("workspace_terminal.open", open(owners_issue)),
        ("workspace_terminal.attach", own.clone()),
        ("workspace_terminal.close", own.clone()),
    ] {
        refused(platform, &team, name, input, ErrorCode::Forbidden).await;
    }
    for name in ["workspace_terminal.attach", "workspace_terminal.close"] {
        refused(platform, &owner, name, own.clone(), ErrorCode::NotFound).await;
    }
    assert_eq!(close_reason(&test, &org, terminal_of(&opened)).await, None);
    test.drop().await;
}

/// US-13.9, the limits: a person holds at most the limit of open terminals and a worker takes at
/// most its limit; a closed terminal, and one whose first ticket expired unused, count for
/// neither. A worker that opens no terminals, and a closed issue, refuse a terminal.
#[tokio::test]
async fn us_13_9_opening_beyond_the_limit_per_person_or_per_worker_is_refused() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let platform = Arc::new(
        Platform::new(
            test.database().clone(),
            Registry::standard(),
            Keyring::new(master_key()),
        )
        .with_terminal_settings(TerminalSettings {
            per_member: 2,
            per_worker: 3,
            ..TerminalSettings::default()
        }),
    );
    let org = test.organization("acme", "ACM").await;
    let owner = org.principal.clone();
    let admin = member(&test, &org, "ada", Role::Admin).await;
    let worker = shared_worker(&test, &org).await;
    let issue = issue_on(&test, &owner, worker.worker_id).await;
    let open_as = |principal: &Principal| {
        let (platform, principal) = (platform.clone(), principal.clone());
        async move {
            call(
                &platform,
                &principal,
                "workspace_terminal.open",
                open(issue),
            )
            .await
        }
    };

    let first = open_as(&owner).await.expect("the first");
    open_as(&owner).await.expect("the second");
    let refusal = open_as(&owner).await.expect_err("the third");
    assert_eq!(refusal.code, ErrorCode::Conflict);
    assert!(
        refusal.message.contains("you have 2 open terminals"),
        "{refusal}"
    );
    open_as(&admin).await.expect("another person's first");
    let refusal = open_as(&admin).await.expect_err("the worker's fourth");
    assert_eq!(refusal.code, ErrorCode::Conflict);
    assert!(
        refusal.message.contains("the worker has 3 open terminals"),
        "{refusal}"
    );

    ok(
        &platform,
        &owner,
        "workspace_terminal.close",
        json!({ "terminal_id": terminal_of(&first) }),
    )
    .await;
    let unused = open_as(&admin)
        .await
        .expect("a closed terminal counts for nobody");
    open_as(&admin).await.expect_err("the worker is full again");
    let mut tenant = test
        .database()
        .begin_tenant(org.id.uuid())
        .await
        .expect("tenant");
    sqlx::query("UPDATE terminal SET expires_at = now() - interval '1 second' WHERE id = $1")
        .bind(terminal_of(&unused).uuid())
        .execute(tenant.connection())
        .await
        .expect("the ticket expires");
    tenant.commit().await.expect("commit");
    open_as(&admin)
        .await
        .expect("a terminal nobody attached to before its ticket expired counts for nobody");
    assert_eq!(
        close_reason(&test, &org, terminal_of(&unused))
            .await
            .as_deref(),
        Some("disconnected")
    );

    let old = test.online_worker(&org).await;
    let on_old = issue_on(&test, &owner, old.worker_id).await;
    let message = refused(
        &platform,
        &admin,
        "workspace_terminal.open",
        open(on_old),
        ErrorCode::Conflict,
    )
    .await;
    assert!(message.contains("does not open terminals"), "{message}");
    ok(
        &platform,
        &owner,
        "issue.update",
        json!({ "issue": on_old.to_string(), "status": "done" }),
    )
    .await;
    let message = refused(
        &platform,
        &admin,
        "workspace_terminal.open",
        open(on_old),
        ErrorCode::Conflict,
    )
    .await;
    assert!(message.contains("the issue is closed"), "{message}");
    test.drop().await;
}

/// US-13.9, the ticket and the audit record: a ticket attaches once and only to its terminal; its
/// member gets a new one to reattach; closing records when and why. The audit log names who
/// opened and closed the terminal, on which issue and worker, and never holds a ticket.
#[tokio::test]
async fn us_13_9_a_ticket_attaches_once_and_the_audit_log_records_who_opened_and_closed() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let platform = &test.platform;
    let org = test.organization("acme", "ACM").await;
    let owner = org.principal.clone();
    let worker = shared_worker(&test, &org).await;
    let issue = issue_on(&test, &owner, worker.worker_id).await;

    let opened = ok(platform, &owner, "workspace_terminal.open", open(issue)).await;
    let other = ok(platform, &owner, "workspace_terminal.open", open(issue)).await;
    let terminal = terminal_of(&opened);
    assert_eq!(opened["idle_seconds"], json!(30 * 60));
    assert_eq!(opened["grace_seconds"], json!(60));
    assert_eq!(
        platform
            .attach_workspace_terminal(org.id, terminal_of(&other), hash_of(&opened))
            .await
            .expect("attach"),
        None,
        "a ticket attaches only to its own terminal"
    );
    let attached = platform
        .attach_workspace_terminal(org.id, terminal, hash_of(&opened))
        .await
        .expect("attach")
        .expect("the ticket attaches");
    assert!(attached.first, "the first attach starts the shell");
    assert_eq!(attached.issue_id, issue);
    assert_eq!(attached.worker_id, worker.worker_id);
    assert_eq!(attached.member_id, owner.member_id());
    assert_eq!(
        platform
            .attach_workspace_terminal(org.id, terminal, hash_of(&opened))
            .await
            .expect("attach"),
        None,
        "a ticket attaches once"
    );

    let again = ok(
        platform,
        &owner,
        "workspace_terminal.attach",
        json!({ "terminal_id": terminal }),
    )
    .await;
    assert_eq!(again["terminal_id"], opened["terminal_id"]);
    assert_ne!(again["ticket"], opened["ticket"]);
    let reattached = platform
        .attach_workspace_terminal(org.id, terminal, hash_of(&again))
        .await
        .expect("attach")
        .expect("the new ticket attaches");
    assert!(!reattached.first, "the shell is running already");

    let closed = ok(
        platform,
        &owner,
        "workspace_terminal.close",
        json!({ "terminal_id": terminal }),
    )
    .await;
    assert_eq!(closed["close_reason"], "closed");
    assert!(closed["closed_at"].is_string(), "{closed}");
    let twice = ok(
        platform,
        &owner,
        "workspace_terminal.close",
        json!({ "terminal_id": terminal }),
    )
    .await;
    assert_eq!(twice, closed, "closing again says when and why it closed");
    let message = refused(
        platform,
        &owner,
        "workspace_terminal.attach",
        json!({ "terminal_id": terminal }),
        ErrorCode::Conflict,
    )
    .await;
    assert!(message.contains("closed"), "{message}");

    let audit = audit(&test, &org).await;
    let opened_event = audit
        .iter()
        .find(|row| row.contains("workspace_terminal.open") && row.contains(&terminal.to_string()))
        .unwrap_or_else(|| panic!("an audit event of the open: {audit:#?}"));
    for named in [
        owner.member_id().uuid().to_string(),
        issue.to_string(),
        worker.worker_id.to_string(),
    ] {
        assert!(opened_event.contains(&named), "{named} in {opened_event}");
    }
    assert!(
        audit
            .iter()
            .any(|row| row.contains("workspace_terminal.close")
                && row.contains(&terminal.to_string())
                && row.contains("(closed)")),
        "{audit:#?}"
    );
    for row in &audit {
        for ticket in [&opened["ticket"], &other["ticket"], &again["ticket"]] {
            assert!(!row.contains(ticket.as_str().expect("ticket")), "{row}");
        }
    }
    test.drop().await;
}

/// Section 7.8: closing the issue closes its terminals, and a worker that connects again closes
/// the terminals people attached to on it, whose shells are gone. Each close is an audit event
/// that names the terminal, its member, its issue and worker, and why.
#[tokio::test]
async fn us_13_9_the_issue_closing_and_the_worker_reconnecting_close_its_terminals() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let platform = &test.platform;
    let org = test.organization("acme", "ACM").await;
    let owner = org.principal.clone();
    let worker = shared_worker(&test, &org).await;
    let closing = issue_on(&test, &owner, worker.worker_id).await;
    let staying = issue_on(&test, &owner, worker.worker_id).await;

    let on_closing = ok(platform, &owner, "workspace_terminal.open", open(closing)).await;
    let attached = ok(platform, &owner, "workspace_terminal.open", open(staying)).await;
    let waiting = ok(platform, &owner, "workspace_terminal.open", open(staying)).await;
    platform
        .attach_workspace_terminal(org.id, terminal_of(&attached), hash_of(&attached))
        .await
        .expect("attach")
        .expect("attached");

    ok(
        platform,
        &owner,
        "issue.update",
        json!({ "issue": closing.to_string(), "status": "done" }),
    )
    .await;
    assert_eq!(
        close_reason(&test, &org, terminal_of(&on_closing))
            .await
            .as_deref(),
        Some("issue_closed")
    );
    assert_eq!(
        close_reason(&test, &org, terminal_of(&attached)).await,
        None
    );

    platform
        .close_worker_terminals(&worker)
        .await
        .expect("the worker's terminals close");
    assert_eq!(
        close_reason(&test, &org, terminal_of(&attached))
            .await
            .as_deref(),
        Some("worker_gone")
    );
    assert_eq!(
        close_reason(&test, &org, terminal_of(&waiting)).await,
        None,
        "a terminal nobody attached to yet is left to its ticket"
    );

    let audit = audit(&test, &org).await;
    let closes: Vec<&String> = audit
        .iter()
        .filter(|row| row.contains("workspace_terminal.closed"))
        .collect();
    assert_eq!(closes.len(), 2, "{audit:#?}");
    for (row, terminal, issue, reason) in [
        (closes[0], &on_closing, closing, "issue_closed"),
        (closes[1], &attached, staying, "worker_gone"),
    ] {
        for named in [
            terminal_of(terminal).to_string(),
            owner.member_id().to_string(),
            issue.to_string(),
            worker.worker_id.to_string(),
            reason.to_owned(),
        ] {
            assert!(row.contains(&named), "{named} in {row}");
        }
    }
    test.drop().await;
}

/// After a reload a client finds the terminals it can reattach to: the caller's own open ones,
/// of one issue or of all, and never another member's, a closed one, or one whose first ticket
/// expired unused.
#[tokio::test]
async fn a_member_lists_only_their_own_open_terminals() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let platform = &test.platform;
    let org = test.organization("acme", "ACM").await;
    let owner = org.principal.clone();
    let admin = member(&test, &org, "ada", Role::Admin).await;
    let worker = shared_worker(&test, &org).await;
    let first = issue_on(&test, &owner, worker.worker_id).await;
    let second = issue_on(&test, &owner, worker.worker_id).await;

    let on_first = ok(platform, &owner, "workspace_terminal.open", open(first)).await;
    let on_second = ok(platform, &owner, "workspace_terminal.open", open(second)).await;
    let closed = ok(platform, &owner, "workspace_terminal.open", open(second)).await;
    ok(
        platform,
        &owner,
        "workspace_terminal.close",
        json!({ "terminal_id": terminal_of(&closed) }),
    )
    .await;
    let expired = ok(platform, &owner, "workspace_terminal.open", open(second)).await;
    let admins = ok(platform, &admin, "workspace_terminal.open", open(first)).await;
    platform
        .attach_workspace_terminal(org.id, terminal_of(&on_first), hash_of(&on_first))
        .await
        .expect("attach")
        .expect("attached");
    let mut tenant = test
        .database()
        .begin_tenant(org.id.uuid())
        .await
        .expect("tenant");
    sqlx::query("UPDATE terminal SET expires_at = now() - interval '1 second' WHERE id = $1")
        .bind(terminal_of(&expired).uuid())
        .execute(tenant.connection())
        .await
        .expect("the ticket expires");
    tenant.commit().await.expect("commit");

    let ids = |listing: &Value| -> Vec<Value> {
        listing["items"]
            .as_array()
            .expect("items")
            .iter()
            .map(|item| item["terminal_id"].clone())
            .collect()
    };
    let all = ok(platform, &owner, "workspace_terminal.list", json!({})).await;
    assert_eq!(
        ids(&all),
        [
            on_first["terminal_id"].clone(),
            on_second["terminal_id"].clone()
        ],
        "{all}"
    );
    let item = &all["items"][0];
    assert_eq!(item["issue_id"], json!(first));
    assert_eq!(item["worker_id"], json!(worker.worker_id));
    assert_eq!(item["stream_path"], on_first["stream_path"]);
    assert!(item["attached_at"].is_string(), "{item}");
    assert!(all["items"][1]["attached_at"].is_null(), "{all}");
    assert!(
        !all.to_string().contains("ticket"),
        "a listing carries no ticket: {all}"
    );
    let of_second = ok(
        platform,
        &owner,
        "workspace_terminal.list",
        json!({ "issue": second.to_string() }),
    )
    .await;
    assert_eq!(ids(&of_second), [on_second["terminal_id"].clone()]);
    let theirs = ok(platform, &admin, "workspace_terminal.list", json!({})).await;
    assert_eq!(ids(&theirs), [admins["terminal_id"].clone()]);
    refused(
        platform,
        &team(&org),
        "workspace_terminal.list",
        json!({}),
        ErrorCode::Forbidden,
    )
    .await;
    test.drop().await;
}
