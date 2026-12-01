//! The change feed's horizon (architecture section 11.3, ADR-0040): a transaction still
//! running in this database holds the feed back, so nothing is released out of order, and a
//! transaction running in another database on the same server does not.

use gremlet_core::model::{ClientKind, Role, Via};
use gremlet_core::principal::Principal;
use gremlet_ops::AcceptInvitationInput;
use gremlet_ops::testing::{TestOrganization, TestPlatform};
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
    assert_eq!(
        released(&test, &org, start.position).await,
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
    assert_eq!(released(&test, &org, start.position).await, [issue]);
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

async fn call(test: &TestPlatform, who: &Principal, name: &str, input: Value) -> Value {
    test.platform
        .call(who.clone(), Via::Api, name, input)
        .await
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn id(value: &Value) -> String {
    value["id"].as_str().expect("an id").to_owned()
}

/// TMW-145: the feed applies each entity's read rule. A member without access to a private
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
    let everything = received(&test, &owner, start).await;
    for private in &private_ids {
        assert!(
            everything.iter().any(|(_, entity)| entity == private),
            "the owner receives {private}: {everything:?}"
        );
    }
    let members = received(&test, &member, start).await;
    for private in &private_ids {
        assert!(
            !members.iter().any(|(_, entity)| entity == private),
            "a member outside the project receives nothing of {private}: {members:?}"
        );
    }
    for visible in [id(&open), id(&seen)] {
        assert!(
            members.iter().any(|(_, entity)| *entity == visible),
            "{visible}"
        );
    }

    let grant = json!({ "project_id": closed["id"], "member_id": member.member_id() });
    call(&test, &owner, "access_grant.add", grant.clone()).await;
    let granted = received(&test, &member, start).await;
    for private in &private_ids {
        assert!(
            granted.iter().any(|(_, entity)| entity == private),
            "after the grant the next read carries {private}"
        );
    }
    call(&test, &owner, "access_grant.remove", grant).await;
    let removed = received(&test, &member, start).await;
    for private in &private_ids {
        assert!(
            !removed.iter().any(|(_, entity)| entity == private),
            "after the grant is taken away the next read leaves out {private}"
        );
    }
    test.drop().await;
}

/// TMW-145: entities only owners and admins may read, such as enrollment tokens and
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
