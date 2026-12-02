//! Worker logins and the organization's keys through the operation registry (D67, US-07,
//! AGT-4, AGT-17, GOV-11; architecture section 10.4): a worker's login per harness, its
//! provider notice and who may acknowledge, sign in, and sign out, the sign-in terminal's
//! ticket, a login's state as workers report it, the rule for unofficial clients, the
//! organization's key per harness, and the credential a run uses on a worker.

use std::time::SystemTime;

use gremlet_core::ErrorCode;
use gremlet_core::id::{
    AccountId, AgentId, IssueId, MemberId, RunId, TeamId, TerminalId, UserId, WorkerId,
};
use gremlet_core::model::{Harness, PresenceState, Role, Via, WorkerAvailability};
use gremlet_core::principal::{Principal, TeamCaller};
use gremlet_core::worker::{AccountReport, Connection, WorkerStore, parse_terminal_ticket};
use gremlet_ops::accounts::{Credential, credentials};
use gremlet_ops::testing::{TestOrganization, TestPlatform};
use serde_json::{Value, json};
use uuid::Uuid;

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

async fn ok(test: &TestPlatform, principal: &Principal, name: &str, input: Value) -> Value {
    call(test, principal, name, input)
        .await
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

async fn refused(
    test: &TestPlatform,
    principal: &Principal,
    name: &str,
    input: Value,
    code: ErrorCode,
) -> String {
    let error = call(test, principal, name, input).await.expect_err(name);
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

fn member_of(principal: &Principal) -> MemberId {
    principal.member_id()
}

/// A shared worker of the organization, enrolled and connected, with no login.
async fn shared_worker(test: &TestPlatform, org: &TestOrganization, hostname: &str) -> WorkerId {
    test.enrolled_worker(org.id, hostname, None).await.0
}

/// A personal worker of `principal`, paired with `code` (eight letters and digits).
async fn personal_worker(test: &TestPlatform, principal: &Principal, code: &str) -> WorkerId {
    test.open_worker_pairing(code, &format!("{code}-laptop"))
        .await;
    let worker = ok(
        test,
        principal,
        "worker_pairing.confirm",
        json!({ "code": format!("{}-{}", &code[..4], &code[4..]), "owner": "me" }),
    )
    .await;
    worker["id"]
        .as_str()
        .expect("id")
        .parse()
        .expect("a worker id")
}

/// The worker's login for a harness, its current notice acknowledged by `principal`.
async fn acknowledged(
    test: &TestPlatform,
    principal: &Principal,
    worker: WorkerId,
    harness: &str,
    provider: Option<&str>,
) -> Value {
    let mut input = json!({ "worker_id": worker, "harness": harness });
    if let Some(provider) = provider {
        input["provider"] = json!(provider);
    }
    let notice = ok(test, principal, "worker_login.notice", input.clone()).await;
    input["notice_version"] = notice["version"].clone();
    input["confirmation"] = notice["confirmation"].clone();
    ok(test, principal, "worker_login.acknowledge", input).await
}

/// What a worker reports, recorded as the gateway records it: on the worker's connection.
async fn report(test: &TestPlatform, worker: WorkerId, accounts: Vec<AccountReport>) {
    let db = test.database();
    let credential = db
        .credential(worker)
        .await
        .expect("credential")
        .expect("a registered worker");
    let connection_id = Uuid::now_v7();
    db.connected(
        &credential,
        Connection {
            connection_id,
            gateway_replica: "test".to_owned(),
            at: SystemTime::now(),
            worker_version: "0.0.0".to_owned(),
            availability: WorkerAvailability::Accepting,
            features: Vec::new(),
            protocol_minor: 1,
        },
    )
    .await
    .expect("connected");
    db.set_accounts(&credential, connection_id, accounts, SystemTime::now())
        .await
        .expect("account homes recorded");
}

fn account_id(login: &Value) -> AccountId {
    login["id"]
        .as_str()
        .expect("id")
        .parse()
        .expect("a login id")
}

/// oh-my-pi's report of a worker signed in to these providers.
fn signed_in_to(providers: &[&str]) -> AccountReport {
    AccountReport {
        harness: Harness::OhMyPi,
        state: PresenceState::SignedIn,
        providers: providers.iter().map(|p| (*p).to_owned()).collect(),
    }
}

fn state(harness: Harness, state: PresenceState) -> AccountReport {
    AccountReport {
        harness,
        state,
        providers: Vec::new(),
    }
}

/// The logins of a worker, as listed.
async fn logins(test: &TestPlatform, principal: &Principal, worker: WorkerId) -> Vec<Value> {
    ok(
        test,
        principal,
        "worker_login.list",
        json!({ "worker_id": worker }),
    )
    .await["items"]
        .as_array()
        .expect("items")
        .clone()
}

/// The credential a run of `harness` would use on `worker`, as placement finds it: the
/// worker's login, the organization's key, or none, for a team whose lead names no model.
async fn credential_on(
    test: &TestPlatform,
    org: &TestOrganization,
    harness: Harness,
    worker: WorkerId,
) -> Option<Credential> {
    let mut tenant = test
        .database()
        .begin_tenant(org.id.uuid())
        .await
        .expect("tenant");
    let found = credentials(&mut tenant, harness, uuid::Uuid::nil(), &[worker], None)
        .await
        .expect("credentials");
    tenant.commit().await.expect("commit");
    match found.logins.get(&worker) {
        Some(login) => Some(Credential::Login(login.clone())),
        None => found.key.map(Credential::OrganizationKey),
    }
}

async fn count(test: &TestPlatform, sql: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
        .fetch_one(test.database().pool())
        .await
        .expect("count")
}

#[tokio::test]
async fn a_shared_workers_login_is_acknowledged_signed_in_listed_and_signed_out() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let owner = &org.principal;
    let plain = member(&test, &org, "plain", Role::Member).await;
    let worker = shared_worker(&test, &org, "office-box").await;
    assert!(logins(&test, &plain, worker).await.is_empty());

    let notice = ok(
        &test,
        owner,
        "worker_login.notice",
        json!({ "worker_id": worker, "harness": "claude_code" }),
    )
    .await;
    assert_eq!(notice["kind"], "terms");
    let text = notice["text"].as_str().expect("text");
    assert!(
        text.contains("every member whose runs it takes will use this login"),
        "{text}"
    );
    assert!(
        text.contains("An API key is recommended for shared workers"),
        "{text}"
    );

    let login = acknowledged(&test, owner, worker, "claude_code", None).await;
    assert_eq!(login["worker_id"], json!(worker));
    assert_eq!(login["provider"], "anthropic");
    assert_eq!(login["state"], "signed_out");
    assert_eq!(login["blocked"], Value::Null);
    assert_eq!(login["official_client"], true);
    assert_eq!(login["acknowledged_version"], notice["version"]);
    assert_eq!(login["acknowledged_by_member_id"], json!(member_of(owner)));
    assert_eq!(login["notice"]["text"], notice["text"]);
    let again = acknowledged(&test, owner, worker, "claude_code", None).await;
    assert_eq!(
        again["id"], login["id"],
        "a worker has one login per harness"
    );
    assert_eq!(
        credential_on(&test, &org, Harness::ClaudeCode, worker).await,
        None
    );

    report(
        &test,
        worker,
        vec![state(Harness::ClaudeCode, PresenceState::SignedIn)],
    )
    .await;
    let listed = logins(&test, &plain, worker).await;
    assert_eq!(listed.len(), 1, "every member sees the worker's logins");
    assert_eq!(listed[0]["state"], "signed_in");
    assert!(matches!(
        credential_on(&test, &org, Harness::ClaudeCode, worker).await,
        Some(Credential::Login(found)) if found.account_id == account_id(&login)
    ));

    let terminal = ok(
        &test,
        owner,
        "worker_login.sign_in",
        json!({ "worker_id": worker, "harness": "claude_code" }),
    )
    .await;
    assert!(terminal["ticket"].as_str().is_some());

    let removed = ok(
        &test,
        owner,
        "worker_login.sign_out",
        json!({ "worker_id": worker, "harness": "claude_code" }),
    )
    .await;
    assert_eq!(removed["login"]["id"], login["id"]);
    let left = removed["left_on_worker"].as_str().expect("left_on_worker");
    assert!(
        left.contains("it stays on the machine and usable outside Gremlet"),
        "{left}"
    );
    let still_there = logins(&test, owner, worker).await;
    assert_eq!(still_there.len(), 1, "the login stays on the machine");
    assert_eq!(still_there[0]["id"], login["id"]);
    assert_eq!(still_there[0]["acknowledged"], false);
    assert_eq!(still_there[0]["state"], "signed_in");
    assert_eq!(still_there[0]["blocked"], "needs_acknowledgement");
    assert_eq!(
        credential_on(&test, &org, Harness::ClaudeCode, worker).await,
        None,
        "Gremlet no longer uses it"
    );
    refused(
        &test,
        owner,
        "worker_login.sign_out",
        json!({ "worker_id": worker, "harness": "claude_code" }),
        ErrorCode::NotFound,
    )
    .await;
    test.drop().await;
}

/// US-07.6: a team acts for a member but can neither sign a worker in or out nor set the
/// organization's keys, not even a team whose responsible member is the owner.
#[tokio::test]
async fn us_07_6_a_team_can_neither_manage_a_workers_logins_nor_set_the_organizations_keys() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let shared = shared_worker(&test, &org, "office-box").await;
    let team = Principal::Team(Box::new(TeamCaller {
        org_id: org.principal.org_id(),
        team_id: TeamId::new(),
        agent_id: AgentId::new(),
        agent: "lead".to_owned(),
        lead: true,
        extra_tools: Vec::new(),
        run_id: RunId::new(),
        attempt: 1,
        issue_id: IssueId::new(),
        member_id: member_of(&org.principal),
        groups: Vec::new(),
        projects: Vec::new(),
        teams: Vec::new(),
    }));
    let login = json!({ "worker_id": shared, "harness": "codex" });
    for (name, input) in [
        (
            "worker_login.acknowledge",
            json!({ "worker_id": shared, "harness": "codex", "notice_version": 1 }),
        ),
        ("worker_login.sign_in", login.clone()),
        ("worker_login.sign_out", login),
        (
            "organization_key.set",
            json!({ "harness": "codex", "api_key": "sk-test-not-a-real-key" }),
        ),
        ("organization_key.delete", json!({ "harness": "codex" })),
    ] {
        let error = call(&test, &team, name, input).await.expect_err(name);
        assert!(
            matches!(error.code, ErrorCode::Forbidden | ErrorCode::NotFound),
            "{name}: {error}"
        );
    }
    assert_eq!(
        count(&test, "SELECT count(*) FROM harness_account").await
            + count(&test, "SELECT count(*) FROM organization_harness_key").await,
        0
    );
    test.drop().await;
}

