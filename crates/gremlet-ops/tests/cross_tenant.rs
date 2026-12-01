//! The cross-tenant suite (architecture section 8.1, ADR-0005). Every operation in
//! the registry is called, with its definition's example input, by a member of one
//! organization while another organization holds data. No call may return the
//! other organization's data or change any of its rows. The suite reads the
//! operations from the registry, so a new operation is covered without new code.

use gremlet_core::ErrorCode;
use gremlet_core::model::Via;
use gremlet_core::principal::Principal;
use gremlet_db::Db;
use gremlet_ops::Registry;
use gremlet_ops::testing::TestPlatform;
use serde_json::{Value, json};
use sqlx::AssertSqlSafe;
use uuid::Uuid;

const NOT_TENANT_DATA: &[&str] = &[
    "_sqlx_migrations",
    "app_user",
    "client_session",
    "instance",
    "instance_setup",
    "master_key_check",
    "orchestration_due",
    "worker_challenge",
    "worker_key",
    "worker_pairing",
    "worker_token",
];

/// A fingerprint of every row an organization owns, read as that organization.
async fn fingerprint(db: &Db, org_id: Uuid) -> Vec<(String, String)> {
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT relname::text FROM pg_class WHERE relnamespace = 'public'::regnamespace AND relkind IN ('r', 'p') AND NOT relispartition ORDER BY 1",
    )
    .fetch_all(db.pool())
    .await
    .expect("catalog");
    let mut tenant = db.begin_tenant(org_id).await.expect("tenant");
    let mut fingerprint = Vec::new();
    for table in tables
        .into_iter()
        .filter(|t| !NOT_TENANT_DATA.contains(&t.as_str()))
    {
        let sql = format!(
            "SELECT count(*)::text || ':' || coalesce(md5(string_agg(t::text, ',' ORDER BY t::text)), '') FROM {table} t"
        );
        let digest: String = sqlx::query_scalar(AssertSqlSafe(sql))
            .fetch_one(tenant.connection())
            .await
            .expect("fingerprint");
        fingerprint.push((table, digest));
    }
    fingerprint
}

fn identifiers(principal: &Principal) -> Vec<String> {
    match principal {
        Principal::Member {
            org_id,
            member_id,
            user_id,
            ..
        } => vec![
            org_id.to_string(),
            member_id.to_string(),
            user_id.to_string(),
        ],
    }
}

