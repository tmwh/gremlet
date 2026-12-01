//! Harness accounts through the operation registry (US-07, AGT-4, AGT-17, GOV-11;
//! architecture section 10.4): adding, seeing, and removing accounts of each kind, provider
//! notices and their acknowledgement, the sign-in terminal's ticket, presence as workers
//! report it, the rule for unofficial clients, and the accounts a run may use. An account is
//! its member's alone: another member, an admin included, can neither see nor use it.
//!
//! The placement halves of US-07.3 and US-07.4 (an issue that does not start on a worker and
//! says why) wait for the scheduler (WP-06); what is proved here is the query it places by.

use std::time::SystemTime;

use gremlet_core::ErrorCode;
use gremlet_core::id::{AccountId, MemberId, OrganizationId, TerminalId, UserId, WorkerId};
use gremlet_core::model::{Harness, Role, Via, WorkerAvailability};
use gremlet_core::principal::Principal;
use gremlet_core::worker::{AccountReport, Connection, WorkerStore, parse_sign_in_ticket};
use gremlet_ops::accounts::candidates;
use gremlet_ops::testing::{TestOrganization, TestPlatform};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

const WORKER: &str = "wkr_019ad6a0c3e47b2a9f1d5e8c4b7a6d30";
const API_KEY: &str = "[redacted]";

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
    let Principal::Member { org_id, .. } = org.principal;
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
    let Principal::Member { member_id, .. } = principal;
    *member_id
}

fn org_of(principal: &Principal) -> OrganizationId {
    let Principal::Member { org_id, .. } = principal;
    *org_id
}

/// A subscription account of the caller, its current notice acknowledged.
async fn acknowledged(
    test: &TestPlatform,
    principal: &Principal,
    harness: &str,
    provider: Option<&str>,
    label: &str,
) -> Value {
    let mut input = json!({ "harness": harness, "kind": "subscription", "label": label });
    if let Some(provider) = provider {
        input["provider"] = json!(provider);
    }
    let account = ok(test, principal, "account.create", input).await;
    ok(
        test,
        principal,
        "account.acknowledge",
        json!({ "account_id": account["id"], "notice_version": account["notice"]["version"],
            "confirmation": account["notice"]["confirmation"] }),
    )
    .await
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
        },
    )
    .await
    .expect("connected");
    db.set_accounts(&credential, connection_id, accounts, SystemTime::now())
        .await
        .expect("account homes recorded");
}

fn account_id(account: &Value) -> AccountId {
    account["id"]
        .as_str()
        .expect("id")
        .parse()
        .expect("an account id")
}

fn signed_in(account: &Value) -> AccountReport {
    AccountReport {
        account_id: account_id(account),
        state: gremlet_core::model::PresenceState::SignedIn,
    }
}

async fn candidate_ids(
    test: &TestPlatform,
    principal: &Principal,
    harness: Harness,
    worker: WorkerId,
) -> Vec<AccountId> {
    let mut tenant = test
        .database()
        .begin_tenant(org_of(principal).uuid())
        .await
        .expect("tenant");
    let found = candidates(&mut tenant, member_of(principal), harness)
        .await
        .expect("candidates");
    tenant.commit().await.expect("commit");
    found
        .into_iter()
        .filter(|candidate| candidate.usable_on(worker))
        .map(|candidate| candidate.account_id)
        .collect()
}

async fn count(test: &TestPlatform, sql: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
        .fetch_one(test.database().pool())
        .await
        .expect("count")
}

