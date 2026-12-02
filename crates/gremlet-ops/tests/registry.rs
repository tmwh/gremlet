//! The registry's contract (section 9.1): validation, the transaction, and the
//! audit and change-feed rows that every write produces.

use gremlet_core::id::{ApiTokenId, MemberId, UserId};
use gremlet_core::model::{Role, Via};
use gremlet_core::principal::Principal;
use gremlet_core::{ErrorCode, Result};
use gremlet_db::{NewAuditEvent, audit_hash};
use gremlet_ops::credentials::{
    Audience, Caller, ELEVATED_OPERATIONS, Grant, READ_SCOPE, SCOPES, TOKENS_MAY_CALL,
    TOKENS_NEVER_CALL, required_scope, scope,
};
use gremlet_ops::testing::TestPlatform;
use gremlet_ops::{
    Capability, Cx, Decision, Effect, Exposure, HttpBinding, Operation, OperationDef, Registry,
};
use serde_json::{Value, json};
use sqlx::Row;

#[tokio::test]
async fn issue_operations_round_trip() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let call = |name: &'static str, input: Value| {
        test.platform
            .call(org.principal.clone(), Via::Api, name, input)
    };

    let organization = call("organization.get", json!({}))
        .await
        .expect("organization.get");
    assert_eq!(organization["id"], json!(org.id.to_string()));
    assert_eq!(organization["issue_prefix"], json!("ACM"));

    let first = call("issue.create", json!({ "title": "  First  " }))
        .await
        .expect("issue.create");
    assert_eq!(first["key"], json!("ACM-1"));
    assert_eq!(first["title"], json!("First"));
    assert_eq!(first["status"], json!("todo"));
    assert_eq!(first["priority"], json!("none"));
    let second = call(
        "issue.create",
        json!({ "title": "Second", "status": "backlog", "priority": "high" }),
    )
    .await
    .expect("issue.create");
    assert_eq!(second["key"], json!("ACM-2"));
    call("issue.create", json!({ "title": "Third" }))
        .await
        .expect("issue.create");

    let page = call("issue.list", json!({ "limit": 2 }))
        .await
        .expect("issue.list");
    let keys: Vec<&str> = page["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|i| i["key"].as_str().expect("key"))
        .collect();
    assert_eq!(keys, ["ACM-3", "ACM-2"]);
    let cursor = page["next_cursor"].clone();
    let page = call("issue.list", json!({ "limit": 2, "cursor": cursor }))
        .await
        .expect("issue.list");
    assert_eq!(page["items"][0]["key"], json!("ACM-1"));
    assert_eq!(page["next_cursor"], Value::Null);

    let backlog = call("issue.list", json!({ "status": "backlog" }))
        .await
        .expect("issue.list");
    assert_eq!(backlog["items"].as_array().map(Vec::len), Some(1));

    for (name, input) in [
        ("issue.create", json!({ "title": "   " })),
        ("issue.create", json!({ "title": "x", "colour": "red" })),
        ("issue.create", json!({ "title": "x", "status": "open" })),
        ("issue.list", json!({ "limit": 0 })),
        ("issue.list", json!({ "cursor": "not-a-cursor" })),
        ("organization.get", json!({ "id": "x" })),
    ] {
        let error = call(name, input.clone())
            .await
            .expect_err("invalid input is refused");
        assert_eq!(error.code, ErrorCode::InvalidInput, "{name} {input}");
    }
    let error = call("issue.delete", json!({}))
        .await
        .expect_err("unknown operation");
    assert_eq!(error.code, ErrorCode::NotFound);

    let mut tenant = test
        .database()
        .begin_tenant(org.id.uuid())
        .await
        .expect("tenant");
    let changes =
        sqlx::query("SELECT entity_type, entity_id, operation, data FROM change_event ORDER BY id")
            .fetch_all(tenant.connection())
            .await
            .expect("change events");
    assert_eq!(
        changes.len(),
        3,
        "one change per issue created, none for reads or refusals"
    );
    let data: Value = changes[0].get("data");
    assert_eq!(
        data, first,
        "the change feed carries the public representation"
    );
    assert_eq!(changes[0].get::<String, _>("operation"), "created");

    let audit = sqlx::query(
        "SELECT seq, occurred_at, principal_type, principal_id, via, operation, resource_type, resource_id, decision, summary, previous_hash, hash, id FROM audit_event ORDER BY seq",
    )
    .fetch_all(tenant.connection())
    .await
    .expect("audit events");
    assert_eq!(audit.len(), 3, "one audit row per write");
    let mut previous: Option<Vec<u8>> = None;
    for row in &audit {
        let event = NewAuditEvent {
            id: row.get("id"),
            occurred_at: row.get("occurred_at"),
            principal_type: row.get("principal_type"),
            principal_id: row.get("principal_id"),
            on_behalf_of_member_id: None,
            via: row.get("via"),
            operation: row.get("operation"),
            resource_type: row.get("resource_type"),
            resource_id: row.get("resource_id"),
            decision: row.get("decision"),
            summary: row.get("summary"),
        };
        assert_eq!(row.get::<Option<Vec<u8>>, _>("previous_hash"), previous);
        let hash = audit_hash(org.id.uuid(), row.get("seq"), previous.as_deref(), &event);
        assert_eq!(
            row.get::<Vec<u8>, _>("hash"),
            hash,
            "the audit chain verifies"
        );
        previous = Some(hash);
    }
    assert_eq!(
        audit[0].get::<String, _>("summary"),
        "issue.create ACM-1 First"
    );
    assert_eq!(audit[0].get::<String, _>("via"), "api");
    drop(tenant);
    test.drop().await;
}