/// D67 point 5: a personal worker's logins are its owner's to manage, a shared worker's are
/// an owner's or admin's; everyone else is refused with the reason.
#[tokio::test]
async fn only_its_owner_manages_a_personal_workers_logins_and_owners_or_admins_a_shared_ones() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let admin = member(&test, &org, "admin", Role::Admin).await;
    let plain = member(&test, &org, "plain", Role::Member).await;
    let shared = shared_worker(&test, &org, "office-box").await;
    let laptop = personal_worker(&test, &plain, "PERS2345").await;
    let claude = |worker: WorkerId| json!({ "worker_id": worker, "harness": "claude_code", "notice_version": 1 });

    let reason = refused(
        &test,
        &plain,
        "worker_login.acknowledge",
        claude(shared),
        ErrorCode::Forbidden,
    )
    .await;
    assert!(reason.contains("only owners and admins"), "{reason}");
    acknowledged(&test, &admin, shared, "claude_code", None).await;
    let reason = refused(
        &test,
        &plain,
        "worker_login.sign_in",
        json!({ "worker_id": shared, "harness": "claude_code" }),
        ErrorCode::Forbidden,
    )
    .await;
    assert!(reason.contains("only owners and admins"), "{reason}");
    refused(
        &test,
        &plain,
        "worker_login.sign_out",
        json!({ "worker_id": shared, "harness": "claude_code" }),
        ErrorCode::Forbidden,
    )
    .await;

    for outsider in [&admin, &org.principal] {
        let reason = refused(
            &test,
            outsider,
            "worker_login.acknowledge",
            claude(laptop),
            ErrorCode::Forbidden,
        )
        .await;
        assert!(
            reason.contains("another member's personal worker"),
            "{reason}"
        );
    }
    let login = acknowledged(&test, &plain, laptop, "claude_code", None).await;
    assert!(
        !login["notice"]["text"]
            .as_str()
            .expect("text")
            .contains("shared worker"),
        "a personal worker's notice says nothing about sharing"
    );
    ok(
        &test,
        &plain,
        "worker_login.sign_in",
        json!({ "worker_id": laptop, "harness": "claude_code" }),
    )
    .await;
    refused(
        &test,
        &admin,
        "worker_login.sign_out",
        json!({ "worker_id": laptop, "harness": "claude_code" }),
        ErrorCode::Forbidden,
    )
    .await;
    refused(
        &test,
        &admin,
        "worker_login.acknowledge",
        claude(WorkerId::new()),
        ErrorCode::NotFound,
    )
    .await;
    test.drop().await;
}

