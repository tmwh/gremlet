//! The cross-tenant suite (architecture section 8.1, ADR-0005). Every operation in
//! the registry is called, with its definition's example input, by a member of one
//! organization while another organization holds data. No call may return the
//! other organization's data or change any of its rows. The suite reads the
//! operations from the registry, so a new operation is covered without new code.
//! An operation served only to the agents of a run refuses a member here; its calls
//! as a team, from another organization included, are in the toolset suite.

use gremlet_core::ErrorCode;
use gremlet_core::id::{ApprovalId, AskId, NotificationId, PushSubscriptionId, TerminalId};
use gremlet_core::model::Via;
use gremlet_core::principal::Principal;
use gremlet_db::Db;
use gremlet_ops::Registry;
use gremlet_ops::credentials::Audience;
use gremlet_ops::testing::{EXAMPLE_ORGANIZATION, TestPlatform};
use serde_json::{Value, json};
use sqlx::AssertSqlSafe;
use uuid::Uuid;

const NOT_TENANT_DATA: &[&str] = &[
    "_sqlx_migrations",
    "app_user",
    "authorization_request",
    "client_session",
    "device_request",
    "github_app",
    "github_installation_route",
    "github_setup_state",
    "github_webhook_delivery",
    "instance",
    "instance_secret",
    "instance_setup",
    "invitation_route",
    "master_key_check",
    "oauth_client",
    "orchestration_due",
    "password_reset",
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
        Principal::Team(caller) => vec![
            caller.org_id.to_string(),
            caller.team_id.to_string(),
            caller.member_id.to_string(),
        ],
    }
}

