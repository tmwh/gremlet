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
