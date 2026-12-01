//! The resolver on the run-assignment path: which secrets a run sees, with which
//! precedence, and never another organization's.

use gremlet_core::id::{IssueId, MemberId, UserId};
use gremlet_core::model::{Role, SecretScopeKind, Via};
use gremlet_core::principal::Principal;
use serde_json::{Value, json};

use super::*;
use crate::testing::{TestOrganization, TestPlatform};

async fn ok(test: &TestPlatform, principal: &Principal, name: &str, input: Value) -> Value {
    test.platform
        .call(principal.clone(), Via::Api, name, input)
        .await
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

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

async fn resolve(test: &TestPlatform, org: &TestOrganization, issue: &Value) -> Result<RunSecrets> {
    let issue: IssueId = issue["id"]
        .as_str()
        .expect("an issue id")
        .parse()
        .expect("an issue id");
    let mut tenant = test
        .platform
        .db()
        .begin_tenant(org.id.uuid())
        .await
        .expect("tenant");
    let secrets = resolve_for_attempt(test.platform.keys(), &mut tenant, issue).await;
    tenant.commit().await.expect("commit");
    secrets
}

fn environment(secrets: &RunSecrets) -> Vec<(String, String, SecretScopeKind)> {
    secrets
        .secrets
        .iter()
        .map(|secret| {
            (
                secret.name.clone(),
                secret.value.expose().to_owned(),
                secret.scope,
            )
        })
        .collect()
}

#[tokio::test]
async fn a_run_sees_its_scopes_with_issue_over_member_over_project_over_organization() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let owner = alpha.principal.clone();
    let Principal::Member {
        member_id: owner_id,
        ..
    } = owner;
    let other_member = member(&test, &alpha, "other").await;
    let Principal::Member {
        member_id: other_id,
        ..
    } = other_member;
    let project = ok(
        &test,
        &owner,
        "project.create",
        json!({ "name": "Main", "key": "MAIN" }),
    )
    .await;
    let side = ok(
        &test,
        &owner,
        "project.create",
        json!({ "name": "Side", "key": "SIDE" }),
    )
    .await;
    let issue = ok(
        &test,
        &owner,
        "issue.create",
        json!({ "title": "Deploy", "project_id": project["id"] }),
    )
    .await;
    let other_issue = ok(
        &test,
        &owner,
        "issue.create",
        json!({ "title": "Other", "project_id": project["id"] }),
    )
    .await;

    assert!(
        resolve(&test, &alpha, &issue)
            .await
            .expect("resolves")
            .secrets
            .is_empty(),
        "no secrets, no environment, and no data key needed"
    );

    let set = |principal: &Principal, name: &str, value: &str, scope: Value| {
        let mut input = json!({ "name": name, "value": value });
        input
            .as_object_mut()
            .expect("an object")
            .extend(scope.as_object().expect("an object").clone());
        let principal = principal.clone();
        let test = &test;
        async move { ok(test, &principal, "secret.set", input).await }
    };
    for (name, value, scope) in [
        ("TOKEN", "from-organization", json!({})),
        (
            "TOKEN",
            "from-project",
            json!({ "project_id": project["id"] }),
        ),
        (
            "TOKEN",
            "from-member",
            json!({ "member_id": owner_id.to_string() }),
        ),
        ("TOKEN", "from-issue", json!({ "issue_id": issue["id"] })),
        ("ORG_ONLY", "org-value", json!({})),
        (
            "PROJECT_ONLY",
            "project-value",
            json!({ "project_id": project["id"] }),
        ),
        (
            "MEMBER_ONLY",
            "member-value",
            json!({ "member_id": owner_id.to_string() }),
        ),
        (
            "SIDE_ONLY",
            "side-value",
            json!({ "project_id": side["id"] }),
        ),
        (
            "OTHER_ISSUE",
            "other-issue-value",
            json!({ "issue_id": other_issue["id"] }),
        ),
    ] {
        set(&owner, name, value, scope).await;
    }
    set(
        &other_member,
        "MEMBER_ONLY",
        "someone-elses",
        json!({ "member_id": other_id.to_string() }),
    )
    .await;
    set(
        &other_member,
        "OTHERS_ONLY",
        "someone-elses",
        json!({ "member_id": other_id.to_string() }),
    )
    .await;

    let secrets = resolve(&test, &alpha, &issue).await.expect("resolves");
    assert_eq!(
        environment(&secrets),
        vec![
            (
                "MEMBER_ONLY".into(),
                "member-value".into(),
                SecretScopeKind::Member
            ),
            (
                "ORG_ONLY".into(),
                "org-value".into(),
                SecretScopeKind::Organization
            ),
            (
                "PROJECT_ONLY".into(),
                "project-value".into(),
                SecretScopeKind::Project
            ),
            ("TOKEN".into(), "from-issue".into(), SecretScopeKind::Issue),
        ],
        "the responsible member's own secrets only, other projects' and issues' never"
    );
    assert_eq!(secrets.secret_ids().count(), 4);
    assert_eq!(
        secrets.environment().collect::<Vec<_>>()[3],
        ("TOKEN", "from-issue")
    );
    let shown = format!("{secrets:?}");
    for value in ["member-value", "org-value", "project-value", "from-issue"] {
        assert!(!shown.contains(value), "Debug never shows a value: {shown}");
    }

    for (scope, expected) in [
        (json!({ "issue_id": issue["id"] }), "from-member"),
        (json!({ "member_id": owner_id.to_string() }), "from-project"),
        (json!({ "project_id": project["id"] }), "from-organization"),
    ] {
        let mut input = json!({ "name": "TOKEN" });
        input
            .as_object_mut()
            .expect("an object")
            .extend(scope.as_object().expect("an object").clone());
        ok(&test, &owner, "secret.delete", input).await;
        let secrets = resolve(&test, &alpha, &issue).await.expect("resolves");
        let token = secrets
            .environment()
            .find(|(name, _)| *name == "TOKEN")
            .map(|(_, value)| value.to_owned());
        assert_eq!(token.as_deref(), Some(expected));
    }
    let listed = ok(&test, &owner, "secret.list", json!({})).await;
    assert!(
        listed["items"]
            .as_array()
            .expect("items")
            .iter()
            .any(|item| item["name"] == "TOKEN" && item["last_used_at"].is_string()),
        "resolving marks a secret used: {listed}"
    );
    test.drop().await;
}