#[tokio::test]
async fn no_operation_reads_or_changes_another_organization() {
    let Some(test) = TestPlatform::with_fake_github().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let bravo = test.organization("bravo-tenant", "BRAVOVAULT").await;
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
            json!({ "code": "brv2-3456", "name": "bravo-worker-name-marker" }),
        )
        .await
        .expect("bravo pairs a worker");
    // The code in worker_pairing.confirm's example, for alpha to confirm.
    test.open_worker_pairing("K7Q4MXAB", "alpha-host").await;
    // The code in worker_pairing.lookup's example, for alpha to look at.
    test.open_worker_pairing("P4RX7KQM", "alpha-lookup-host")
        .await;
    let bravo_enrollment = platform
        .call(
            bravo.principal.clone(),
            Via::Api,
            "enrollment_token.create",
            json!({ "description": "bravo's build servers" }),
        )
        .await
        .expect("bravo creates an enrollment token");
    platform
        .call(
            bravo.principal.clone(),
            Via::Api,
            "api_token.create",
            json!({ "name": "bravo's CLI", "audiences": ["api"], "scopes": ["read"] }),
        )
        .await
        .expect("bravo creates a personal access token");
    // The token in enrollment_token.revoke's example, for alpha to revoke.
    test.enrollment_token_fixture(alpha.id, "enr_019ad6a0c3e47b2a9f1d5e8c4b7a6d30")
        .await;
    // The token whose id api_token.revoke's example revokes.
    test.api_token_fixture(&alpha, "tok_019ad6a0c3e47b2a9f1d5e8c4b7a6d30")
        .await;
    // The CLI sign-ins waiting for the device request operations' examples, the MCP client's
    // requests waiting for the oauth_request operations' examples, alpha's sign-in that
    // oauth_authorization.revoke's example ends, and one of bravo's that alpha never sees.
    test.device_request_fixtures().await;
    test.authorization_request_fixtures().await;
    test.oauth_authorization_fixture(&alpha, "oau_019ad6a0c3e47b2a9f1d5e8c4b7a6d30")
        .await;
    test.oauth_authorization_fixture(
        &bravo,
        &gremlet_core::id::OAuthAuthorizationId::new().to_string(),
    )
    .await;
    // The projects, teams, and agents in the structure operations' examples.
    test.structure_fixtures(&alpha).await;
    // The member in template.instantiate's example, which its preview's hash covers.
    test.template_fixtures(&alpha).await;
    // The member and invitation the access grant and invitation examples name.
    test.access_fixtures(&alpha).await;
    test.people_fixtures(&alpha).await;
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
    // An intake and a routing rule of bravo's project, and an issue the rule routed, so alpha's
    // intake and assignment calls meet bravo's rows.
    platform
        .call(
            bravo.principal.clone(),
            Via::Api,
            "project_intake.set",
            json!({ "project_id": bravo_project["id"], "intake_team_id": bravo_team["id"],
                "rules": [{ "labels": ["bravo-label-marker"], "team_id": bravo_team["id"] }] }),
        )
        .await
        .expect("bravo sets its project's intake");
    let bravo_routed = platform
        .call(
            bravo.principal.clone(),
            Via::Api,
            "issue.create",
            json!({ "title": "Bravo's routed issue", "project_id": bravo_project["id"],
                "labels": ["bravo-label-marker"] }),
        )
        .await
        .expect("bravo creates an issue its rule routes");
    assert_eq!(bravo_routed["assigned_by"]["how"], "rule");
    // The rules in the rule operations' examples.
    test.context_fixtures(&alpha).await;
    let bravo_rule = platform
        .call(
            bravo.principal.clone(),
            Via::Api,
            "rule.upsert",
            json!({ "owner_type": "team", "team_id": bravo_team["id"], "key": "vault-rule",
                "description": "Bravo's rule", "load_mode": "always",
                "body": "bravo-rule-body-marker" }),
        )
        .await
        .expect("bravo writes a rule");
    // The files in the Drive operations' examples, and one in bravo's organization Drive at
    // the same path for alpha's calls to miss.
    test.drive_fixtures(&alpha).await;
    let bravo_drive_file = platform
        .call(
            bravo.principal.clone(),
            Via::Api,
            "drive.write",
            json!({ "scope": "organization", "path": "notes/plan.md",
                "text": "bravo-drive-marker" }),
        )
        .await
        .expect("bravo writes a Drive file");
    // The ask and approval in the ask and approval operations' examples.
    test.guardrail_fixtures(&alpha).await;
    test.ask_and_approval(
        &bravo,
        &AskId::new().to_string(),
        &ApprovalId::new().to_string(),
        bravo_issue["id"].as_str().expect("id"),
        bravo_team["id"].as_str().expect("id"),
        "bravo-ask-marker",
    )
    .await;
    // The notification and push subscription in the notification operations' examples, and
    // bravo's own: a notification alpha must not see, and a subscription to the endpoint of
    // push_subscription.create's example, which alpha's registration must leave alone.
    test.notification_fixtures(&alpha).await;
    test.notification_fixture(
        &bravo,
        &NotificationId::new().to_string(),
        bravo_issue["id"].as_str().expect("id"),
        "bravo-notification-marker",
    )
    .await;
    test.push_subscription_fixture(
        &bravo,
        &PushSubscriptionId::new().to_string(),
        "https://push.example.net/push/JzLQ3raZJfFBR0aqvOMsLrt54w4rJUsV",
    )
    .await;
    // The secret in secret.delete's example, for alpha to delete.
    test.secret_fixtures(&alpha).await;
    // The worker, logins, and key in the login and key operations' examples.
    test.account_fixtures(&alpha).await;
    // The teams, worker, and move in the relocation operations' examples.
    test.relocation_fixtures(&alpha).await;
    // The worker in worker.remove's example, for alpha to remove.
    test.worker_remove_fixture(&alpha).await;
    // The instance's GitHub App, alpha's installation in the GitHub operations' examples, and
    // one of bravo's that alpha never sees.
    test.github_fixtures(&alpha, Some(&bravo)).await;
    // The pull request the pull request reads' examples name, on alpha's example issue.
    test.pull_request_fixture(&alpha).await;
    // The workspace and terminal in the workspace terminal operations' examples, and one of
    // bravo's for alpha's calls to miss.
    test.terminal_fixtures(&alpha).await;
    // The leftovers in the leftover operations' examples, in that workspace.
    test.leftover_fixtures(&alpha).await;
    let bravo_terminal = TerminalId::new();
    test.workspace_terminal(
        &bravo,
        bravo_issue["id"]
            .as_str()
            .expect("id")
            .parse()
            .expect("an issue id"),
        bravo_worker["id"]
            .as_str()
            .expect("id")
            .parse()
            .expect("a worker id"),
        bravo_terminal,
    )
    .await;
    // The change report in the issue change operations' examples, and one of bravo's for
    // alpha's calls to miss.
    test.change_fixtures(&alpha).await;
    let id_of = |value: &Value| value.as_str().expect("id").to_owned();
    test.change_report(
        &bravo,
        id_of(&bravo_issue["id"]).parse().expect("an issue id"),
        id_of(&bravo_team["id"]).parse().expect("a team id"),
        id_of(&bravo_worker["id"]).parse().expect("a worker id"),
        id_of(&bravo_project["repositories"][0]["id"])
            .parse()
            .expect("a repository id"),
        "bravo-change-marker",
    )
    .await;
    let bravo_deliverable = test
        .deliverable_fixture(
            &bravo,
            None,
            id_of(&bravo_issue["id"]).parse().expect("an issue id"),
            "bravo-deliverable-marker",
        )
        .await;
    let bravo_key = platform
        .call(
            bravo.principal.clone(),
            Via::Api,
            "organization_key.set",
            json!({ "harness": "codex", "api_key": "bravo-api-key-marker" }),
        )
        .await
        .expect("bravo sets a key");
    // A move of bravo's team, so alpha's move calls meet bravo's rows.
    let bravo_relocation = gremlet_core::id::RelocationId::new();
    let mut tenant = test
        .database()
        .begin_tenant(bravo.id.uuid())
        .await
        .expect("a tenant transaction");
    tenant
        .insert_relocation(&gremlet_db::NewRelocation {
            id: bravo_relocation.uuid(),
            team_id: id_of(&bravo_team["id"])
                .parse::<gremlet_core::id::TeamId>()
                .expect("a team id")
                .uuid(),
            issue_id: None,
            target_worker_id: None,
            target_pool: Some("bravo-pool-marker"),
            requested_by_member_id: bravo.principal.member_id().uuid(),
            state: "waiting_credential",
        })
        .await
        .expect("bravo's move is stored");
    tenant.commit().await.expect("commit");
    let bravo_provider_key = platform
        .call(
            bravo.principal.clone(),
            Via::Api,
            "organization_key.set",
            json!({ "harness": "oh_my_pi", "provider": "anthropic",
                "api_key": "bravo-provider-key-marker" }),
        )
        .await
        .expect("bravo sets a provider's key");
    let bravo_login = platform
        .call(
            bravo.principal.clone(),
            Via::Api,
            "worker_login.acknowledge",
            json!({ "worker_id": bravo_worker["id"], "harness": "codex", "notice_version": 1 }),
        )
        .await
        .expect("bravo acknowledges a login");
    // An oh-my-pi login of the provider worker_login.choose's example names, chosen on bravo's
    // worker, so alpha's choice meets bravo's row.
    let bravo_pi_login = platform
        .call(
            bravo.principal.clone(),
            Via::Api,
            "worker_login.acknowledge",
            json!({ "worker_id": bravo_worker["id"], "harness": "oh_my_pi",
                "provider": "openai-codex", "notice_version": 1, "confirmation": "openai-codex" }),
        )
        .await
        .expect("bravo acknowledges an oh-my-pi login");
    assert_eq!(bravo_pi_login["chosen"], true);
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
    let bravo_budget = platform
        .call(
            bravo.principal.clone(),
            Via::Api,
            "budget.set",
            json!({ "project_id": bravo_project["id"], "metric": "tokens", "period": "month",
                "limit": 987_654 }),
        )
        .await
        .expect("bravo sets a budget");
    // The model that model_price.set's example names, so alpha's price meets bravo's row.
    let bravo_price = platform
        .call(
            bravo.principal.clone(),
            Via::Api,
            "model_price.set",
            json!({ "provider": "anthropic", "model": "claude-sonnet-4-5",
                "input_per_mtok": 3.25, "output_per_mtok": 15.5 }),
        )
        .await
        .expect("bravo sets a price");
    let bravo_policy = platform
        .call(
            bravo.principal.clone(),
            Via::Api,
            "hiring_policy.set",
            json!({ "team_id": bravo_team["id"], "max_on_demand_teams": 4 }),
        )
        .await
        .expect("bravo sets a hiring policy");
    let bravo_hire = platform
        .call(
            bravo.principal.clone(),
            Via::Api,
            "hire.draft",
            json!({ "team_id": bravo_team["id"], "child_key": "development" }),
        )
        .await
        .expect("bravo drafts a hire");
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

    let bravo_invitation = platform
        .call(
            bravo.principal.clone(),
            Via::Api,
            "invitation.create",
            json!({ "role": "admin", "email": "bravo-invitee@bravo.example" }),
        )
        .await
        .expect("bravo invites a person");
    let mut markers = identifiers(&bravo.principal);
    markers.extend(bravo_secrets);
    markers.extend([
        "BRAVO_VAULT_KEY".to_owned(),
        bravo_invitation["invitation"]["id"]
            .as_str()
            .expect("id")
            .to_owned(),
        bravo_invitation["token"]
            .as_str()
            .expect("token")
            .to_owned(),
        "bravo-invitee@bravo.example".to_owned(),
        bravo_budget["id"].as_str().expect("id").to_owned(),
        bravo_policy["id"].as_str().expect("id").to_owned(),
        bravo_hire["id"].as_str().expect("id").to_owned(),
        bravo_drive_file["id"].as_str().expect("id").to_owned(),
        bravo_drive_file["drive"]["id"]
            .as_str()
            .expect("id")
            .to_owned(),
        "bravo-drive-marker".to_owned(),
        bravo_price["id"].as_str().expect("id").to_owned(),
        bravo_key["id"].as_str().expect("id").to_owned(),
        bravo_provider_key["id"].as_str().expect("id").to_owned(),
        "bravo-provider-key-marker".to_owned(),
        bravo_login["id"].as_str().expect("id").to_owned(),
        bravo_pi_login["id"].as_str().expect("id").to_owned(),
        bravo_pool["id"].as_str().expect("id").to_owned(),
        "bravo-api-key-marker".to_owned(),
        bravo_relocation.to_string(),
        "bravo-pool-marker".to_owned(),
        bravo_terminal.to_string(),
        "bravo-secret-value-marker".to_owned(),
        bravo_worker["id"].as_str().expect("id").to_owned(),
        bravo_worker["key_fingerprint"]
            .as_str()
            .expect("fingerprint")
            .to_owned(),
        "bravo-host".to_owned(),
        "bravo-worker-name-marker".to_owned(),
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
        bravo_rule["id"].as_str().expect("id").to_owned(),
        "bravo-rule-body-marker".to_owned(),
        "bravo-label-marker".to_owned(),
        bravo_routed["id"].as_str().expect("id").to_owned(),
        "Bravo's routed issue".to_owned(),
        "bravo-ask-marker".to_owned(),
        "bravo-change-marker".to_owned(),
        "bravo-deliverable-marker".to_owned(),
        "bravo-notification-marker".to_owned(),
        bravo_deliverable.to_string(),
        "Bravo Warden".to_owned(),
        "BRAVOVAULT".to_owned(),
        "bravo-tenant".to_owned(),
        "bravo-gh".to_owned(),
    ]);

    let registry = Registry::standard();
    let mut covered = 0;
    for def in registry.definitions() {
        let before = fingerprint(test.database(), bravo.id.uuid()).await;
        let example = def
            .example
            .replace(EXAMPLE_ORGANIZATION, &alpha.id.to_string());
        let input: Value = serde_json::from_str(&example).expect("the example is JSON");
        let result = platform
            .call(alpha.principal.clone(), Via::Api, def.name, input)
            .await;
        let team_only = !(def.exposure.api || def.exposure.mcp_remote || def.exposure.cli);
        let text = if team_only {
            let refused = result.expect_err("a member cannot call a run's own tool");
            assert_eq!(
                refused.code,
                ErrorCode::Forbidden,
                "{}: {refused}",
                def.name
            );
            refused.to_string()
        } else {
            result
                .unwrap_or_else(|error| panic!("{} accepts its own example: {error}", def.name))
                .to_string()
        };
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
        Some(4),
        "alpha sees its own four workers (paired, the login fixtures', the move fixtures' and \
         the removed one) and not bravo's"
    );

    // The worker key table has no row security, so removing names the organization itself.
    let refused = platform
        .call(
            alpha.principal.clone(),
            Via::Api,
            "worker.remove",
            json!({ "id": bravo_worker["id"] }),
        )
        .await
        .expect_err("alpha cannot remove bravo's worker");
    assert_eq!(refused.code, ErrorCode::NotFound, "{refused}");
    let bravo_workers = platform
        .call(bravo.principal.clone(), Via::Api, "worker.list", json!({}))
        .await
        .expect("worker.list");
    assert_eq!(
        bravo_workers["items"][0]["revoked_at"],
        Value::Null,
        "bravo's worker keeps its credential"
    );

    let alpha_members = platform
        .call(alpha.principal.clone(), Via::Api, "member.list", json!({}))
        .await
        .expect("member.list");
    assert_eq!(
        alpha_members["items"],
        json!([
            { "id": "mem_019ad6a0c3e47b2a9f1d5e8c4b7a6d32", "name": "access",
                "email": "access@fixture.example", "role": "admin", "deactivated_at": null,
                "live_tokens": 0, "connected_apps": 0 },
            { "id": alpha.principal.member_id().to_string(), "name": "alpha",
                "email": "owner@alpha.example", "role": "owner", "deactivated_at": null,
                "live_tokens": 1, "connected_apps": 0 },
            { "id": "mem_019ad6a0c3e47b2a9f1d5e8c4b7a6d31", "name": "people",
                "email": "people@fixture.example", "role": "member", "deactivated_at": null,
                "live_tokens": 0, "connected_apps": 0 },
            { "id": "mem_019ad6a0c3e47b2a9f1d5e8c4b7a6d30", "name": "templates",
                "email": "templates@fixture.example", "role": "admin", "deactivated_at": null,
                "live_tokens": 0, "connected_apps": 0 }
        ]),
        "alpha lists its own members and not bravo's, and counts only its own credentials: \
         its fixture sign-in was ended by oauth_authorization.revoke's example"
    );

    let switched = platform
        .authenticate(&alpha.token, Some(bravo.id), Audience::Api)
        .await
        .expect_err("alpha's token in bravo");
    assert_eq!(switched.code, ErrorCode::NotFound);
    let own = platform
        .authenticate(&alpha.token, Some(alpha.id), Audience::Api)
        .await
        .expect("alpha's token in alpha");
    assert_eq!(own.principal, alpha.principal);
    let unknown = platform
        .authenticate("not-a-token", Some(alpha.id), Audience::Api)
        .await
        .expect_err("unknown token");
    assert_eq!(unknown.code, ErrorCode::Unauthenticated);
    test.drop().await;
}
