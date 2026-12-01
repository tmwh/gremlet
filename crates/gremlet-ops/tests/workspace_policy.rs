//! The workspace policy through the operation registry (architecture section 7.7, W1): the
//! project's policy, worker and team overrides, resolution with each value's source, and what
//! workers hold (stories US-08 and US-19; their end-to-end parts wait for dispatch).

#![allow(clippy::unwrap_used)]

use gremlet_core::ErrorCode;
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

async fn ok(test: &TestPlatform, org: &TestOrganization, name: &str, input: Value) -> Value {
    call(test, &org.principal, name, input)
        .await
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

async fn refused(
    test: &TestPlatform,
    org: &TestOrganization,
    name: &str,
    input: Value,
    code: ErrorCode,
) -> String {
    let error = call(test, &org.principal, name, input)
        .await
        .expect_err(name);
    assert_eq!(error.code, code, "{name}: {error}");
    error.message
}

struct Company {
    project: Value,
    repository: Value,
    team: Value,
    worker: Value,
}

async fn company(test: &TestPlatform, org: &TestOrganization) -> Company {
    let project = ok(
        test,
        org,
        "project.create",
        json!({ "name": "Gremlet", "key": "GRM", "repository": {
            "provider": "git", "remote_url": "https://git.example.com/acme/gremlet.git",
            "default_branch": "master" } }),
    )
    .await;
    let repository = project["repositories"][0].clone();
    let team = ok(
        test,
        org,
        "team.create",
        json!({ "project_id": project["id"], "name": "Core", "harness": "codex",
            "lead": { "name": "Rivet" } }),
    )
    .await;
    test.open_worker_pairing("ATLAS234", "atlas").await;
    let worker = ok(
        test,
        org,
        "worker_pairing.confirm",
        json!({ "code": "atla-s234" }),
    )
    .await;
    Company {
        project,
        repository,
        team,
        worker,
    }
}

/// US-08 test 2, operations half: the default policy is a worktree per issue with a blobless
/// fetch, and a sparse path set on the project reaches every team's workspace.
#[tokio::test]
async fn us_08_2_the_default_policy_is_a_worktree_with_a_blobless_fetch() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let c = company(&test, &org).await;

    let policy = ok(
        &test,
        &org,
        "workspace_policy.get",
        json!({ "project_id": c.project["id"] }),
    )
    .await;
    assert_eq!(policy["project"], Value::Null);
    assert_eq!(policy["overrides"], json!([]));
    let resolved = &policy["resolved"];
    assert_eq!(
        resolved["mode"],
        json!({ "value": "worktree", "source": "default" })
    );
    assert_eq!(
        resolved["repositories"][0]["fetch"],
        json!({ "value": "blobless", "source": "default" })
    );
    assert_eq!(resolved["repositories"][0]["sparse_paths"], json!([]));
    assert_eq!(resolved["max_workspaces"]["value"], Value::Null);
    assert_eq!(resolved["after_issue"]["value"], "remove");
    assert_eq!(resolved["max_cold_wait_seconds"]["value"], 600);

    ok(
        &test,
        &org,
        "workspace_policy.set",
        json!({ "project_id": c.project["id"], "sparse_paths": ["apps/web/", "apps/web"] }),
    )
    .await;
    let resolved = ok(
        &test,
        &org,
        "workspace_policy.resolve",
        json!({ "project_id": c.project["id"], "team_id": c.team["id"] }),
    )
    .await;
    assert_eq!(
        resolved["repositories"][0]["sparse_paths"],
        json!([{ "path": "apps/web", "source": "project" }]),
        "paths are normalized and named once"
    );
    assert_eq!(
        resolved["repositories"][0]["remote_url"],
        c.repository["remote_url"]
    );
}