/// US-07.2, the platform's half: a login cannot be signed in until the one signing in
/// acknowledged its current notice; for oh-my-pi the notice is a risk warning confirmed by
/// typing the provider's name.
#[tokio::test]
async fn us_07_2_a_login_is_signed_in_only_after_its_notice_is_acknowledged() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let owner = &org.principal;
    let admin = member(&test, &org, "admin", Role::Admin).await;
    let worker = shared_worker(&test, &org, "office-box").await;

    refused(
        &test,
        owner,
        "worker_login.sign_in",
        json!({ "worker_id": worker, "harness": "oh_my_pi" }),
        ErrorCode::InvalidInput,
    )
    .await;
    refused(
        &test,
        owner,
        "worker_login.sign_in",
        json!({ "worker_id": worker, "harness": "oh_my_pi", "provider": "anthropic" }),
        ErrorCode::NotFound,
    )
    .await;
    refused(
        &test,
        owner,
        "worker_login.notice",
        json!({ "worker_id": worker, "harness": "oh_my_pi" }),
        ErrorCode::InvalidInput,
    )
    .await;
    let notice = ok(
        &test,
        owner,
        "worker_login.notice",
        json!({ "worker_id": worker, "harness": "oh_my_pi", "provider": "anthropic" }),
    )
    .await;
    assert_eq!(notice["kind"], "risk");
    assert_eq!(notice["confirmation"], "anthropic");
    assert!(
        notice["text"]
            .as_str()
            .expect("text")
            .contains("may restrict or ban the account")
    );
    let ask = json!({ "worker_id": worker, "harness": "oh_my_pi", "provider": "anthropic",
        "notice_version": notice["version"] });
    let reason = refused(
        &test,
        owner,
        "worker_login.acknowledge",
        ask.clone(),
        ErrorCode::InvalidInput,
    )
    .await;
    assert!(reason.contains("type \"anthropic\""), "{reason}");
    let mut stale = ask.clone();
    stale["notice_version"] = json!(99);
    stale["confirmation"] = json!("anthropic");
    refused(
        &test,
        owner,
        "worker_login.acknowledge",
        stale,
        ErrorCode::Conflict,
    )
    .await;
    let mut confirmed = ask.clone();
    confirmed["confirmation"] = json!("Anthropic");
    let login = ok(&test, owner, "worker_login.acknowledge", confirmed).await;
    assert_eq!(login["blocked"], Value::Null);
    assert_eq!(login["official_client"], false);
    let hash: Vec<u8> = sqlx::query_scalar("SELECT text_hash FROM account_acknowledgement")
        .fetch_one(test.database().pool())
        .await
        .expect("hash");
    use sha2::Digest as _;
    assert_eq!(
        hash,
        sha2::Sha256::digest(notice["text"].as_str().expect("text").as_bytes()).to_vec()
    );

    let reason = refused(
        &test,
        &admin,
        "worker_login.sign_in",
        json!({ "worker_id": worker, "harness": "oh_my_pi", "provider": "anthropic" }),
        ErrorCode::Forbidden,
    )
    .await;
    assert!(
        reason.contains("worker_login.acknowledge first"),
        "{reason}"
    );
    ok(
        &test,
        owner,
        "worker_login.sign_in",
        json!({ "worker_id": worker, "harness": "oh_my_pi", "provider": "anthropic" }),
    )
    .await;
    let second = ok(
        &test,
        owner,
        "worker_login.acknowledge",
        json!({ "worker_id": worker, "harness": "oh_my_pi", "provider": "google-gemini-cli",
            "notice_version": 1, "confirmation": "google-gemini-cli" }),
    )
    .await;
    assert_eq!(
        (&second["provider"], &second["chosen"]),
        (&json!("google-gemini-cli"), &json!(false)),
        "a second provider's login has its own notice and is not chosen by itself"
    );
    assert_eq!(
        login["chosen"], true,
        "the first acknowledged login is chosen"
    );
    test.drop().await;
}

#[tokio::test]
async fn a_sign_in_ticket_opens_its_terminal_once_and_only_in_its_organization() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let bravo = test.organization("bravo", "BRV").await;
    let owner = &org.principal;
    let worker = shared_worker(&test, &org, "office-box").await;
    let login = acknowledged(&test, owner, worker, "codex", None).await;
    let sign_in = json!({ "worker_id": worker, "harness": "codex" });
    let terminal = ok(&test, owner, "worker_login.sign_in", sign_in.clone()).await;
    let ticket = terminal["ticket"].as_str().expect("ticket");
    let terminal_id: TerminalId = terminal["terminal_id"]
        .as_str()
        .expect("id")
        .parse()
        .expect("terminal id");
    assert_eq!(
        terminal["stream_path"],
        format!("/terminal/v1/sign-in/{terminal_id}")
    );
    let (named, hash) = parse_terminal_ticket(ticket).expect("a ticket");
    assert_eq!(named, org.id);
    assert_eq!(
        count(
            &test,
            &format!(
                "SELECT count(*) FROM change_event WHERE data::text LIKE '%{}%'",
                &ticket[40..]
            )
        )
        .await,
        0,
        "the ticket is in no change event"
    );

    let db = test.database();
    let now = SystemTime::now();
    assert!(
        db.open_sign_in_terminal(bravo.id, terminal_id, hash, now)
            .await
            .expect("store")
            .is_none()
    );
    assert!(
        db.open_sign_in_terminal(org.id, terminal_id, [0; 32], now)
            .await
            .expect("store")
            .is_none()
    );
    let opened = db
        .open_sign_in_terminal(org.id, terminal_id, hash, now)
        .await
        .expect("store")
        .expect("the ticket opens its terminal");
    assert_eq!(opened.account_id, account_id(&login));
    assert_eq!(opened.worker_id, worker);
    assert_eq!(opened.member_id, member_of(owner));
    assert_eq!(
        (opened.harness.as_str(), opened.provider.as_str()),
        ("codex", "openai")
    );
    assert!(
        db.open_sign_in_terminal(org.id, terminal_id, hash, now)
            .await
            .expect("store")
            .is_none(),
        "a ticket opens its terminal once"
    );

    let later = ok(&test, owner, "worker_login.sign_in", sign_in).await;
    let (_, later_hash) =
        parse_terminal_ticket(later["ticket"].as_str().expect("ticket")).expect("ticket");
    let later_id: TerminalId = later["terminal_id"]
        .as_str()
        .expect("id")
        .parse()
        .expect("id");
    let expired = now + std::time::Duration::from_secs(120);
    assert!(
        db.open_sign_in_terminal(org.id, later_id, later_hash, expired)
            .await
            .expect("store")
            .is_none(),
        "a ticket expires"
    );
    test.drop().await;
}