#[tokio::test]
async fn a_member_adds_sees_and_removes_an_account_of_each_kind() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let owner = &org.principal;

    let subscription = ok(
        &test,
        owner,
        "account.create",
        json!({ "harness": "claude_code", "kind": "subscription", "label": "Work Claude" }),
    )
    .await;
    assert_eq!(subscription["provider"], "anthropic");
    assert_eq!(subscription["official_client"], true);
    assert_eq!(subscription["blocked"], "needs_acknowledgement");
    assert_eq!(subscription["notice"]["kind"], "terms");
    assert_eq!(subscription["notice"]["version"], 1);
    assert_eq!(subscription["presence"], json!([]));

    let key = ok(
        &test,
        owner,
        "account.create",
        json!({ "harness": "codex", "kind": "api_key", "label": "Codex key", "api_key": API_KEY }),
    )
    .await;
    assert_eq!(key["provider"], "openai");
    assert_eq!(key["blocked"], Value::Null);
    assert_eq!(key["notice"], Value::Null);
    assert!(!key.to_string().contains(API_KEY));

    let listed = ok(&test, owner, "account.list", json!({})).await;
    assert!(!listed.to_string().contains(API_KEY));
    let labels: Vec<&str> = listed["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|a| a["label"].as_str().expect("label"))
        .collect();
    assert_eq!(labels, ["Work Claude", "Codex key"]);

    // The key is the member's secret, sealed; it is not one of the secrets runs receive by
    // name, and no row anywhere holds it in plain text.
    let mine = ok(
        &test,
        owner,
        "secret.list",
        json!({ "member_id": member_of(owner) }),
    )
    .await;
    assert_eq!(mine["items"], json!([]));
    assert_eq!(
        count(&test, "SELECT count(*) FROM secret WHERE scope = 'member'").await,
        1
    );
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT relname::text FROM pg_class WHERE relnamespace = 'public'::regnamespace AND relkind IN ('r', 'p')",
    )
    .fetch_all(test.database().pool())
    .await
    .expect("catalog");
    for table in tables {
        let sql = format!(
            "SELECT count(*) FROM {table} t WHERE t::text LIKE '%{API_KEY}%' OR position(convert_to('{API_KEY}', 'UTF8') IN convert_to(t::text, 'UTF8')) > 0"
        );
        assert_eq!(
            count(&test, &sql).await,
            0,
            "{table} holds the key in plain text"
        );
    }

    assert_eq!(
        refused(
            &test,
            owner,
            "account.create",
            json!({ "harness": "claude_code", "kind": "subscription", "label": "Work Claude" }),
            ErrorCode::Conflict
        )
        .await,
        "you already have an account with this label"
    );
    refused(&test, owner, "account.create",
        json!({ "harness": "claude_code", "kind": "subscription", "label": "x", "provider": "openai" }),
        ErrorCode::InvalidInput).await;
    refused(
        &test,
        owner,
        "account.create",
        json!({ "harness": "oh_my_pi", "kind": "subscription", "label": "x" }),
        ErrorCode::InvalidInput,
    )
    .await;
    refused(
        &test,
        owner,
        "account.create",
        json!({ "harness": "codex", "kind": "api_key", "label": "x" }),
        ErrorCode::InvalidInput,
    )
    .await;
    refused(
        &test,
        owner,
        "account.create",
        json!({ "harness": "codex", "kind": "subscription", "label": "x", "api_key": API_KEY }),
        ErrorCode::InvalidInput,
    )
    .await;
    refused(
        &test,
        owner,
        "account.sign_in",
        json!({ "account_id": key["id"], "worker_id": WORKER }),
        ErrorCode::InvalidInput,
    )
    .await;

    let removed = ok(
        &test,
        owner,
        "account.delete",
        json!({ "account_id": key["id"] }),
    )
    .await;
    assert_eq!(removed["id"], key["id"]);
    assert_eq!(
        count(&test, "SELECT count(*) FROM secret").await,
        0,
        "the key went with it"
    );
    ok(
        &test,
        owner,
        "account.delete",
        json!({ "account_id": subscription["id"] }),
    )
    .await;
    assert_eq!(
        ok(&test, owner, "account.list", json!({})).await["items"],
        json!([])
    );
    refused(
        &test,
        owner,
        "account.delete",
        json!({ "account_id": subscription["id"] }),
        ErrorCode::NotFound,
    )
    .await;
    test.drop().await;
}