/// The most specific setting wins, a team's over a worker's and a worker's over the project's;
/// sparse paths add up across the three.
#[tokio::test]
async fn overrides_resolve_team_over_worker_over_project_and_paths_add_up() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let c = company(&test, &org).await;
    let project_id = &c.project["id"];

    let own = ok(
        &test,
        &org,
        "workspace_policy.set",
        json!({ "project_id": project_id, "fetch": "full", "sparse_paths": ["apps/web"],
            "max_workspaces": 3, "disk_budget_bytes": 128_849_018_880_u64,
            "after_issue": "keep_warm" }),
    )
    .await;
    assert_eq!(own["scope"], "project");
    assert_eq!(own["settings"]["max_workspaces"], 3);
    let on_worker = ok(
        &test,
        &org,
        "workspace_policy.set",
        json!({ "project_id": project_id, "worker_id": c.worker["id"], "mode": "shared",
            "max_workspaces": 1, "sparse_paths": ["packages/ui"] }),
    )
    .await;
    assert_eq!(on_worker["scope"], "worker");
    assert_eq!(on_worker["worker_id"], c.worker["id"]);
    let on_team = ok(
        &test,
        &org,
        "workspace_policy.set",
        json!({ "project_id": project_id, "team_id": c.team["id"], "max_workspaces": 2,
            "repositories": [{ "repository_id": c.repository["id"], "sparse_paths": ["docs"] }] }),
    )
    .await;
    assert_eq!(on_team["scope"], "team");

    let both = ok(
        &test,
        &org,
        "workspace_policy.resolve",
        json!({ "project_id": project_id, "team_id": c.team["id"], "worker_id": c.worker["id"] }),
    )
    .await;
    assert_eq!(
        both["max_workspaces"],
        json!({ "value": 2, "source": "team" })
    );
    assert_eq!(
        both["mode"],
        json!({ "value": "shared", "source": "worker" })
    );
    assert_eq!(
        both["disk_budget_bytes"],
        json!({ "value": 128_849_018_880_u64, "source": "project" })
    );
    assert_eq!(
        both["after_issue"],
        json!({ "value": "keep_warm", "source": "project" })
    );
    assert_eq!(
        both["keep_warm"],
        json!({ "value": 1, "source": "default" })
    );
    let repository = &both["repositories"][0];
    assert_eq!(
        repository["fetch"],
        json!({ "value": "full", "source": "project" })
    );
    assert_eq!(
        repository["sparse_paths"],
        json!([
            { "path": "apps/web", "source": "project" },
            { "path": "packages/ui", "source": "worker" },
            { "path": "docs", "source": "team" },
        ])
    );

    let worker_only = ok(
        &test,
        &org,
        "workspace_policy.resolve",
        json!({ "project_id": project_id, "worker_id": c.worker["id"] }),
    )
    .await;
    assert_eq!(
        worker_only["max_workspaces"],
        json!({ "value": 1, "source": "worker" })
    );

    let all = ok(
        &test,
        &org,
        "workspace_policy.get",
        json!({ "project_id": project_id }),
    )
    .await;
    assert_eq!(all["project"]["scope"], "project");
    assert_eq!(all["overrides"].as_array().map(Vec::len), Some(2));
    assert_eq!(all["resolved"]["max_workspaces"]["value"], 3);

    // Setting a scope again replaces it: what is left out is cleared there.
    let replaced = ok(
        &test,
        &org,
        "workspace_policy.set",
        json!({ "project_id": project_id, "team_id": c.team["id"], "mode": "worktree" }),
    )
    .await;
    assert_eq!(replaced["settings"]["max_workspaces"], Value::Null);
    let cleared = ok(
        &test,
        &org,
        "workspace_policy.clear",
        json!({ "project_id": project_id, "worker_id": c.worker["id"] }),
    )
    .await;
    assert_eq!(cleared["scope"], "worker");
    refused(
        &test,
        &org,
        "workspace_policy.clear",
        json!({ "project_id": project_id, "worker_id": c.worker["id"] }),
        ErrorCode::NotFound,
    )
    .await;
    let after = ok(
        &test,
        &org,
        "workspace_policy.resolve",
        json!({ "project_id": project_id, "team_id": c.team["id"], "worker_id": c.worker["id"] }),
    )
    .await;
    assert_eq!(
        after["mode"],
        json!({ "value": "worktree", "source": "team" })
    );
    assert_eq!(
        after["max_workspaces"],
        json!({ "value": 3, "source": "project" })
    );
    test.drop().await;
}