/// D70: a worker reports its operating-system user's login to each harness, and a login
/// already there shows as signed in as soon as its notice is acknowledged, with no sign-in. A
/// login that was signed in and now reports signed out has expired.
#[tokio::test]
async fn a_workers_report_sets_its_logins_state_and_a_login_signed_out_after_signing_in_has_expired()
 {
    use PresenceState::{SignedIn, SignedOut, Unknown};
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let owner = &org.principal;
    let worker = shared_worker(&test, &org, "office-box").await;
    let other = shared_worker(&test, &org, "other-box").await;
    report(&test, worker, vec![state(Harness::Codex, SignedIn)]).await;
    let codex = acknowledged(&test, owner, worker, "codex", None).await;
    assert_eq!(
        codex["state"], "signed_in",
        "a login already on the worker needs no sign-in"
    );
    assert_ne!(codex["verified_at"], Value::Null);
    assert!(matches!(
        credential_on(&test, &org, Harness::Codex, worker).await,
        Some(Credential::Login(login)) if login.account_id == account_id(&codex)
    ));

    acknowledged(&test, owner, worker, "claude_code", None).await;
    let elsewhere = acknowledged(&test, owner, other, "claude_code", None).await;
    let claude_state = |listed: Vec<Value>| {
        listed
            .into_iter()
            .find(|l| l["harness"] == "claude_code")
            .expect("the claude_code login")["state"]
            .clone()
    };
    assert_eq!(
        claude_state(logins(&test, owner, worker).await),
        "signed_out"
    );
    report(
        &test,
        worker,
        vec![
            state(Harness::ClaudeCode, SignedOut),
            state(Harness::ClaudeCode, SignedIn),
        ],
    )
    .await;
    assert_eq!(
        claude_state(logins(&test, owner, worker).await),
        "signed_in",
        "the best report for a harness wins"
    );
    assert_eq!(elsewhere["state"], "signed_out");
    assert_eq!(
        claude_state(logins(&test, owner, other).await),
        "signed_out",
        "one worker's report is its own"
    );
    assert_eq!(
        credential_on(&test, &org, Harness::Codex, worker).await,
        None,
        "a harness the worker no longer reports is signed out"
    );

    report(&test, worker, vec![state(Harness::ClaudeCode, Unknown)]).await;
    assert_eq!(claude_state(logins(&test, owner, worker).await), "unknown");
    report(&test, worker, vec![state(Harness::ClaudeCode, SignedIn)]).await;
    report(&test, worker, vec![state(Harness::ClaudeCode, SignedOut)]).await;
    assert_eq!(claude_state(logins(&test, owner, worker).await), "expired");
    assert_eq!(
        credential_on(&test, &org, Harness::ClaudeCode, worker).await,
        None
    );
    report(&test, worker, vec![state(Harness::ClaudeCode, SignedOut)]).await;
    assert_eq!(claude_state(logins(&test, owner, worker).await), "expired");

    ok(
        &test,
        owner,
        "worker_login.sign_out",
        json!({ "worker_id": worker, "harness": "claude_code" }),
    )
    .await;
    report(&test, worker, vec![state(Harness::ClaudeCode, SignedIn)]).await;
    let again = acknowledged(&test, owner, worker, "claude_code", None).await;
    assert_eq!(
        again["state"], "signed_in",
        "stopping use left the login on the machine"
    );
    test.drop().await;
}

/// D67 point 2: owners and admins set one key per harness for the whole organization; every
/// member sees which harnesses have one, and nobody reads a key back.
#[tokio::test]
async fn owners_and_admins_set_the_organizations_key_per_harness_and_nobody_reads_it() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let owner = &org.principal;
    let admin = member(&test, &org, "admin", Role::Admin).await;
    let plain = member(&test, &org, "plain", Role::Member).await;
    let worker = shared_worker(&test, &org, "office-box").await;
    let set = |key: &str| json!({ "harness": "codex", "api_key": key });

    let reason = refused(
        &test,
        &plain,
        "organization_key.set",
        set("sk-test-plain"),
        ErrorCode::Forbidden,
    )
    .await;
    assert!(reason.contains("only owners and admins"), "{reason}");
    assert_eq!(
        credential_on(&test, &org, Harness::Codex, worker).await,
        None
    );
    let first = ok(&test, &admin, "organization_key.set", set("sk-test-first")).await;
    assert_eq!(first["provider"], "openai");
    assert_eq!(first["created_by_member_id"], json!(member_of(&admin)));
    let second = ok(&test, owner, "organization_key.set", set("sk-test-second")).await;
    assert_ne!(second["id"], first["id"]);
    refused(
        &test,
        &plain,
        "organization_key.list",
        json!({}),
        ErrorCode::Forbidden,
    )
    .await;
    let listed = ok(&test, &admin, "organization_key.list", json!({})).await;
    assert_eq!(
        listed["items"].as_array().expect("items").len(),
        1,
        "one key per harness"
    );
    assert_eq!(listed["items"][0]["id"], second["id"]);
    assert!(matches!(
        credential_on(&test, &org, Harness::Codex, worker).await,
        Some(Credential::OrganizationKey(key)) if json!(key.key_id) == second["id"]
    ));
    let secrets = ok(&test, owner, "secret.list", json!({})).await.to_string();
    assert!(
        !secrets.contains("GREMLET_ORGANIZATION_KEY"),
        "the key is no secret of the list: {secrets}"
    );
    assert_eq!(
        count(
            &test,
            "SELECT count(*) FROM change_event c WHERE c::text LIKE '%sk-test-%'"
        )
        .await
            + count(
                &test,
                "SELECT count(*) FROM audit_event a WHERE a::text LIKE '%sk-test-%'"
            )
            .await,
        0,
        "no key is in a change or audit event"
    );
    assert_eq!(
        count(&test, "SELECT count(*) FROM secret").await,
        1,
        "replacing a key deletes the one before"
    );

    refused(
        &test,
        owner,
        "organization_key.set",
        json!({ "harness": "oh_my_pi", "api_key": "sk-test-pi" }),
        ErrorCode::InvalidInput,
    )
    .await;
    let pi = ok(
        &test,
        owner,
        "organization_key.set",
        json!({ "harness": "oh_my_pi", "provider": "google", "api_key": "sk-test-pi" }),
    )
    .await;
    assert_eq!(pi["provider"], "google");

    refused(
        &test,
        &plain,
        "organization_key.delete",
        json!({ "harness": "codex" }),
        ErrorCode::Forbidden,
    )
    .await;
    let deleted = ok(
        &test,
        owner,
        "organization_key.delete",
        json!({ "harness": "codex" }),
    )
    .await;
    assert_eq!(deleted["id"], second["id"]);
    assert_eq!(
        credential_on(&test, &org, Harness::Codex, worker).await,
        None
    );
    refused(
        &test,
        owner,
        "organization_key.delete",
        json!({ "harness": "codex" }),
        ErrorCode::NotFound,
    )
    .await;
    assert_eq!(
        count(&test, "SELECT count(*) FROM secret").await,
        1,
        "only oh-my-pi's key is left"
    );
    test.drop().await;
}