struct AlwaysDenied;

impl Operation for AlwaysDenied {
    type Input = serde_json::Map<String, Value>;
    type Output = Value;

    const DEF: OperationDef = OperationDef {
        name: "test.denied",
        summary: "Always denied",
        description: "A test operation that every principal is refused.",
        http: HttpBinding::post("/v1/test/denied"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: "{}",
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Deny("nobody may".into()))
    }

    async fn execute(_: &mut Cx, _: Self::Input) -> Result<Self::Output> {
        unreachable!("a denied call never executes")
    }
}

struct ForgetsItsChange;

impl Operation for ForgetsItsChange {
    type Input = serde_json::Map<String, Value>;
    type Output = Value;

    const DEF: OperationDef = OperationDef {
        name: "test.forgets",
        summary: "Writes without reporting",
        description: "A test write operation that changes a row and reports no change.",
        http: HttpBinding::post("/v1/test/forgets"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: "{}",
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, _: Self::Input) -> Result<Self::Output> {
        sqlx::query("UPDATE project SET next_issue_number = 100")
            .execute(cx.tenant().connection())
            .await
            .map_err(|e| gremlet_core::Error::internal(e.to_string()))?;
        Ok(Value::Null)
    }
}

#[tokio::test]
async fn a_denied_call_is_audited_and_a_silent_write_is_rolled_back() {
    let Some(test) = TestPlatform::with_registry(
        Registry::standard()
            .with::<AlwaysDenied>()
            .with::<ForgetsItsChange>(),
    )
    .await
    else {
        return;
    };
    let org = test.organization("acme", "ACM").await;

    let error = test
        .platform
        .call(
            org.principal.clone(),
            Via::McpRemote,
            "test.denied",
            json!({}),
        )
        .await
        .expect_err("denied");
    assert_eq!(error.code, ErrorCode::Forbidden);
    assert_eq!(error.message, "nobody may");

    let error = test
        .platform
        .call(org.principal.clone(), Via::Api, "test.forgets", json!({}))
        .await
        .expect_err("a write without a change is an error");
    assert_eq!(error.code, ErrorCode::Internal);

    let mut tenant = test
        .database()
        .begin_tenant(org.id.uuid())
        .await
        .expect("tenant");
    let denied: Vec<(String, String, String)> =
        sqlx::query_as("SELECT operation, decision, via FROM audit_event ORDER BY seq")
            .fetch_all(tenant.connection())
            .await
            .expect("audit events");
    assert_eq!(
        denied,
        [("test.denied".into(), "denied".into(), "mcp_remote".into())]
    );
    let next: i64 = sqlx::query_scalar("SELECT next_issue_number FROM project")
        .fetch_one(tenant.connection())
        .await
        .expect("organization");
    assert_eq!(next, 1, "the unreported write was rolled back");
    drop(tenant);
    test.drop().await;
}

/// Audit events are written by the commit, as the transaction's last statements, in one link
/// of the chain each; a transaction that never commits writes none. The commit is the only way
/// a transaction ends with its writes kept, so no path keeps its writes and loses its audit.
#[tokio::test]
async fn audit_events_are_written_by_the_commit_and_never_without_it() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let member = org.principal.member_id().uuid();
    let event = |summary| NewAuditEvent {
        id: uuid::Uuid::now_v7(),
        occurred_at: time::OffsetDateTime::now_utc(),
        principal_type: "member",
        principal_id: member,
        on_behalf_of_member_id: None,
        via: "api",
        operation: "issue.create",
        resource_type: None,
        resource_id: None,
        decision: "allowed",
        summary,
    };
    let written = async || {
        sqlx::query("SELECT seq, previous_hash, hash FROM audit_event WHERE summary LIKE 'kept %' ORDER BY seq")
            .fetch_all(test.database().pool())
            .await
            .unwrap()
    };