/// Settings are checked against the project, and only owners and admins change them.
#[tokio::test]
async fn invalid_settings_and_members_are_refused() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let c = company(&test, &org).await;
    let project_id = &c.project["id"];
    let set = |extra: Value| {
        let mut input = json!({ "project_id": project_id });
        for (key, value) in extra.as_object().cloned().unwrap_or_default() {
            input[key] = value;
        }
        input
    };
    for (input, needle) in [
        (json!({ "fetch": "shallow" }), "fetch_depth"),
        (json!({ "fetch": "blobless", "fetch_depth": 10 }), "shallow"),
        (
            json!({ "sparse_paths": ["../outside"] }),
            "inside the repository",
        ),
        (json!({ "sparse_paths": ["/abs"] }), "inside the repository"),
        (json!({ "max_workspaces": 0 }), "max_workspaces"),
        (json!({ "disk_budget_bytes": 0 }), "disk_budget_bytes"),
        (
            json!({ "repositories": [{ "repository_id": "rep_019ad6a0c3e47b2a9f1d5e8c4b7a6d99" }] }),
            "not attached",
        ),
        (
            json!({ "team_id": c.team["id"], "worker_id": c.worker["id"] }),
            "not both",
        ),
    ] {
        let message = refused(
            &test,
            &org,
            "workspace_policy.set",
            set(input.clone()),
            ErrorCode::InvalidInput,
        )
        .await;
        assert!(message.contains(needle), "{input}: {message}");
    }
    refused(
        &test,
        &org,
        "workspace_policy.set",
        set(json!({ "worker_id": "wkr_019ad6a0c3e47b2a9f1d5e8c4b7a6d99" })),
        ErrorCode::NotFound,
    )
    .await;
    let other = ok(
        &test,
        &org,
        "project.create",
        json!({ "name": "Other", "key": "OTH" }),
    )
    .await;
    let message = refused(
        &test,
        &org,
        "workspace_policy.set",
        json!({ "project_id": other["id"], "team_id": c.team["id"] }),
        ErrorCode::InvalidInput,
    )
    .await;
    assert!(message.contains("not in this project"), "{message}");

    let Principal::Member {
        org_id,
        member_id,
        user_id,
        ..
    } = org.principal
    else {
        panic!("a test organization's principal is its owner");
    };
    let member = Principal::Member {
        org_id,
        member_id,
        user_id,
        role: Role::Member,
    };
    let denied = call(
        &test,
        &member,
        "workspace_policy.set",
        set(json!({ "max_workspaces": 2 })),
    )
    .await
    .expect_err("a member cannot set a policy");
    assert_eq!(denied.code, ErrorCode::Forbidden);
    call(
        &test,
        &member,
        "workspace_policy.get",
        json!({ "project_id": project_id }),
    )
    .await
    .expect("a member reads the policy");
    test.drop().await;
}

/// The data placement reads: which workers hold a project's repositories, from heartbeats.
#[tokio::test]
async fn worker_repositories_list_what_workers_hold_of_a_project() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let c = company(&test, &org).await;
    let worker_id: gremlet_core::id::WorkerId = c.worker["id"].as_str().unwrap().parse().unwrap();
    let mut tenant = test.database().begin_tenant(org.id.uuid()).await.unwrap();
    for (url, size) in [
        (
            "https://git.example.com/acme/gremlet.git",
            6_200_000_000_i64,
        ),
        ("https://git.example.com/acme/unrelated.git", 10_i64),
    ] {
        sqlx::query(
            "INSERT INTO worker_repository (org_id, worker_id, remote_url, fetch_shape, size_bytes, clone_millis, last_fetch_at) VALUES ($1, $2, $3, 'blobless', $4, 42000, now())",
        )
        .bind(org.id.uuid())
        .bind(worker_id.uuid())
        .bind(url)
        .bind(size)
        .execute(tenant.connection())
        .await
        .unwrap();
    }
    tenant.commit().await.unwrap();

    let page = ok(
        &test,
        &org,
        "worker_repository.list",
        json!({ "project_id": c.project["id"] }),
    )
    .await;
    let items = page["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{page}");
    assert_eq!(items[0]["worker_id"], c.worker["id"]);
    assert_eq!(items[0]["repository_id"], c.repository["id"]);
    assert_eq!(items[0]["fetch"], "blobless");
    assert_eq!(items[0]["size_bytes"], 6_200_000_000_u64);
    assert_eq!(items[0]["clone_millis"], 42000);
    assert!(items[0]["last_fetch_at"].is_string());
    let none = ok(
        &test,
        &org,
        "worker_repository.list",
        json!({ "project_id": c.project["id"], "worker_id": "wkr_019ad6a0c3e47b2a9f1d5e8c4b7a6d99" }),
    )
    .await;
    assert_eq!(none["items"], json!([]));
    test.drop().await;
}