#[tokio::test]
async fn a_run_never_sees_another_organizations_secrets() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let bravo = test.organization("bravo", "BRV").await;
    let alpha_project = ok(
        &test,
        &alpha.principal,
        "project.create",
        json!({ "name": "A", "key": "AAA" }),
    )
    .await;
    let bravo_project = ok(
        &test,
        &bravo.principal,
        "project.create",
        json!({ "name": "B", "key": "BBB" }),
    )
    .await;
    let alpha_issue = ok(
        &test,
        &alpha.principal,
        "issue.create",
        json!({ "title": "A", "project_id": alpha_project["id"] }),
    )
    .await;
    let bravo_issue = ok(
        &test,
        &bravo.principal,
        "issue.create",
        json!({ "title": "B", "project_id": bravo_project["id"] }),
    )
    .await;
    for (scope, name) in [
        (json!({}), "BRAVO_ORG"),
        (
            json!({ "project_id": bravo_project["id"] }),
            "BRAVO_PROJECT",
        ),
        (json!({ "issue_id": bravo_issue["id"] }), "BRAVO_ISSUE"),
    ] {
        let mut input = json!({ "name": name, "value": "bravo-value-marker" });
        input
            .as_object_mut()
            .expect("an object")
            .extend(scope.as_object().expect("an object").clone());
        ok(&test, &bravo.principal, "secret.set", input).await;
    }
    ok(
        &test,
        &alpha.principal,
        "secret.set",
        json!({ "name": "ALPHA", "value": "alpha-value" }),
    )
    .await;

    let alpha_secrets = resolve(&test, &alpha, &alpha_issue)
        .await
        .expect("resolves");
    assert_eq!(
        environment(&alpha_secrets),
        vec![(
            "ALPHA".into(),
            "alpha-value".into(),
            SecretScopeKind::Organization
        )]
    );
    let error = resolve(&test, &alpha, &bravo_issue)
        .await
        .expect_err("bravo's issue is not alpha's");
    assert_eq!(error.code, gremlet_core::ErrorCode::NotFound);
    assert!(!error.message.contains("bravo-value-marker"));
    let bravo_secrets = resolve(&test, &bravo, &bravo_issue)
        .await
        .expect("resolves");
    assert_eq!(bravo_secrets.secrets.len(), 3);
    test.drop().await;
}

#[tokio::test]
async fn secrets_resolve_after_the_organization_key_rotates() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let project = ok(
        &test,
        &alpha.principal,
        "project.create",
        json!({ "name": "A", "key": "AAA" }),
    )
    .await;
    let issue = ok(
        &test,
        &alpha.principal,
        "issue.create",
        json!({ "title": "A", "project_id": project["id"] }),
    )
    .await;
    ok(
        &test,
        &alpha.principal,
        "secret.set",
        json!({ "name": "BEFORE", "value": "sealed-under-one" }),
    )
    .await;
    assert_eq!(
        test.platform
            .rotate_organization_key(alpha.id)
            .await
            .expect("rotates"),
        2
    );
    ok(
        &test,
        &alpha.principal,
        "secret.set",
        json!({ "name": "AFTER", "value": "sealed-under-two" }),
    )
    .await;
    let versions: Vec<i32> = sqlx::query_scalar("SELECT key_version FROM secret ORDER BY name")
        .fetch_all(test.database().pool())
        .await
        .expect("versions");
    assert_eq!(versions, vec![2, 2], "rotation re-seals every secret");
    let secrets = resolve(&test, &alpha, &issue).await.expect("resolves");
    assert_eq!(
        environment(&secrets),
        vec![
            (
                "AFTER".into(),
                "sealed-under-two".into(),
                SecretScopeKind::Organization
            ),
            (
                "BEFORE".into(),
                "sealed-under-one".into(),
                SecretScopeKind::Organization
            ),
        ]
    );
    test.drop().await;
}