    let mut dropped = test.database().begin_tenant(org.id.uuid()).await.unwrap();
    dropped.append_audit_event(&event("kept never"));
    drop(dropped);
    assert!(
        written().await.is_empty(),
        "a transaction that never commits writes no audit"
    );

    let mut kept = test.database().begin_tenant(org.id.uuid()).await.unwrap();
    kept.append_audit_event(&event("kept first"));
    kept.append_audit_event(&event("kept second"));
    assert!(
        written().await.is_empty(),
        "nothing is written before the commit"
    );
    kept.commit().await.unwrap();
    let rows = written().await;
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows[1].get::<i64, _>("seq"),
        rows[0].get::<i64, _>("seq") + 1
    );
    assert_eq!(
        rows[1].get::<Option<Vec<u8>>, _>("previous_hash"),
        Some(rows[0].get::<Vec<u8>, _>("hash")),
        "the second event links to the first"
    );
    test.drop().await;
}

struct AlwaysCollides;

impl Operation for AlwaysCollides {
    type Input = serde_json::Map<String, Value>;
    type Output = Value;

    const DEF: OperationDef = OperationDef {
        name: "test.collides",
        summary: "Always runs into another transaction",
        description: "A test write operation whose every transaction ends in a deadlock.",
        http: HttpBinding::post("/v1/test/collides"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: "{}",
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(_: &mut Cx, _: Self::Input) -> Result<Self::Output> {
        Err(gremlet_core::Error::transient("deadlock detected"))
    }
}

struct CollidesOutside;

impl Operation for CollidesOutside {
    type Input = serde_json::Map<String, Value>;
    type Output = Value;

    const DEF: OperationDef = OperationDef {
        name: "test.collides_outside",
        summary: "Reaches outside, then runs into another transaction",
        description: "A test write operation that acts outside the platform, then deadlocks.",
        http: HttpBinding::post("/v1/test/collides-outside"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: "{}",
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, _: Self::Input) -> Result<Self::Output> {
        cx.reach_outside();
        Err(gremlet_core::Error::transient("deadlock detected"))
    }
}

/// A transaction a deadlock ends is run again at most three times in all; then the caller is
/// told that nothing was done and when to try again. A change that reached outside the
/// platform first is never run again, and the caller is told to check before sending it again.
#[tokio::test]
async fn a_deadlocked_call_is_run_again_three_times_and_never_after_it_reached_outside() {
    let Some(test) = TestPlatform::with_registry(
        Registry::standard()
            .with::<AlwaysCollides>()
            .with::<CollidesOutside>(),
    )
    .await
    else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let retried = || test.platform.registry().transactions_retried();

    let error = test
        .platform
        .call(org.principal.clone(), Via::Api, "test.collides", json!({}))
        .await
        .expect_err("every attempt deadlocks");
    assert_eq!(error.code, ErrorCode::TryAgain, "{error}");
    assert_eq!(error.retry_after, Some(1));
    assert!(error.message.contains("nothing was done"), "{error}");
    assert_eq!(retried(), 2, "three attempts in all");

    let error = test
        .platform
        .call(
            org.principal.clone(),
            Via::Api,
            "test.collides_outside",
            json!({}),
        )
        .await
        .expect_err("it deadlocks after it reached outside");
    assert_eq!(error.code, ErrorCode::OutcomeUnknown, "{error}");
    assert!(
        error
            .message
            .contains("check there before sending it again"),
        "{error}"
    );
    assert_eq!(retried(), 2, "it was not run again");
    test.drop().await;
}

struct FailsOutside;

impl Operation for FailsOutside {
    type Input = serde_json::Map<String, Value>;
    type Output = Value;

    const DEF: OperationDef = OperationDef {
        name: "test.fails_outside",
        summary: "Fails inside the platform, or after it reached outside",
        description: "A test write that fails as GitHub does when it answers 502, after it \
            reached outside when reached is true.",
        http: HttpBinding::post("/v1/test/fails-outside"),
        capability: Capability::Issues,
        effect: Effect::Write,
        exposure: Exposure::ALL,
        example: "{}",
    };

    async fn authorize(_: &mut Cx, _: &Self::Input) -> Result<Decision> {
        Ok(Decision::Allow)
    }

    async fn execute(cx: &mut Cx, input: Self::Input) -> Result<Self::Output> {
        if input.get("reached") == Some(&Value::Bool(true)) {
            cx.reach_outside();
        }
        Err(gremlet_core::Error::internal("GitHub answered 502"))
    }
}

/// A failure after the change reached outside, such as GitHub answering 5xx or not at all, is
/// never answered as a retryable internal failure: the caller is told to check first. Before
/// it reached outside, the failure stays internal.
#[tokio::test]
async fn an_internal_failure_after_reaching_outside_answers_outcome_unknown() {
    let Some(test) = TestPlatform::with_registry(Registry::standard().with::<FailsOutside>()).await
    else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let call = |input: Value| {
        test.platform
            .call(org.principal.clone(), Via::Api, "test.fails_outside", input)
    };
    let error = call(json!({ "reached": true }))
        .await
        .expect_err("it fails");
    assert_eq!(error.code, ErrorCode::OutcomeUnknown, "{error}");
    let error = call(json!({})).await.expect_err("it fails");
    assert_eq!(error.code, ErrorCode::Internal, "{error}");
    test.drop().await;
}

/// Storing the same content twice succeeds and keeps one object: a write run again after a
/// deadlock stores what it stored before.
#[tokio::test]
async fn the_same_content_stored_twice_is_one_object() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let blobs = test.platform.blobs().expect("a content store");
    let bytes = bytes::Bytes::from_static(b"the same content");
    let hash = gremlet_core::blob::BlobHash::digest(&bytes);
    blobs.put(org.id, hash, bytes.clone()).await.expect("first");
    blobs
        .put(org.id, hash, bytes.clone())
        .await
        .expect("second");
    assert_eq!(blobs.get(org.id, hash).await.expect("read"), Some(bytes));
    let indexed: i64 = sqlx::query_scalar("SELECT count(*) FROM blob WHERE hash = $1")
        .bind(hash.as_bytes().as_slice())
        .fetch_one(test.database().pool())
        .await
        .unwrap();
    assert_eq!(indexed, 1);
    test.drop().await;
}

#[test]
fn every_operation_says_whether_a_token_may_call_it() {
    let registry = Registry::standard();
    let defs: Vec<OperationDef> = registry.definitions().collect();
    for def in &defs {
        let may = TOKENS_MAY_CALL.contains(&def.name);
        assert!(
            may != TOKENS_NEVER_CALL.contains(&def.name),
            "{} must be in exactly one of TOKENS_MAY_CALL and TOKENS_NEVER_CALL",
            def.name
        );
        assert!(
            !may || def.exposure.api || def.exposure.mcp_remote,
            "{} is on no surface a token reaches",
            def.name
        );
        assert!(
            !may || def.effect == Effect::Read || scope(required_scope(def)).is_some(),
            "{} writes, and no scope names {}",
            def.name,
            required_scope(def)
        );
    }
    for listed in TOKENS_MAY_CALL.iter().chain(TOKENS_NEVER_CALL) {
        assert!(
            defs.iter().any(|def| def.name == *listed),
            "{listed} is not in the registry"
        );
    }
    for (name, needed) in ELEVATED_OPERATIONS {
        let def = defs
            .iter()
            .find(|def| def.name == *name)
            .unwrap_or_else(|| panic!("{name} is not in the registry"));
        assert!(TOKENS_MAY_CALL.contains(name), "{name}");
        assert_eq!(
            def.effect,
            Effect::Write,
            "{name} must not be reachable under read"
        );
        assert_eq!(required_scope(def), *needed);
        assert!(
            scope(needed).is_some_and(|scope| scope.elevated),
            "{name} is reachable under {needed}, which is not an elevated scope"
        );
    }
    for scope in SCOPES.iter().filter(|scope| scope.name != READ_SCOPE) {
        assert!(
            defs.iter()
                .any(|def| def.capability.as_str() == scope.name
                    && TOKENS_MAY_CALL.contains(&def.name)),
            "a token calls nothing with the scope {}",
            scope.name
        );
    }

    let session_only = defs.iter().filter(|def| {
        [
            "workspace_terminal.",
            "enrollment_token.",
            "worker_pairing.",
            "device_request.",
            "oauth_request.",
        ]
        .iter()
        .any(|prefix| def.name.starts_with(prefix))
            || (["worker_login.", "member.", "invitation."]
                .iter()
                .any(|prefix| def.name.starts_with(prefix))
                && def.effect == Effect::Write)
            || [
                "api_token.create",
                "member.revoke_credentials",
                "secret.set",
                "secret.delete",
                "organization_key.set",
                "organization_key.delete",
                "organization_settings.update",
                "ask.answer",
                "approval.decide",
                "gate_policy.set",
                "github_app.create",
                "github_installation.connect",
            ]
            .contains(&def.name)
    });
    let mut count = 0;
    for def in session_only {
        count += 1;
        assert!(
            TOKENS_NEVER_CALL.contains(&def.name),
            "a token must never call {}",
            def.name
        );
    }
    assert!(count >= 25, "{count}");
}

fn token_caller(principal: &Principal, scopes: &[&str]) -> Caller {
    Caller {
        principal: principal.clone(),
        grant: Grant::Token {
            id: ApiTokenId::new(),
            audiences: vec![Audience::Api],
            scopes: scopes.iter().map(|scope| (*scope).to_owned()).collect(),
            expires_at: (time::OffsetDateTime::now_utc() + time::Duration::days(1)).into(),
        },
    }
}

#[tokio::test]
async fn a_token_changes_what_teams_may_do_only_with_an_elevated_scope_and_within_its_role() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    test.structure_fixtures(&org).await;
    test.template_fixtures(&org).await;
    let system = test.database().system();
    let (user_id, member_id) = (UserId::new(), MemberId::new());
    system
        .create_user(user_id.uuid(), "pat@example.test", "pat", None)
        .await
        .expect("a user is created");
    system
        .add_member(member_id.uuid(), org.id.uuid(), user_id.uuid(), "member")
        .await
        .expect("a member is added");
    let member = Principal::Member {
        org_id: org.id,
        member_id,
        user_id,
        role: Role::Member,
    };
    let not_elevated: Vec<&str> = SCOPES
        .iter()
        .filter(|scope| !scope.elevated)
        .map(|scope| scope.name)
        .collect();
    let registry = Registry::standard();
    for (name, needed) in ELEVATED_OPERATIONS {
        let def = registry.definition(name).expect(name);
        let example: Value = serde_json::from_str(def.example).expect(name);
        let error = test
            .platform
            .call_as(
                &token_caller(&org.principal, &not_elevated),
                Via::Api,
                name,
                example.clone(),
            )
            .await
            .expect_err(name);
        assert_eq!(error.code, ErrorCode::Forbidden, "{name}: {error}");
        assert!(error.message.contains(needed), "{name}: {error}");
        if ["run.force_end", "relocation.start", "relocation.cancel"].contains(name) {
            continue;
        }
        let error = test
            .platform
            .call_as(&token_caller(&member, &[needed]), Via::Api, name, example)
            .await
            .expect_err(name);
        assert_eq!(error.code, ErrorCode::Forbidden, "{name}: {error}");
        assert!(!error.message.contains("scopes"), "{name}: {error}");
    }
    test.drop().await;
}