#[tokio::test]
async fn another_member_of_the_organization_can_neither_see_nor_use_an_account() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    test.account_fixtures(&org).await;
    let owner = &org.principal;
    let other = member(&test, &org, "other", Role::Member).await;
    let admin = member(&test, &org, "admin", Role::Admin).await;
    let account = acknowledged(&test, owner, "claude_code", None, "Owner Claude").await;
    let worker: WorkerId = WORKER.parse().expect("worker id");
    report(&test, worker, vec![signed_in(&account)]).await;

    for principal in [&other, &admin] {
        let listed = ok(&test, principal, "account.list", json!({})).await;
        assert_eq!(
            listed["items"],
            json!([]),
            "only the owner lists their accounts"
        );
        for (name, input) in [
            (
                "account.acknowledge",
                json!({ "account_id": account["id"], "notice_version": 1 }),
            ),
            (
                "account.sign_in",
                json!({ "account_id": account["id"], "worker_id": WORKER }),
            ),
            ("account.delete", json!({ "account_id": account["id"] })),
        ] {
            assert_eq!(
                refused(&test, principal, name, input, ErrorCode::NotFound).await,
                "there is no such account",
                "{name} by another member"
            );
        }
        assert!(
            candidate_ids(&test, principal, Harness::ClaudeCode, worker)
                .await
                .is_empty(),
            "another member's run never uses this account"
        );
    }
    assert_eq!(
        candidate_ids(&test, owner, Harness::ClaudeCode, worker).await,
        [account_id(&account)]
    );
    test.drop().await;
}

/// US-07.2, the platform's half: a subscription cannot be signed in or used until its owner
/// acknowledges the current notice; for oh-my-pi the notice is a risk warning the member
/// confirms by typing the provider's name. The dialog that shows it is WP-40's.
#[tokio::test]
async fn us_07_2_a_subscription_is_unusable_until_its_notice_is_acknowledged() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    test.account_fixtures(&org).await;
    let owner = &org.principal;
    let worker: WorkerId = WORKER.parse().expect("worker id");
    let account = ok(
        &test,
        owner,
        "account.create",
        json!({ "harness": "claude_code", "kind": "subscription", "label": "Work Claude" }),
    )
    .await;
    report(&test, worker, vec![signed_in(&account)]).await;
    assert!(
        candidate_ids(&test, owner, Harness::ClaudeCode, worker)
            .await
            .is_empty(),
        "an unacknowledged subscription is not a candidate, even where it is signed in"
    );
    let reason = refused(
        &test,
        owner,
        "account.sign_in",
        json!({ "account_id": account["id"], "worker_id": WORKER }),
        ErrorCode::Forbidden,
    )
    .await;
    assert!(reason.contains("account.acknowledge"), "{reason}");
    refused(
        &test,
        owner,
        "account.acknowledge",
        json!({ "account_id": account["id"], "notice_version": 2 }),
        ErrorCode::Conflict,
    )
    .await;

    let acked = ok(
        &test,
        owner,
        "account.acknowledge",
        json!({ "account_id": account["id"], "notice_version": 1 }),
    )
    .await;
    assert_eq!(acked["blocked"], Value::Null);
    assert_eq!(acked["acknowledged_version"], 1);
    assert_eq!(
        candidate_ids(&test, owner, Harness::ClaudeCode, worker).await,
        [account_id(&account)]
    );
    let text = account["notice"]["text"].as_str().expect("text");
    let hash: String = Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let stored: Vec<u8> = sqlx::query_scalar("SELECT text_hash FROM account_acknowledgement")
        .fetch_one(test.database().pool())
        .await
        .expect("acknowledgement");
    assert_eq!(stored, Sha256::digest(text.as_bytes()).to_vec());
    let audited: String = sqlx::query_scalar(
        "SELECT summary FROM audit_event WHERE operation = 'account.acknowledge'",
    )
    .fetch_one(test.database().pool())
    .await
    .expect("audit row");
    assert!(
        audited
            .contains("account.notice_acknowledged claude_code anthropic terms notice version 1")
    );
    assert!(
        audited.contains(&hash),
        "the audit log names the exact text shown"
    );

    let risky = ok(&test, owner, "account.create",
        json!({ "harness": "oh_my_pi", "provider": "anthropic", "kind": "subscription", "label": "Pi Claude" })).await;
    assert_eq!(risky["official_client"], false);
    assert_eq!(risky["notice"]["kind"], "risk");
    assert_eq!(risky["notice"]["confirmation"], "anthropic");
    assert!(
        risky["notice"]["text"]
            .as_str()
            .expect("text")
            .contains("Anthropic may restrict or ban the account")
    );
    refused(
        &test,
        owner,
        "account.acknowledge",
        json!({ "account_id": risky["id"], "notice_version": 1 }),
        ErrorCode::InvalidInput,
    )
    .await;
    refused(
        &test,
        owner,
        "account.acknowledge",
        json!({ "account_id": risky["id"], "notice_version": 1, "confirmation": "yes" }),
        ErrorCode::InvalidInput,
    )
    .await;
    let accepted = ok(
        &test,
        owner,
        "account.acknowledge",
        json!({ "account_id": risky["id"], "notice_version": 1, "confirmation": "Anthropic" }),
    )
    .await;
    assert_eq!(accepted["blocked"], Value::Null);
    test.drop().await;
}