/// Architecture section 7.7 (W6): before a move, the target worker is asked to fetch the
/// project's repositories in the shape the moving team needs. Asking again while it fetches asks
/// nothing new; the repositories are current once the worker acknowledged the prefetch and holds
/// each in that shape; an old prefetch is asked again. Workers that cannot prefetch, and members,
/// are refused.
#[tokio::test]
async fn a_prefetch_is_asked_once_and_the_target_is_current_once_the_worker_fetched() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let c = company(&test, &org).await;
    let worker_id: gremlet_core::id::WorkerId = c.worker["id"].as_str().unwrap().parse().unwrap();
    let input = json!({ "project_id": c.project["id"], "worker_id": c.worker["id"],
        "team_id": c.team["id"] });
    let sql = |statement: &'static str| {
        let test = &test;
        let org_id = org.id.uuid();
        async move {
            let mut tenant = test.database().begin_tenant(org_id).await.unwrap();
            sqlx::query(statement)
                .bind(worker_id.uuid())
                .execute(tenant.connection())
                .await
                .unwrap();
            tenant.commit().await.unwrap();
        }
    };
    let commands = || async {
        let mut tenant = test.database().begin_tenant(org.id.uuid()).await.unwrap();
        let rows: Vec<Value> = sqlx::query_scalar(
            "SELECT payload FROM worker_command WHERE worker_id = $1 AND kind = 'workspace_command' ORDER BY created_at",
        )
        .bind(worker_id.uuid())
        .fetch_all(tenant.connection())
        .await
        .unwrap();
        tenant.commit().await.unwrap();
        rows
    };

    let message = refused(
        &test,
        &org,
        "worker_repository.prefetch",
        input.clone(),
        ErrorCode::Conflict,
    )
    .await;
    assert!(message.contains("workspace.prefetch.v1"), "{message}");
    assert!(commands().await.is_empty());

    sql("UPDATE worker SET features = '{workspace.prefetch.v1}' WHERE id = $1").await;
    ok(
        &test,
        &org,
        "workspace_policy.set",
        json!({ "project_id": c.project["id"], "team_id": c.team["id"], "fetch": "full" }),
    )
    .await;
    let first = ok(&test, &org, "worker_repository.prefetch", input.clone()).await;
    assert_eq!(first["current"], false, "{first}");
    assert!(first["fetched_at"].is_null());
    assert_eq!(
        first["repositories"][0]["repository_id"],
        c.repository["id"]
    );
    assert_eq!(first["repositories"][0]["fetch"], "full");
    assert_eq!(first["repositories"][0]["current"], false);
    let queued = commands().await;
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0]["kind"], "prefetch");
    assert_eq!(queued[0]["project_id"], c.project["id"]);
    assert_eq!(
        queued[0]["repositories"][0]["url"],
        "https://git.example.com/acme/gremlet.git"
    );
    assert_eq!(queued[0]["repositories"][0]["fetch"], "full");

    let again = ok(&test, &org, "worker_repository.prefetch", input.clone()).await;
    assert_eq!(again["requested_at"], first["requested_at"]);
    assert_eq!(
        commands().await.len(),
        1,
        "a prefetch in flight is not asked again"
    );

    sql("UPDATE worker_command SET delivered_at = now(), acked_at = now() WHERE worker_id = $1")
        .await;
    sql("INSERT INTO worker_repository (org_id, worker_id, remote_url, fetch_shape, size_bytes, last_fetch_at) SELECT org_id, id, 'https://git.example.com/acme/gremlet.git', 'blobless', 1000, now() FROM worker WHERE id = $1").await;
    let blobless = ok(&test, &org, "worker_repository.prefetch", input.clone()).await;
    assert_eq!(
        blobless["current"], false,
        "a blobless copy does not serve a team that needs the full history: {blobless}"
    );
    assert!(blobless["fetched_at"].is_string());
    assert_eq!(blobless["repositories"][0]["size_bytes"], 1000);
    sql("UPDATE worker_repository SET fetch_shape = 'full' WHERE worker_id = $1").await;
    let current = ok(&test, &org, "worker_repository.prefetch", input.clone()).await;
    assert_eq!(current["current"], true, "{current}");
    assert_eq!(current["repositories"][0]["current"], true);
    assert!(current["repositories"][0]["last_fetch_at"].is_string());
    assert_eq!(commands().await.len(), 1);

    sql(
        "UPDATE worker_command SET created_at = now() - interval '20 minutes' WHERE worker_id = $1",
    )
    .await;
    let stale = ok(&test, &org, "worker_repository.prefetch", input.clone()).await;
    assert_eq!(stale["current"], false, "{stale}");
    assert_ne!(stale["requested_at"], first["requested_at"]);
    assert_eq!(commands().await.len(), 2, "an old prefetch is asked again");

    let Principal::Member {
        org_id,
        member_id,
        user_id,
        ..
    } = org.principal
    else {
        panic!("a test organization's principal is its owner");
    };
    let member = Principal::Member {
        org_id,
        member_id,
        user_id,
        role: Role::Member,
    };
    let denied = call(&test, &member, "worker_repository.prefetch", input)
        .await
        .expect_err("a member cannot prefetch");
    assert_eq!(denied.code, ErrorCode::Forbidden);
    let message = refused(
        &test,
        &org,
        "worker_repository.prefetch",
        json!({ "project_id": c.project["id"], "worker_id": "wkr_019ad6a0c3e47b2a9f1d5e8c4b7a6d99" }),
        ErrorCode::NotFound,
    )
    .await;
    assert!(message.contains("worker"), "{message}");
    test.drop().await;
}