/// US-07.4, the platform's half: when an admin forbids unofficial clients, oh-my-pi logins
/// cannot be acknowledged or signed in and a run does not use one; the organization's key and
/// official clients are unaffected.
#[tokio::test]
async fn us_07_4_forbidding_unofficial_clients_blocks_oh_my_pi_logins() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let owner = &org.principal;
    let plain = member(&test, &org, "plain", Role::Member).await;
    let worker = shared_worker(&test, &org, "office-box").await;
    let pi = acknowledged(&test, owner, worker, "oh_my_pi", Some("anthropic")).await;
    acknowledged(&test, owner, worker, "claude_code", None).await;
    report(
        &test,
        worker,
        vec![
            signed_in_to(&["anthropic"]),
            state(Harness::ClaudeCode, PresenceState::SignedIn),
        ],
    )
    .await;
    let key = ok(
        &test,
        owner,
        "organization_key.set",
        json!({ "harness": "oh_my_pi", "provider": "anthropic", "api_key": "sk-test-pi" }),
    )
    .await;
    assert!(matches!(
        credential_on(&test, &org, Harness::OhMyPi, worker).await,
        Some(Credential::Login(login)) if login.account_id == account_id(&pi)
    ));
    assert_eq!(
        ok(&test, owner, "organization.get", json!({})).await["unofficial_client_logins"],
        "allowed"
    );

    refused(
        &test,
        &plain,
        "organization_settings.update",
        json!({ "unofficial_client_logins": "forbidden" }),
        ErrorCode::Forbidden,
    )
    .await;
    let updated = ok(
        &test,
        owner,
        "organization_settings.update",
        json!({ "unofficial_client_logins": "forbidden" }),
    )
    .await;
    assert_eq!(updated["unofficial_client_logins"], "forbidden");

    let other = shared_worker(&test, &org, "other-box").await;
    let reason = refused(
        &test,
        owner,
        "worker_login.acknowledge",
        json!({ "worker_id": other, "harness": "oh_my_pi", "provider": "google",
            "notice_version": 1, "confirmation": "google" }),
        ErrorCode::Forbidden,
    )
    .await;
    assert!(reason.contains("forbids"), "{reason}");
    refused(
        &test,
        owner,
        "worker_login.sign_in",
        json!({ "worker_id": worker, "harness": "oh_my_pi", "provider": "anthropic" }),
        ErrorCode::Forbidden,
    )
    .await;
    let listed = logins(&test, owner, worker).await;
    let blocked: Vec<(&str, &Value)> = listed
        .iter()
        .map(|l| (l["harness"].as_str().expect("harness"), &l["blocked"]))
        .collect();
    assert!(
        blocked.contains(&("oh_my_pi", &json!("unofficial_client_forbidden"))),
        "{blocked:?}"
    );
    assert!(
        blocked.contains(&("claude_code", &Value::Null)),
        "{blocked:?}"
    );
    assert!(
        matches!(
            credential_on(&test, &org, Harness::OhMyPi, worker).await,
            Some(Credential::OrganizationKey(found)) if json!(found.key_id) == key["id"]
        ),
        "a run uses the organization's key instead"
    );

    ok(
        &test,
        owner,
        "organization_settings.update",
        json!({ "unofficial_client_logins": "allowed" }),
    )
    .await;
    assert!(matches!(
        credential_on(&test, &org, Harness::OhMyPi, worker).await,
        Some(Credential::Login(_))
    ));
    let audited: Vec<String> = sqlx::query_scalar(
        "SELECT decision FROM audit_event WHERE operation = 'organization_settings.update' ORDER BY seq",
    )
    .fetch_all(test.database().pool())
    .await
    .expect("audit");
    assert_eq!(audited, ["denied", "allowed", "allowed"]);
    test.drop().await;
}

/// A member's own secrets and sign-in terminals are theirs to see: their change events carry
/// the member's own audience, and the organization's feed, which every member reads, never
/// carries them, nor any key. Logins and keys are the organization's and are in its feed. The
/// feed releases a transaction only once every older transaction on the database server has
/// ended (architecture section 11.3), so the test reads it until it has passed the last write
/// rather than once.
#[tokio::test]
async fn another_members_feed_never_carries_a_members_secrets_terminals_or_any_key() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let owner = &org.principal;
    let other = member(&test, &org, "other", Role::Member).await;
    let worker = shared_worker(&test, &org, "office-box").await;
    ok(
        &test,
        owner,
        "secret.set",
        json!({ "name": "OWNER_PRIVATE_TOKEN", "value": "a-valid-value", "member_id": member_of(owner) }),
    )
    .await;
    ok(
        &test,
        owner,
        "secret.set",
        json!({ "name": "ORG_SHARED_TOKEN", "value": "a-valid-value" }),
    )
    .await;
    acknowledged(&test, owner, worker, "claude_code", None).await;
    ok(
        &test,
        owner,
        "worker_login.sign_in",
        json!({ "worker_id": worker, "harness": "claude_code" }),
    )
    .await;
    ok(
        &test,
        owner,
        "organization_key.set",
        json!({ "harness": "codex", "api_key": "sk-test-feed" }),
    )
    .await;

    let private: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM change_event WHERE entity_type = 'sign_in_terminal' OR data->>'name' = 'OWNER_PRIVATE_TOKEN'",
    )
    .fetch_one(test.database().pool())
    .await
    .expect("private events");
    assert!(private > 0, "the writes above produced member events");
    let written: String = sqlx::query_scalar("SELECT max(txid)::text FROM change_event")
        .fetch_one(test.database().pool())
        .await
        .expect("the last transaction");
    let written: i64 = written.parse().expect("a transaction id");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let mut seen = Vec::new();
    let mut position = 0;
    while position < written {
        assert!(
            std::time::Instant::now() < deadline,
            "the feed did not reach the last write"
        );
        let batch = test.platform.feed(&other, position).await.expect("feed");
        seen.extend(
            batch
                .changes
                .into_iter()
                .map(|c| serde_json::to_value(&c.change).expect("json")),
        );
        if batch.position == position {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        position = batch.position;
    }
    let text = Value::Array(seen.clone()).to_string();
    for shared in [
        "ORG_SHARED_TOKEN",
        "harness_account",
        "organization_harness_key",
    ] {
        assert!(text.contains(shared), "the feed carries {shared}: {text}");
    }
    for private in ["OWNER_PRIVATE_TOKEN", "sign_in_terminal", "sk-test-feed"] {
        assert!(
            !text.contains(private),
            "the organization's feed carries {private}: {text}"
        );
    }
    let audiences: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT audience FROM change_event WHERE entity_type = 'sign_in_terminal' OR data->>'name' = 'OWNER_PRIVATE_TOKEN'",
    )
    .fetch_all(test.database().pool())
    .await
    .expect("audiences");
    assert_eq!(audiences, [format!("member:{}", member_of(owner))]);
    test.drop().await;
}