#[tokio::test]
async fn a_sign_in_ticket_opens_its_terminal_once_and_only_in_its_organization() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let bravo = test.organization("bravo", "BRV").await;
    test.account_fixtures(&org).await;
    let owner = &org.principal;
    let account = acknowledged(&test, owner, "codex", None, "Work Codex").await;
    let terminal = ok(
        &test,
        owner,
        "account.sign_in",
        json!({ "account_id": account["id"], "worker_id": WORKER }),
    )
    .await;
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
    let (named, hash) = parse_sign_in_ticket(ticket).expect("a ticket");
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
    assert_eq!(opened.account_id, account_id(&account));
    assert_eq!(opened.worker_id.to_string(), WORKER);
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

    let later = ok(
        &test,
        owner,
        "account.sign_in",
        json!({ "account_id": account["id"], "worker_id": WORKER }),
    )
    .await;
    let (_, later_hash) =
        parse_sign_in_ticket(later["ticket"].as_str().expect("ticket")).expect("ticket");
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

#[tokio::test]
async fn a_member_signs_in_only_on_the_organizations_workers_or_their_own() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let other = member(&test, &org, "other", Role::Member).await;
    test.open_worker_pairing("PERS2345", "others-laptop").await;
    let laptop = ok(
        &test,
        &other,
        "worker_pairing.confirm",
        json!({ "code": "PERS-2345", "owner": "me" }),
    )
    .await;
    let account = acknowledged(&test, &org.principal, "claude_code", None, "Work Claude").await;
    let reason = refused(
        &test,
        &org.principal,
        "account.sign_in",
        json!({ "account_id": account["id"], "worker_id": laptop["id"] }),
        ErrorCode::Forbidden,
    )
    .await;
    assert!(reason.contains("another member's own"), "{reason}");
    refused(
        &test,
        &org.principal,
        "account.sign_in",
        json!({ "account_id": account["id"], "worker_id": WorkerId::new() }),
        ErrorCode::NotFound,
    )
    .await;
    test.drop().await;
}

#[tokio::test]
async fn workers_report_presence_and_a_home_signed_out_after_signing_in_has_expired() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let bravo = test.organization("bravo", "BRV").await;
    test.account_fixtures(&org).await;
    let owner = &org.principal;
    let worker: WorkerId = WORKER.parse().expect("worker id");
    let account = acknowledged(&test, owner, "claude_code", None, "Work Claude").await;
    let foreign = acknowledged(&test, &bravo.principal, "claude_code", None, "Bravo Claude").await;
    let state = |s| AccountReport {
        account_id: account_id(&account),
        state: s,
    };
    use gremlet_core::model::PresenceState::{SignedIn, SignedOut, Unknown};

    report(&test, worker, vec![state(SignedOut), signed_in(&foreign)]).await;
    let presence_of = |listed: &Value, wanted: &Value| {
        listed["items"]
            .as_array()
            .expect("items")
            .iter()
            .find(|a| a["id"] == wanted["id"])
            .expect("the account is listed")["presence"]
            .clone()
    };
    let presence = |listed: &Value| presence_of(listed, &account);
    let listed = ok(&test, owner, "account.list", json!({})).await;
    assert_eq!(presence(&listed)[0]["worker_id"], WORKER);
    assert_eq!(presence(&listed)[0]["state"], "signed_out");
    let theirs = ok(&test, &bravo.principal, "account.list", json!({})).await;
    assert_eq!(
        presence_of(&theirs, &foreign),
        json!([]),
        "another organization's account is not recorded"
    );

    report(&test, worker, vec![state(SignedIn)]).await;
    assert_eq!(
        presence(&ok(&test, owner, "account.list", json!({})).await)[0]["state"],
        "signed_in"
    );
    report(&test, worker, vec![state(Unknown)]).await;
    assert_eq!(
        presence(&ok(&test, owner, "account.list", json!({})).await)[0]["state"],
        "unknown"
    );
    report(&test, worker, vec![state(SignedIn)]).await;
    report(&test, worker, vec![state(SignedOut)]).await;
    assert_eq!(
        presence(&ok(&test, owner, "account.list", json!({})).await)[0]["state"],
        "expired"
    );
    assert!(
        candidate_ids(&test, owner, Harness::ClaudeCode, worker)
            .await
            .is_empty()
    );
    report(&test, worker, vec![state(SignedOut)]).await;
    assert_eq!(
        presence(&ok(&test, owner, "account.list", json!({})).await)[0]["state"],
        "expired"
    );
    report(&test, worker, Vec::new()).await;
    assert_eq!(
        presence(&ok(&test, owner, "account.list", json!({})).await),
        json!([])
    );
    test.drop().await;
}