#[tokio::test]
async fn no_operation_reads_or_changes_another_organization() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let bravo = test.organization("bravo", "BRV").await;
    let platform = &test.platform;

    platform
        .call(
            alpha.principal.clone(),
            Via::Api,
            "issue.create",
            json!({ "title": "Alpha's issue" }),
        )
        .await
        .expect("alpha creates an issue");
    let bravo_issue = platform
        .call(
            bravo.principal.clone(),
            Via::Api,
            "issue.create",
            json!({ "title": "Bravo's secret" }),
        )
        .await
        .expect("bravo creates an issue");

    test.open_worker_pairing("BRV23456", "bravo-host").await;
    let bravo_worker = platform
        .call(
            bravo.principal.clone(),
            Via::Api,
            "worker_pairing.confirm",
            json!({ "code": "brv2-3456" }),
        )
        .await
        .expect("bravo pairs a worker");
    // The code in worker_pairing.confirm's example, for alpha to confirm.
    test.open_worker_pairing("K7Q4MXAB", "alpha-host").await;
    let bravo_enrollment = platform
        .call(
            bravo.principal.clone(),
            Via::Api,
            "enrollment_token.create",
            json!({ "description": "bravo's build servers" }),
        )
        .await
        .expect("bravo creates an enrollment token");
    // The token in enrollment_token.revoke's example, for alpha to revoke.
    test.enrollment_token_fixture(alpha.id, "enr_019ad6a0c3e47b2a9f1d5e8c4b7a6d30")
        .await;
    // The projects, teams, and agents in the structure operations' examples.
    test.structure_fixtures(&alpha).await;
    let bravo_project = platform
        .call(
            bravo.principal.clone(),
            Via::Api,
            "project.create",
            json!({ "name": "Bravo Ledger", "key": "BLEDGER", "repository": {
                "provider": "git", "remote_url": "https://git.example.com/bravo/ledger.git" } }),
        )
        .await
        .expect("bravo creates a project");
    let bravo_team = platform
        .call(
            bravo.principal.clone(),
            Via::Api,
            "team.create",
            json!({ "project_id": bravo_project["id"], "name": "Bravo Vault", "harness": "codex",
                "lead": { "name": "Bravo Warden" } }),
        )
        .await
        .expect("bravo creates a team");
    // The secret in secret.delete's example, for alpha to delete.
    test.secret_fixtures(&alpha).await;
    // The worker and accounts in the account operations' examples.
    test.account_fixtures(&alpha).await;
    let bravo_account = platform
        .call(
            bravo.principal.clone(),
            Via::Api,
            "account.create",
            json!({ "harness": "codex", "kind": "api_key", "label": "Bravo Codex Key",
                "api_key": "bravo-api-key-marker" }),
        )
        .await
        .expect("bravo adds an account");
    // Bravo's routing rows, which alpha's account.update_routing and
    // account.set_provider_routing must not reach.
    platform
        .call(
            bravo.principal.clone(),
            Via::Api,
            "account.update_routing",
            json!({ "account_id": bravo_account["id"], "routing_order": 7, "allow_as_fallback": true }),
        )
        .await
        .expect("bravo orders its account");
    platform
        .call(
            bravo.principal.clone(),
            Via::Api,
            "account.set_provider_routing",
            json!({ "harness": "claude_code", "same_provider_routing": true }),
        )
        .await
        .expect("bravo routes between its anthropic subscriptions");
    let mut tenant = test
        .database()
        .begin_tenant(bravo.id.uuid())
        .await
        .expect("tenant");
    tenant
        .record_account_limit(&gremlet_db::NewAccountLimit {
            account_id: Uuid::parse_str(
                bravo_account["id"]
                    .as_str()
                    .expect("id")
                    .trim_start_matches("acct_"),
            )
            .expect("uuid"),
            window: "turn",
            used_fraction: Some(1.0),
            resets_at: None,
            limited_until: None,
            source: "limit_error",
        })
        .await
        .expect("bravo's account limit");
    tenant.commit().await.expect("commit");
    // The pool that worker_pool.set's example names, so alpha's call meets bravo's row.
    let bravo_pool = platform
        .call(
            bravo.principal.clone(),
            Via::Api,
            "worker_pool.set",
            json!({ "name": "linux", "replaceable": true, "grace_seconds": 4321 }),
        )
        .await
        .expect("bravo sets a pool");
    let mut bravo_secrets = Vec::new();
    for scope in [json!({}), json!({ "project_id": bravo_project["id"] })] {
        let mut input = json!({ "name": "BRAVO_VAULT_KEY", "value": "bravo-secret-value-marker" });
        input
            .as_object_mut()
            .expect("an object")
            .extend(scope.as_object().expect("an object").clone());
        let secret = platform
            .call(bravo.principal.clone(), Via::Api, "secret.set", input)
            .await
            .expect("bravo sets a secret");
        bravo_secrets.push(secret["id"].as_str().expect("id").to_owned());
    }

    let mut markers = identifiers(&bravo.principal);
    markers.extend(bravo_secrets);
    markers.extend([
        "BRAVO_VAULT_KEY".to_owned(),
        bravo_account["id"].as_str().expect("id").to_owned(),
        bravo_pool["id"].as_str().expect("id").to_owned(),
        "Bravo Codex Key".to_owned(),
        "bravo-api-key-marker".to_owned(),
        "bravo-secret-value-marker".to_owned(),
        bravo_worker["id"].as_str().expect("id").to_owned(),
        bravo_worker["key_fingerprint"]
            .as_str()
            .expect("fingerprint")
            .to_owned(),
        "bravo-host".to_owned(),
        bravo_enrollment["token"]
            .as_str()
            .expect("token")
            .to_owned(),
        bravo_enrollment["enrollment_token"]["id"]
            .as_str()
            .expect("id")
            .to_owned(),
        "bravo's build servers".to_owned(),
        bravo_issue["id"].as_str().expect("id").to_owned(),
        "Bravo's secret".to_owned(),
        bravo_project["id"].as_str().expect("id").to_owned(),
        bravo_project["repositories"][0]["id"]
            .as_str()
            .expect("id")
            .to_owned(),
        "Bravo Ledger".to_owned(),
        "BLEDGER".to_owned(),
        "bravo/ledger.git".to_owned(),
        bravo_team["id"].as_str().expect("id").to_owned(),
        bravo_team["agents"][0]["id"]
            .as_str()
            .expect("id")
            .to_owned(),
        "Bravo Vault".to_owned(),
        "Bravo Warden".to_owned(),
        "BRV".to_owned(),
        "bravo".to_owned(),
    ]);

    let registry = Registry::standard();
    let mut covered = 0;
    for def in registry.definitions() {
        let before = fingerprint(test.database(), bravo.id.uuid()).await;
        let input: Value = serde_json::from_str(def.example).expect("the example is JSON");
        let output = platform
            .call(alpha.principal.clone(), Via::Api, def.name, input)
            .await
            .unwrap_or_else(|error| panic!("{} accepts its own example: {error}", def.name));
        let text = output.to_string();
        for marker in &markers {
            assert!(
                !text.contains(marker.as_str()),
                "{} as alpha returned bravo's {marker:?}: {text}",
                def.name
            );
        }
        assert_eq!(
            fingerprint(test.database(), bravo.id.uuid()).await,
            before,
            "{} as alpha changed none of bravo's rows",
            def.name
        );
        covered += 1;
    }
    assert_eq!(covered, registry.definitions().count());
    assert!(covered >= 3);

    let alpha_issues = platform
        .call(alpha.principal.clone(), Via::Api, "issue.list", json!({}))
        .await
        .expect("issue.list");
    assert!(
        alpha_issues["items"]
            .as_array()
            .is_some_and(|items| !items.is_empty()),
        "the listing is not empty, so the absence of bravo's issues means something"
    );

    let alpha_workers = platform
        .call(alpha.principal.clone(), Via::Api, "worker.list", json!({}))
        .await
        .expect("worker.list");
    assert_eq!(
        alpha_workers["items"].as_array().map(Vec::len),
        Some(2),
        "alpha sees its own two workers (paired and the account fixtures') and not bravo's"
    );

    let switched = platform
        .authenticate(&alpha.token, bravo.id)
        .await
        .expect_err("alpha's token in bravo");
    assert_eq!(switched.code, ErrorCode::NotFound);
    let own = platform
        .authenticate(&alpha.token, alpha.id)
        .await
        .expect("alpha's token in alpha");
    assert_eq!(own, alpha.principal);
    let unknown = platform
        .authenticate("not-a-token", alpha.id)
        .await
        .expect_err("unknown token");
    assert_eq!(unknown.code, ErrorCode::Unauthenticated);
    test.drop().await;
}
