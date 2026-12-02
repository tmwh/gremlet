//! Removing a worker through the operation registry (US-05.3, WRK-3, WRK-4; architecture
//! section 4.2): who may remove which worker, what a removal leaves listed, and that removing
//! twice changes nothing. The gateway's half, the closed connection, the refused return and the
//! runs left to the pool's rules, is in the gateway's run tests.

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

/// A worker paired by `principal`: personal unless `owner` is organization.
async fn paired(test: &TestPlatform, principal: &Principal, code: &str, owner: &str) -> Value {
    test.open_worker_pairing(code, &format!("{}-host", code.to_lowercase()))
        .await;
    call(
        test,
        principal,
        "worker_pairing.confirm",
        json!({ "code": code, "owner": owner }),
    )
    .await
    .expect("the pairing is confirmed")
}

async fn remove(
    test: &TestPlatform,
    principal: &Principal,
    worker: &Value,
) -> gremlet_core::Result<Value> {
    call(
        test,
        principal,
        "worker.remove",
        json!({ "id": worker["id"] }),
    )
    .await
}

async fn lookup(
    test: &TestPlatform,
    principal: &Principal,
    code: &str,
) -> gremlet_core::Result<Value> {
    call(
        test,
        principal,
        "worker_pairing.lookup",
        json!({ "code": code }),
    )
    .await
}

/// TMW-104: a member looks at a pairing code before confirming it and sees only the machine's
/// host name, platform, key fingerprint, and the code's expiry. The lookup changes nothing, so the
/// code still confirms, and the fingerprint is the one the confirmed worker has.
#[tokio::test]
async fn a_member_looks_at_a_pairing_code_before_confirming_it() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("alpha", "ALP").await;
    let alice = member(&test, &org, "alice", Role::Member).await;
    test.open_worker_pairing("LKUP2345", "alices-laptop").await;

    let seen = lookup(&test, &alice, "lkup-2345")
        .await
        .expect("a member looks at an open pairing");
    let mut keys: Vec<&str> = seen
        .as_object()
        .expect("an object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        ["arch", "expires_at", "hostname", "key_fingerprint", "os"],
        "{seen}"
    );
    assert_eq!(seen["hostname"], "alices-laptop");
    assert_eq!(seen["os"], "linux");
    assert_eq!(seen["arch"], "x86_64");
    assert!(
        seen["key_fingerprint"]
            .as_str()
            .is_some_and(|f| f.starts_with("SHA256:")),
        "{seen}"
    );

    let worker = call(
        &test,
        &alice,
        "worker_pairing.confirm",
        json!({ "code": "LKUP2345" }),
    )
    .await
    .expect("the code still confirms after a lookup");
    assert_eq!(worker["key_fingerprint"], seen["key_fingerprint"]);
    let error = lookup(&test, &alice, "LKUP2345")
        .await
        .expect_err("a confirmed pairing is no longer open");
    assert_eq!(error.code, ErrorCode::NotFound, "{error}");
}

/// TMW-163 (WRK-3): the member names the worker when confirming its pairing. The name is stored
/// trimmed and listed; a worker confirmed without one goes by its host name; a blank name, one
/// over 100 characters, or one with a control character is refused and leaves the code open.
#[tokio::test]
async fn a_member_names_the_worker_when_confirming_its_pairing() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("alpha", "ALP").await;
    let alice = member(&test, &org, "alice", Role::Member).await;
    test.open_worker_pairing("NAME2345", "alices-laptop").await;
    for name in [json!("   "), json!("x".repeat(101)), json!("Build\nbox")] {
        let error = call(
            &test,
            &alice,
            "worker_pairing.confirm",
            json!({ "code": "NAME2345", "name": name }),
        )
        .await
        .expect_err("the name is refused");
        assert_eq!(error.code, ErrorCode::InvalidInput, "{error}");
    }
    let named = call(
        &test,
        &alice,
        "worker_pairing.confirm",
        json!({ "code": "NAME2345", "name": "  Alice's laptop  " }),
    )
    .await
    .expect("the code is still open and confirms with a name");
    assert_eq!(named["name"], "Alice's laptop");
    assert_eq!(named["hostname"], "alices-laptop");

    let unnamed = paired(&test, &alice, "BARE2345", "me").await;
    assert_eq!(unnamed["name"], "bare2345-host");
    assert_eq!(unnamed["hostname"], "bare2345-host");

    let listed = call(&test, &alice, "worker.list", json!({}))
        .await
        .expect("the workers are listed");
    let names: Vec<(&str, &str)> = listed["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|w| (w["name"].as_str().unwrap(), w["hostname"].as_str().unwrap()))
        .collect();
    assert!(
        names.contains(&("Alice's laptop", "alices-laptop")),
        "{listed}"
    );
    assert!(
        names.contains(&("bare2345-host", "bare2345-host")),
        "{listed}"
    );
}