/// US-07.3, the platform's half: with member B's account present and member A's absent on a
/// worker, none of A's accounts is usable there, and B's never is for A. That A's issue then
/// does not start there and says why is the scheduler's (WP-06).
#[tokio::test]
async fn us_07_3_a_run_may_use_only_its_responsible_members_accounts() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    test.account_fixtures(&org).await;
    let a = member(&test, &org, "alice", Role::Member).await;
    let b = member(&test, &org, "bob", Role::Member).await;
    let worker: WorkerId = WORKER.parse().expect("worker id");
    acknowledged(&test, &a, "claude_code", None, "Alice Claude").await;
    let bobs = acknowledged(&test, &b, "claude_code", None, "Bob Claude").await;
    report(&test, worker, vec![signed_in(&bobs)]).await;
    assert!(
        candidate_ids(&test, &a, Harness::ClaudeCode, worker)
            .await
            .is_empty()
    );
    assert_eq!(
        candidate_ids(&test, &b, Harness::ClaudeCode, worker).await,
        [account_id(&bobs)]
    );

    let key = ok(&test, &a, "account.create",
        json!({ "harness": "claude_code", "kind": "api_key", "label": "Alice key", "api_key": "sk-alice" })).await;
    assert_eq!(
        candidate_ids(&test, &a, Harness::ClaudeCode, worker).await,
        [account_id(&key)],
        "an API key works on a worker nobody signed in to"
    );
    test.drop().await;
}