/// TMW-99 (D67, AGT-4; section 10.4): oh-my-pi holds one key per provider it can give a key to,
/// and Claude Code and Codex one each. Setting a key replaces only that provider's; a
/// subscription's provider is refused with the providers that take a key; deleting names the
/// provider unless the harness has one key.
#[tokio::test]
async fn oh_my_pi_holds_a_key_per_provider_and_claude_code_and_codex_one_each() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let owner = &org.principal;
    let set = |harness: &str, provider: Option<&str>| json!({ "harness": harness, "provider": provider, "api_key": "sk-test-provider" });
    let listed = |items: &Value| -> Vec<(String, String)> {
        items["items"]
            .as_array()
            .expect("items")
            .iter()
            .map(|key| {
                (
                    key["harness"].as_str().unwrap().to_owned(),
                    key["provider"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    };

    let anthropic = ok(
        &test,
        owner,
        "organization_key.set",
        set("oh_my_pi", Some("anthropic")),
    )
    .await;
    let openai = ok(
        &test,
        owner,
        "organization_key.set",
        set("oh_my_pi", Some("openai")),
    )
    .await;
    let replaced = ok(
        &test,
        owner,
        "organization_key.set",
        set("oh_my_pi", Some("openai")),
    )
    .await;
    assert_ne!(replaced["id"], openai["id"]);
    ok(&test, owner, "organization_key.set", set("codex", None)).await;
    ok(&test, owner, "organization_key.set", set("codex", None)).await;
    let keys = ok(&test, owner, "organization_key.list", json!({})).await;
    assert_eq!(
        listed(&keys),
        [
            ("codex".to_owned(), "openai".to_owned()),
            ("oh_my_pi".to_owned(), "anthropic".to_owned()),
            ("oh_my_pi".to_owned(), "openai".to_owned()),
        ]
    );
    assert!(keys.to_string().contains(anthropic["id"].as_str().unwrap()));

    let reason = refused(
        &test,
        owner,
        "organization_key.set",
        set("oh_my_pi", Some("openai-codex")),
        ErrorCode::InvalidInput,
    )
    .await;
    assert!(reason.contains("anthropic, google, openai"), "{reason}");
    let reason = refused(
        &test,
        owner,
        "organization_key.set",
        set("oh_my_pi", None),
        ErrorCode::InvalidInput,
    )
    .await;
    assert!(reason.contains("name the provider"), "{reason}");

    let reason = refused(
        &test,
        owner,
        "organization_key.delete",
        json!({ "harness": "oh_my_pi" }),
        ErrorCode::InvalidInput,
    )
    .await;
    assert!(reason.contains("anthropic, openai"), "{reason}");
    let deleted = ok(
        &test,
        owner,
        "organization_key.delete",
        json!({ "harness": "oh_my_pi", "provider": "anthropic" }),
    )
    .await;
    assert_eq!(deleted["id"], anthropic["id"]);
    let deleted = ok(
        &test,
        owner,
        "organization_key.delete",
        json!({ "harness": "oh_my_pi" }),
    )
    .await;
    assert_eq!(
        deleted["id"], replaced["id"],
        "the one key left needs no provider"
    );
    ok(
        &test,
        owner,
        "organization_key.delete",
        json!({ "harness": "codex" }),
    )
    .await;
    let keys = ok(&test, owner, "organization_key.list", json!({})).await;
    assert!(listed(&keys).is_empty(), "{keys}");
    assert_eq!(
        count(
            &test,
            "SELECT count(*) FROM secret WHERE name LIKE 'GREMLET_ORGANIZATION_KEY_%'"
        )
        .await,
        0,
        "each deleted or replaced key takes its secret with it"
    );
    test.drop().await;
}

/// TMW-97 (D28 with D67; section 10.4): the oh-my-pi worker reports every provider it is signed
/// in to; each one is listed with its own notice and acknowledgement, and exactly one is the
/// login Gremlet uses: the first acknowledged, until someone who manages the worker chooses
/// another. A provider the worker stops reporting expires, an unreadable report leaves the
/// logins unknown, and signing out the chosen login leaves none until another is chosen.
#[tokio::test]
async fn an_oh_my_pi_worker_lists_each_provider_and_uses_the_chosen_one() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let owner = &org.principal;
    let plain = member(&test, &org, "plain", Role::Member).await;
    let worker = shared_worker(&test, &org, "office-box").await;
    let codex = acknowledged(&test, owner, worker, "oh_my_pi", Some("openai-codex")).await;
    let grok = acknowledged(&test, owner, worker, "oh_my_pi", Some("xai-oauth")).await;
    report(
        &test,
        worker,
        vec![signed_in_to(&["anthropic", "openai-codex", "xai-oauth"])],
    )
    .await;

    let pi = |listed: Vec<Value>| -> Vec<(String, bool, bool, String)> {
        listed
            .into_iter()
            .filter(|l| l["harness"] == "oh_my_pi")
            .map(|l| {
                (
                    l["provider"].as_str().expect("provider").to_owned(),
                    l["acknowledged"].as_bool().expect("acknowledged"),
                    l["chosen"].as_bool().expect("chosen"),
                    l["state"].as_str().expect("state").to_owned(),
                )
            })
            .collect()
    };
    let row = |provider: &str, acknowledged: bool, chosen: bool, state: &str| {
        (provider.to_owned(), acknowledged, chosen, state.to_owned())
    };
    let listed = logins(&test, owner, worker).await;
    assert_eq!(
        pi(listed.clone()),
        [
            row("anthropic", false, false, "signed_in"),
            row("openai-codex", true, true, "signed_in"),
            row("xai-oauth", true, false, "signed_in"),
        ]
    );
    let anthropic = listed
        .iter()
        .find(|l| l["provider"] == "anthropic")
        .expect("the anthropic login");
    assert_eq!(anthropic["notice"]["confirmation"], "anthropic");
    assert_eq!(anthropic["blocked"], "needs_acknowledgement");
    assert!(matches!(
        credential_on(&test, &org, Harness::OhMyPi, worker).await,
        Some(Credential::Login(login)) if login.account_id == account_id(&codex)
    ));

    let choose = json!({ "worker_id": worker, "harness": "oh_my_pi", "provider": "xai-oauth" });
    refused(
        &test,
        &plain,
        "worker_login.choose",
        choose.clone(),
        ErrorCode::Forbidden,
    )
    .await;
    refused(
        &test,
        owner,
        "worker_login.choose",
        json!({ "worker_id": worker, "harness": "oh_my_pi", "provider": "anthropic" }),
        ErrorCode::NotFound,
    )
    .await;
    let chosen = ok(&test, owner, "worker_login.choose", choose).await;
    assert_eq!(
        (&chosen["provider"], &chosen["chosen"]),
        (&json!("xai-oauth"), &json!(true))
    );
    assert!(matches!(
        credential_on(&test, &org, Harness::OhMyPi, worker).await,
        Some(Credential::Login(login)) if login.account_id == account_id(&grok)
    ));
    assert_eq!(
        count(
            &test,
            "SELECT count(*) FROM audit_event WHERE operation = 'worker_login.choose' AND decision = 'allowed'"
        )
        .await,
        1,
        "the choice is audited"
    );

    report(&test, worker, vec![signed_in_to(&["xai-oauth"])]).await;
    assert_eq!(
        pi(logins(&test, owner, worker).await),
        [
            row("anthropic", false, false, "expired"),
            row("openai-codex", true, false, "expired"),
            row("xai-oauth", true, true, "signed_in"),
        ],
        "a provider no longer reported was signed in, so it expired"
    );
    report(
        &test,
        worker,
        vec![state(Harness::OhMyPi, PresenceState::Unknown)],
    )
    .await;
    assert!(
        pi(logins(&test, owner, worker).await)
            .iter()
            .all(|(_, _, _, state)| state == "unknown"),
        "a report the worker could not read leaves every provider unknown"
    );
    assert_eq!(
        credential_on(&test, &org, Harness::OhMyPi, worker).await,
        None
    );

    report(
        &test,
        worker,
        vec![signed_in_to(&["openai-codex", "xai-oauth"])],
    )
    .await;
    ok(
        &test,
        owner,
        "worker_login.sign_out",
        json!({ "worker_id": worker, "harness": "oh_my_pi", "provider": "xai-oauth" }),
    )
    .await;
    assert_eq!(
        credential_on(&test, &org, Harness::OhMyPi, worker).await,
        None,
        "signing out the chosen login leaves none until another is chosen"
    );
    ok(
        &test,
        owner,
        "worker_login.choose",
        json!({ "worker_id": worker, "harness": "oh_my_pi", "provider": "openai-codex" }),
    )
    .await;
    assert!(matches!(
        credential_on(&test, &org, Harness::OhMyPi, worker).await,
        Some(Credential::Login(login)) if login.account_id == account_id(&codex)
    ));
    test.drop().await;
}

/// TMW-113: choosing a worker's oh-my-pi login answers a client error that says what to do, or
/// succeeds, and never fails on the server: before the login is acknowledged, before the worker
/// has connected and reported it, when it is already the chosen one, after it was removed, and
/// when two people choose different logins at once.
#[tokio::test(flavor = "multi_thread")]
async fn us_07_choosing_a_login_never_fails_on_the_server() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let owner = &org.principal;
    let worker = personal_worker(&test, owner, "ABCD2345").await;
    let choose = |provider: &str| json!({ "worker_id": worker, "harness": "oh_my_pi", "provider": provider });

    let message = refused(
        &test,
        owner,
        "worker_login.choose",
        choose("openai-codex"),
        ErrorCode::NotFound,
    )
    .await;
    assert!(message.contains("acknowledge it first"), "{message}");

    let codex = acknowledged(&test, owner, worker, "oh_my_pi", Some("openai-codex")).await;
    assert_eq!(
        codex["chosen"], true,
        "the first acknowledged login is the chosen one"
    );
    assert_eq!(
        codex["state"], "signed_out",
        "the worker has reported nothing yet"
    );
    let again = ok(&test, owner, "worker_login.choose", choose("openai-codex")).await;
    assert_eq!(
        (&again["provider"], &again["chosen"]),
        (&json!("openai-codex"), &json!(true)),
        "choosing the chosen login again succeeds"
    );

    acknowledged(&test, owner, worker, "oh_my_pi", Some("xai-oauth")).await;
    let grok = ok(&test, owner, "worker_login.choose", choose("xai-oauth")).await;
    assert_eq!(
        grok["chosen"], true,
        "a login is chosen before the worker reports it"
    );
    let chosen = |listed: Vec<Value>| -> Vec<String> {
        listed
            .into_iter()
            .filter(|l| l["harness"] == "oh_my_pi" && l["chosen"] == true)
            .map(|l| l["provider"].as_str().expect("provider").to_owned())
            .collect()
    };
    assert_eq!(chosen(logins(&test, owner, worker).await), ["xai-oauth"]);

    for round in 0..10 {
        let (first, second) = tokio::join!(
            call(&test, owner, "worker_login.choose", choose("openai-codex")),
            call(&test, owner, "worker_login.choose", choose("xai-oauth")),
        );
        first.unwrap_or_else(|error| panic!("round {round}, openai-codex: {error}"));
        second.unwrap_or_else(|error| panic!("round {round}, xai-oauth: {error}"));
        assert_eq!(
            chosen(logins(&test, owner, worker).await).len(),
            1,
            "round {round}: one login is chosen"
        );
    }

    report(
        &test,
        worker,
        vec![signed_in_to(&["openai-codex", "xai-oauth"])],
    )
    .await;
    ok(&test, owner, "worker_login.choose", choose("openai-codex")).await;
    ok(&test, owner, "worker_login.choose", choose("openai-codex")).await;
    ok(&test, owner, "worker_login.sign_out", choose("xai-oauth")).await;
    let message = refused(
        &test,
        owner,
        "worker_login.choose",
        choose("xai-oauth"),
        ErrorCode::NotFound,
    )
    .await;
    assert!(message.contains("acknowledge it first"), "{message}");
    assert_eq!(chosen(logins(&test, owner, worker).await), ["openai-codex"]);
    assert!(
        count(
            &test,
            "SELECT count(*) FROM audit_event WHERE operation = 'worker_login.choose' AND decision = 'allowed' AND summary LIKE '%already the chosen one%'"
        )
        .await
            >= 2,
        "a choice of the chosen login is audited as such"
    );
    test.drop().await;
}

/// The credentials rule for reads: owners and admins list every worker's logins and the
/// organization's keys; any other member lists the logins of the workers they own and, without
/// the notice, those of the shared workers, nothing of another member's personal worker, and no
/// key. The same holds through a bearer token and for a team acting for that member.
#[tokio::test]
async fn a_plain_member_reads_only_their_own_and_the_shared_workers_logins_and_no_key() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let owner = &org.principal;
    let admin = member(&test, &org, "ada", Role::Admin).await;
    let mia = member(&test, &org, "mia", Role::Member).await;
    let bo = member(&test, &org, "bo", Role::Member).await;
    let shared = shared_worker(&test, &org, "office-box").await;
    let mias = personal_worker(&test, &mia, "MXAW2345").await;
    let bos = personal_worker(&test, &bo, "BXWK2345").await;
    acknowledged(&test, owner, shared, "codex", None).await;
    acknowledged(&test, &mia, mias, "codex", None).await;
    acknowledged(&test, &bo, bos, "codex", None).await;
    report(
        &test,
        bos,
        vec![state(Harness::ClaudeCode, PresenceState::SignedIn)],
    )
    .await;
    ok(
        &test,
        owner,
        "organization_key.set",
        json!({ "harness": "codex", "api_key": "sk-test-not-a-real-key" }),
    )
    .await;

    let every = |principal: &Principal| {
        let (test, principal) = (&test, principal.clone());
        async move {
            ok(test, &principal, "worker_login.list", json!({})).await["items"]
                .as_array()
                .expect("items")
                .clone()
        }
    };
    let on = |logins: &[Value], worker: WorkerId| -> Vec<Value> {
        logins
            .iter()
            .filter(|login| login["worker_id"] == json!(worker))
            .cloned()
            .collect()
    };
    for manager in [owner, &admin] {
        let logins = every(manager).await;
        for worker in [shared, mias, bos] {
            assert!(!on(&logins, worker).is_empty(), "{worker}: {logins:?}");
        }
        assert_eq!(on(&logins, bos).len(), 2, "the reported login too");
        assert!(logins.iter().all(|login| login["notice"].is_object()));
        let keys = ok(&test, manager, "organization_key.list", json!({})).await;
        assert_eq!(keys["items"].as_array().expect("items").len(), 1);
    }

    let logins = every(&mia).await;
    assert!(
        on(&logins, bos).is_empty(),
        "another member's personal worker: {logins:?}"
    );
    assert_eq!(on(&logins, mias).len(), 1);
    assert!(on(&logins, mias)[0]["notice"].is_object());
    assert_eq!(on(&logins, shared).len(), 1);
    let login = &on(&logins, shared)[0];
    assert!(
        login["notice"].is_null(),
        "no notice on a shared worker: {login}"
    );
    assert_eq!(login["harness"], "codex");
    assert_eq!(login["state"], "signed_out");
    assert!(login["limits"].is_array());
    assert_eq!(logins.len(), 2);
    assert!(self::logins(&test, &mia, bos).await.is_empty());
    let coverage = |principal: &Principal, worker: Option<WorkerId>| {
        let (test, principal) = (&test, principal.clone());
        async move {
            let input = worker.map_or_else(|| json!({}), |worker| json!({ "worker_id": worker }));
            ok(test, &principal, "worker_login.list", input).await["organization_keys"].clone()
        }
    };
    let codex_only = json!({ "claude_code": false, "codex": true, "oh_my_pi": false });
    for worker in [mias, shared] {
        assert_eq!(coverage(&mia, Some(worker)).await, codex_only, "{worker}");
    }
    assert_eq!(coverage(&mia, None).await, codex_only);
    assert!(
        coverage(&mia, Some(bos)).await.is_null(),
        "nothing about another member's personal worker"
    );
    assert_eq!(coverage(owner, Some(bos)).await, codex_only);
    refused(
        &test,
        &mia,
        "organization_key.list",
        json!({}),
        ErrorCode::Forbidden,
    )
    .await;

    let Principal::Member { user_id, .. } = mia else {
        unreachable!("mia is a member");
    };
    let session = gremlet_ops::new_session_token();
    test.database()
        .system()
        .create_session(
            Uuid::now_v7(),
            user_id.uuid(),
            &session.hash,
            "cli",
            time::OffsetDateTime::now_utc() + time::Duration::days(1),
        )
        .await
        .expect("a session");
    let bearer = test
        .platform
        .authenticate(
            &session.token,
            Some(org.id),
            gremlet_ops::credentials::Audience::Api,
        )
        .await
        .expect("mia's token")
        .principal;
    assert_eq!(every(&bearer).await, logins);
    refused(
        &test,
        &bearer,
        "organization_key.list",
        json!({}),
        ErrorCode::Forbidden,
    )
    .await;

    let team = Principal::Team(Box::new(TeamCaller {
        org_id: org.id,
        team_id: TeamId::new(),
        agent_id: AgentId::new(),
        agent: "lead".to_owned(),
        lead: true,
        extra_tools: Vec::new(),
        run_id: RunId::new(),
        attempt: 1,
        issue_id: IssueId::new(),
        member_id: member_of(&mia),
        groups: Vec::new(),
        projects: Vec::new(),
        teams: Vec::new(),
    }));
    for name in [
        "worker_login.list",
        "organization_key.list",
        "usage.summary",
    ] {
        let error = call(&test, &team, name, json!({}))
            .await
            .expect_err("no team tool reads credentials");
        assert_eq!(error.code, ErrorCode::Forbidden, "{name}: {error}");
    }
    test.drop().await;
}