/// TMW-104, cross-tenant: a pairing another organization confirmed, an expired code, and an
/// unknown code all read as not found and say nothing of the machine.
#[tokio::test]
async fn a_confirmed_expired_or_unknown_pairing_code_shows_nothing() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let bravo = test.organization("bravo-tenant", "BRAVOVAULT").await;
    paired(&test, &bravo.principal, "BRVX2345", "organization").await;
    test.open_worker_pairing("XPRD2345", "expired-host").await;
    sqlx::query(
        "UPDATE worker_pairing SET expires_at = now() - interval '1 second' WHERE code = $1",
    )
    .bind("XPRD2345")
    .execute(test.database().pool())
    .await
    .expect("the pairing expires");

    for code in ["BRVX2345", "XPRD2345", "NNNE2345"] {
        let error = lookup(&test, &alpha.principal, code)
            .await
            .expect_err("no open pairing has this code");
        assert_eq!(error.code, ErrorCode::NotFound, "{code}: {error}");
        let message = error.to_string();
        for leaked in ["bravo", "brvx", "expired-host"] {
            assert!(!message.to_lowercase().contains(leaked), "{message}");
        }
    }
}

/// TMW-104: lookups of codes that match no open pairing are limited per member; another member
/// is not affected, and a code of the wrong length is refused before it counts.
#[tokio::test]
async fn failed_pairing_lookups_are_limited_per_member() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("alpha", "ALP").await;
    let alice = member(&test, &org, "alice", Role::Member).await;
    let bob = member(&test, &org, "bob", Role::Member).await;
    test.open_worker_pairing("REAL2345", "real-host").await;

    let short = lookup(&test, &alice, "ABC")
        .await
        .expect_err("a code has eight characters");
    assert_eq!(short.code, ErrorCode::InvalidInput, "{short}");
    for attempt in 0..10 {
        let error = lookup(&test, &alice, &format!("GSS{attempt}2345"))
            .await
            .expect_err("an unknown code");
        assert_eq!(error.code, ErrorCode::NotFound, "{error}");
    }
    let limited = lookup(&test, &alice, "REAL2345")
        .await
        .expect_err("the eleventh lookup in the window is refused");
    assert_eq!(limited.code, ErrorCode::RateLimited, "{limited}");
    lookup(&test, &bob, "REAL2345")
        .await
        .expect("another member looks the code up");
}

/// US-05.3: owners and admins remove any worker; a member removes only their own personal
/// worker. A removed worker stays listed as revoked, and removing it again keeps the time of the
/// first removal.
#[tokio::test]
async fn us_05_3_owners_and_admins_remove_any_worker_and_a_member_their_own() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("alpha", "ALP").await;
    let owner = org.principal.clone();
    let admin = member(&test, &org, "ada", Role::Admin).await;
    let alice = member(&test, &org, "alice", Role::Member).await;
    let bob = member(&test, &org, "bob", Role::Member).await;
    let shared = paired(&test, &owner, "SHRD2345", "organization").await;
    let alices = paired(&test, &alice, "ALCE2345", "me").await;
    let bobs = paired(&test, &bob, "BBBB2345", "me").await;
    let admins = paired(&test, &admin, "ADMN2345", "organization").await;

    for (who, worker) in [(&bob, &alices), (&bob, &shared), (&alice, &admins)] {
        let error = remove(&test, who, worker)
            .await
            .expect_err("a member removes only their own personal worker");
        assert_eq!(error.code, ErrorCode::Forbidden, "{error}");
    }

    let removed = remove(&test, &alice, &alices)
        .await
        .expect("a member removes their own personal worker");
    assert_eq!(removed["status"], "revoked");
    assert!(!removed["revoked_at"].is_null());
    let again = remove(&test, &alice, &alices)
        .await
        .expect("removing a removed worker is accepted");
    assert_eq!(
        again["revoked_at"], removed["revoked_at"],
        "removing again changes nothing"
    );

    remove(&test, &admin, &bobs)
        .await
        .expect("an admin removes a member's personal worker");
    remove(&test, &owner, &shared)
        .await
        .expect("an owner removes a worker of the organization");

    let listed = call(&test, &bob, "worker.list", json!({}))
        .await
        .expect("worker.list");
    let status = |worker: &Value| {
        listed["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["id"] == worker["id"])
            .map(|item| item["status"].clone())
    };
    for worker in [&shared, &alices, &bobs] {
        assert_eq!(
            status(worker),
            Some(json!("revoked")),
            "still listed, as revoked"
        );
    }
    assert_ne!(
        status(&admins),
        Some(json!("revoked")),
        "the refused removal changed nothing"
    );

    let error = call(
        &test,
        &owner,
        "worker.remove",
        json!({ "id": "wkr_019ad6a0c3e47b2a9f1d5e8c4b7a6d39" }),
    )
    .await
    .expect_err("an unknown worker");
    assert_eq!(error.code, ErrorCode::NotFound, "{error}");
    test.drop().await;
}