/// US-07.4, the platform's half: when an admin forbids unofficial clients, oh-my-pi
/// subscription accounts cannot be added or signed in and are not candidates for new runs;
/// API keys and official clients are unaffected. Placement by it is WP-06's.
#[tokio::test]
async fn us_07_4_forbidding_unofficial_clients_blocks_oh_my_pi_subscriptions() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    test.account_fixtures(&org).await;
    let owner = &org.principal;
    let plain = member(&test, &org, "plain", Role::Member).await;
    let worker: WorkerId = WORKER.parse().expect("worker id");
    let pi = acknowledged(&test, owner, "oh_my_pi", Some("anthropic"), "Pi Claude").await;
    let key = ok(&test, owner, "account.create",
        json!({ "harness": "oh_my_pi", "provider": "anthropic", "kind": "api_key", "label": "Pi key",
            "api_key": "sk-pi" })).await;
    report(&test, worker, vec![signed_in(&pi)]).await;
    assert_eq!(
        candidate_ids(&test, owner, Harness::OhMyPi, worker).await,
        [account_id(&pi), account_id(&key)]
    );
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

    let reason = refused(&test, owner, "account.create",
        json!({ "harness": "oh_my_pi", "provider": "google", "kind": "subscription", "label": "Pi Gemini" }),
        ErrorCode::Forbidden).await;
    assert!(reason.contains("forbids"), "{reason}");
    refused(
        &test,
        owner,
        "account.sign_in",
        json!({ "account_id": pi["id"], "worker_id": WORKER }),
        ErrorCode::Forbidden,
    )
    .await;
    let gemini_key = ok(&test, owner, "account.create",
        json!({ "harness": "oh_my_pi", "provider": "google", "kind": "api_key", "label": "Pi Gemini key", "api_key": "sk-g" })).await;
    acknowledged(&test, owner, "claude_code", None, "Work Claude").await;
    let listed = ok(&test, owner, "account.list", json!({})).await;
    let blocked: Vec<(&str, &Value)> = listed["items"]
        .as_array()
        .expect("items")
        .iter()
        .filter(|a| a["label"] != "Fixture Claude" && a["label"] != "Spare Claude")
        .map(|a| (a["label"].as_str().expect("label"), &a["blocked"]))
        .collect();
    assert_eq!(
        blocked[0],
        ("Pi Claude", &json!("unofficial_client_forbidden"))
    );
    assert!(blocked[1..].iter().all(|(_, b)| b.is_null()), "{blocked:?}");
    assert_eq!(
        candidate_ids(&test, owner, Harness::OhMyPi, worker).await,
        [account_id(&key), account_id(&gemini_key)],
        "only oh-my-pi's API keys remain candidates"
    );

    ok(
        &test,
        owner,
        "organization_settings.update",
        json!({ "unofficial_client_logins": "allowed" }),
    )
    .await;
    assert!(
        candidate_ids(&test, owner, Harness::OhMyPi, worker)
            .await
            .contains(&account_id(&pi))
    );
    let audited: Vec<String> = sqlx::query_scalar(
        "SELECT decision FROM audit_event WHERE operation = 'organization_settings.update' ORDER BY seq",
    )
    .fetch_all(test.database().pool())
    .await
    .expect("audit");
    assert_eq!(audited, ["denied", "allowed", "allowed"]);
    test.drop().await;
}

/// A member's own secrets and accounts are theirs to see: their change events carry the
/// member's own audience, and the organization's feed, which every member reads, never
/// carries them. The feed releases a transaction only once every older transaction on the
/// database server has ended (architecture section 11.3), so the test reads it until it has
/// passed the last write rather than once.
#[tokio::test]
async fn another_members_feed_never_carries_a_members_secrets_or_accounts() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    test.account_fixtures(&org).await;
    let owner = &org.principal;
    let other = member(&test, &org, "other", Role::Member).await;
    ok(
        &test,
        owner,
        "secret.set",
        json!({ "name": "OWNER_PRIVATE_TOKEN", "value": "v", "member_id": member_of(owner) }),
    )
    .await;
    ok(
        &test,
        owner,
        "secret.set",
        json!({ "name": "ORG_SHARED_TOKEN", "value": "v" }),
    )
    .await;
    let account = acknowledged(&test, owner, "claude_code", None, "Owner Private Claude").await;
    ok(
        &test,
        owner,
        "account.sign_in",
        json!({ "account_id": account["id"], "worker_id": WORKER }),
    )
    .await;
    ok(
        &test,
        owner,
        "account.delete",
        json!({ "account_id": account["id"] }),
    )
    .await;

    let private: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM change_event WHERE entity_type IN ('harness_account', 'account_acknowledgement', 'sign_in_terminal') OR data->>'name' = 'OWNER_PRIVATE_TOKEN'",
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
    assert!(text.contains("ORG_SHARED_TOKEN"), "the feed works: {text}");
    for private in [
        "OWNER_PRIVATE_TOKEN",
        "Owner Private Claude",
        "harness_account",
        "account_acknowledgement",
        "sign_in_terminal",
    ] {
        assert!(
            !text.contains(private),
            "the organization's feed carries {private}: {text}"
        );
    }
    let audiences: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT audience FROM change_event WHERE entity_type IN ('harness_account', 'account_acknowledgement', 'sign_in_terminal') OR data->>'name' = 'OWNER_PRIVATE_TOKEN'",
    )
    .fetch_all(test.database().pool())
    .await
    .expect("audiences");
    assert_eq!(audiences, [format!("member:{}", member_of(owner))]);
    test.drop().await;
}
