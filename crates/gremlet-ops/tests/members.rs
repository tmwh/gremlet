//! member.list: what every member may know about their colleagues (an id, a display name,
//! and a role), what owners and admins see besides (each member's email and live credentials),
//! and nothing of another organization.

use gremlet_core::id::{ApiTokenId, MemberId, UserId};
use gremlet_core::model::{Role, Via};
use gremlet_ops::credentials::{Audience, Caller, Grant};
use gremlet_ops::testing::{TestOrganization, TestPlatform};
use serde_json::{Value, json};

async fn members(test: &TestPlatform, org: &TestOrganization) -> Value {
    test.platform
        .call(org.principal.clone(), Via::Api, "member.list", json!({}))
        .await
        .expect("member.list")
}

#[tokio::test]
async fn member_list_shows_each_colleague_by_name_and_role_and_no_other_organization() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let bravo = test.organization("bravo", "BRV").await;
    let colleague = MemberId::new();
    let user = UserId::new();
    let system = test.database().system();
    system
        .create_user(user.uuid(), "zoe@alpha.example", "Zoe Park", None)
        .await
        .unwrap();
    system
        .add_member(
            colleague.uuid(),
            alpha.id.uuid(),
            user.uuid(),
            Role::Admin.as_str(),
        )
        .await
        .unwrap();

    let listed = members(&test, &alpha).await;
    assert_eq!(
        listed,
        json!({ "items": [
            { "id": alpha.principal.member_id().to_string(), "name": "alpha",
                "email": "owner@alpha.example", "role": "owner", "deactivated_at": null,
                "live_tokens": 0, "connected_apps": 0 },
            { "id": colleague.to_string(), "name": "Zoe Park", "email": "zoe@alpha.example",
                "role": "admin", "deactivated_at": null, "live_tokens": 0, "connected_apps": 0 },
        ] }),
        "an owner sees each member's email, live tokens, and sign-ins"
    );
    let text = listed.to_string();
    assert!(!text.contains("bravo.example"), "{text}");
    assert!(!text.contains(&bravo.principal.member_id().to_string()));

    assert_eq!(
        members(&test, &bravo).await,
        json!({ "items": [
            { "id": bravo.principal.member_id().to_string(), "name": "bravo",
                "email": "owner@bravo.example", "role": "owner", "deactivated_at": null,
                "live_tokens": 0, "connected_apps": 0 },
        ] }),
        "another organization's members are not listed"
    );
    test.drop().await;
}

/// A token acts for the member, and an agent or a script holding an admin's token is not the
/// person: the addresses stay with the signed-in session.
#[tokio::test]
async fn a_token_never_sees_a_colleagues_email_whatever_its_rights() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let caller = Caller {
        principal: alpha.principal.clone(),
        grant: Grant::Token {
            id: ApiTokenId::new(),
            audiences: vec![Audience::Api],
            scopes: vec!["read".to_owned()],
            expires_at: (time::OffsetDateTime::now_utc() + time::Duration::days(1)).into(),
        },
    };
    let listed = test
        .platform
        .call_as(&caller, Via::Api, "member.list", json!({}))
        .await
        .expect("a token may list the members");
    assert_eq!(
        listed,
        json!({ "items": [
            { "id": alpha.principal.member_id().to_string(), "name": "alpha", "email": null,
                "role": "owner", "deactivated_at": null,
                "live_tokens": 0, "connected_apps": 0 },
        ] }),
        "an owner's token sees the same members without their addresses"
    );

    let session = test
        .platform
        .call(alpha.principal.clone(), Via::Api, "member.list", json!({}))
        .await
        .expect("member.list");
    assert_eq!(
        session["items"][0]["email"], "owner@alpha.example",
        "the signed-in owner still sees them"
    );
    test.drop().await;
}
