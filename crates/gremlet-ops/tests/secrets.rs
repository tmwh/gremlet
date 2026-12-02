//! Secrets through the operation registry, and the envelope under them (SEC-1,
//! architecture section 10.5). Values go in and never come out: not in a response, an
//! error, a stored row, or a log line. The end-to-end parts of US-08.5 and US-17.2 wait for
//! the run frames (WP-07), the workspace (WP-08), and asks (WP-20).

use std::io::Write;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use gremlet_core::ErrorCode;
use gremlet_core::blob::BlobHash;
use gremlet_core::id::{MemberId, UserId};
use gremlet_core::model::{Role, Via};
use gremlet_core::principal::Principal;
use gremlet_ops::testing::{TestOrganization, TestPlatform, master_key};
use gremlet_ops::{
    BlobStore, Keyring, MasterKey, MasterKeyCheck, Platform, Registry, StartupError,
};
use serde_json::{Value, json};
use sqlx::AssertSqlSafe;

const VALUES: &[&str] = &[
    "organization-plaintext-7f3a",
    "project-plaintext-91c2",
    "member-plaintext-44d0",
    "issue-plaintext-c81e",
    "replaced-plaintext-0b5f",
    "refused-plaintext-e6a9",
];

#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);

impl Write for Logs {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("log buffer").extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Logs {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().expect("log buffer")).into_owned()
    }
}

/// Everything the platform logs in this test binary, at every level. A global subscriber,
/// because a thread's own default can miss events whose interest another test's thread
/// cached first.
fn capture() -> Logs {
    static LOGS: std::sync::OnceLock<Logs> = std::sync::OnceLock::new();
    LOGS.get_or_init(|| {
        let logs = Logs::default();
        let writer = logs.clone();
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_writer(move || writer.clone())
            .init();
        logs
    })
    .clone()
}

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

async fn member(test: &TestPlatform, org: &TestOrganization, name: &str) -> Principal {
    let org_id = org.principal.org_id();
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

fn member_id(principal: &Principal) -> String {
    let member_id = principal.member_id();
    member_id.to_string()
}

fn hex(text: &str) -> String {
    text.bytes().map(|b| format!("{b:02x}")).collect()
}

/// Every row of every table, as text, read past row-level security.
async fn every_row(test: &TestPlatform) -> String {
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT relname::text FROM pg_class WHERE relnamespace = 'public'::regnamespace AND relkind IN ('r', 'p') ORDER BY 1",
    )
    .fetch_all(test.database().pool())
    .await
    .expect("catalog");
    let mut text = String::new();
    for table in tables {
        let rows: String = sqlx::query_scalar(AssertSqlSafe(format!(
            "SELECT coalesce(string_agg(t::text, E'\\n'), '') FROM {table} t"
        )))
        .fetch_one(test.database().pool())
        .await
        .expect("rows");
        text.push_str(&rows);
    }
    text
}

fn assert_no_value(place: &str, text: &str) {
    for value in VALUES {
        assert!(!text.contains(value), "{place} holds {value:?}");
        assert!(
            !text.contains(&hex(value)),
            "{place} holds {value:?} in hex"
        );
    }
}

#[tokio::test]
async fn secret_values_never_leave_through_responses_errors_rows_or_logs() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let logs = capture();
    let alpha = test.organization("alpha", "ALP").await;
    let owner = alpha.principal.clone();
    let plain = member(&test, &alpha, "plain").await;
    let project = ok(
        &test,
        &owner,
        "project.create",
        json!({ "name": "Main", "key": "MAIN" }),
    )
    .await;
    let issue = ok(
        &test,
        &owner,
        "issue.create",
        json!({ "title": "Deploy", "project_id": project["id"] }),
    )
    .await;

    let mut seen = Vec::new();
    for input in [
        json!({ "name": "TOKEN", "value": VALUES[0] }),
        json!({ "name": "TOKEN", "value": VALUES[1], "project_id": project["id"] }),
        json!({ "name": "TOKEN", "value": VALUES[2], "member_id": member_id(&owner) }),
        json!({ "name": "TOKEN", "value": VALUES[3], "issue_id": issue["id"] }),
        json!({ "name": "TOKEN", "value": VALUES[4] }),
    ] {
        let secret = ok(&test, &owner, "secret.set", input).await;
        assert_eq!(secret["name"], "TOKEN");
        assert!(secret.get("value").is_none() && secret.get("ciphertext").is_none());
        seen.push(secret.to_string());
    }
    let organization = ok(&test, &owner, "secret.list", json!({})).await;
    assert_eq!(organization["items"].as_array().map(Vec::len), Some(1));
    seen.push(organization.to_string());
    for scope in [
        json!({ "project_id": project["id"] }),
        json!({ "member_id": member_id(&owner) }),
        json!({ "issue_id": issue["id"] }),
    ] {
        seen.push(ok(&test, &owner, "secret.list", scope).await.to_string());
    }
    seen.push(
        ok(
            &test,
            &owner,
            "secret.delete",
            json!({ "name": "TOKEN", "issue_id": issue["id"] }),
        )
        .await
        .to_string(),
    );

    let refused_value = VALUES[5];
    for (principal, input, code) in [
        (
            &owner,
            json!({ "name": "1BAD", "value": refused_value }),
            ErrorCode::InvalidInput,
        ),
        (
            &owner,
            json!({ "name": "PATH", "value": refused_value }),
            ErrorCode::InvalidInput,
        ),
        (
            &owner,
            json!({ "name": "OK", "value": format!("{refused_value}\u{0}") }),
            ErrorCode::InvalidInput,
        ),
        (
            &owner,
            json!({ "name": "OK", "value": refused_value.repeat(4000) }),
            ErrorCode::InvalidInput,
        ),
        (
            &owner,
            json!({ "name": "OK", "value": [refused_value] }),
            ErrorCode::InvalidInput,
        ),
        (
            &owner,
            json!({ "name": "OK", "value": { "nested": refused_value } }),
            ErrorCode::InvalidInput,
        ),
        (
            &owner,
            json!({ "name": "OK", "value": 7_123_456_789_u64 }),
            ErrorCode::InvalidInput,
        ),
        (
            &owner,
            json!({ "name": "OK", "value": refused_value, "project_id": project["id"], "issue_id": issue["id"] }),
            ErrorCode::InvalidInput,
        ),
        (
            &owner,
            json!({ "name": "OK", "value": refused_value, "member_id": member_id(&plain) }),
            ErrorCode::Forbidden,
        ),
        (
            &plain,
            json!({ "name": "OK", "value": refused_value }),
            ErrorCode::Forbidden,
        ),
        (
            &owner,
            json!({ "name": "OK", "value": refused_value, "project_id": "prj_019ad6a0c3e47b2a9f1d5e8c4b7a6d99" }),
            ErrorCode::NotFound,
        ),
    ] {
        let message = refused(&test, principal, "secret.set", input, code).await;
        assert!(!message.contains("7123456789"), "{message}");
        seen.push(message);
    }

    assert_no_value("a response or an error", &seen.join("\n"));
    let rows = every_row(&test).await;
    assert!(rows.contains("secret.set"), "the writes were audited");
    assert_no_value("a stored row", &rows);

    test.platform
        .rotate_organization_key(alpha.id)
        .await
        .expect("rotates");
    sqlx::query("UPDATE secret SET ciphertext = '\\x00112233445566778899aabbccddeeff00' WHERE scope = 'project'")
        .execute(test.database().pool())
        .await
        .expect("corrupt one secret");
    let error = test
        .platform
        .rotate_organization_key(alpha.id)
        .await
        .expect_err("a corrupt secret stops the rotation");
    assert_eq!(error.code, ErrorCode::Internal);
    assert_no_value("a rotation error", &error.message);

    let logs = logs.text();
    assert!(
        logs.contains("does not open"),
        "the failure was logged: {logs}"
    );
    assert!(logs.contains("organization data key rotated"), "{logs}");
    assert_no_value("the log", &logs);
    test.drop().await;
}

#[tokio::test]
async fn secrets_follow_their_scope_rules() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let owner = alpha.principal.clone();
    let plain = member(&test, &alpha, "plain").await;
    let project = ok(
        &test,
        &owner,
        "project.create",
        json!({ "name": "Main", "key": "MAIN" }),
    )
    .await;
    let private = ok(
        &test,
        &owner,
        "project.create",
        json!({ "name": "Hidden", "key": "HID", "visibility": "private" }),
    )
    .await;
    let issue = ok(
        &test,
        &owner,
        "issue.create",
        json!({ "title": "Deploy", "project_id": project["id"] }),
    )
    .await;

    let first = ok(
        &test,
        &owner,
        "secret.set",
        json!({ "name": "TOKEN", "value": "value-one" }),
    )
    .await;
    let second = ok(
        &test,
        &owner,
        "secret.set",
        json!({ "name": "TOKEN", "value": "value-two" }),
    )
    .await;
    assert_eq!(
        first["id"], second["id"],
        "a replaced value keeps its secret"
    );
    assert_eq!(first["scope"], "organization");
    assert!(first["last_used_at"].is_null());

    for name in [
        "path",
        "HOME",
        "GREMLET_TOKEN",
        "gremlet_x",
        "",
        "A-B",
        "É",
        &"A".repeat(129),
    ] {
        refused(
            &test,
            &owner,
            "secret.set",
            json!({ "name": name, "value": "a-valid-value" }),
            ErrorCode::InvalidInput,
        )
        .await;
    }
    ok(
        &test,
        &owner,
        "secret.set",
        json!({ "name": "_A1", "value": "a-valid-value" }),
    )
    .await;
    for value in ["", "1234567"] {
        refused(
            &test,
            &owner,
            "secret.set",
            json!({ "name": "OK", "value": value }),
            ErrorCode::InvalidInput,
        )
        .await;
    }
    let short = test
        .platform
        .call(
            owner.clone(),
            Via::Api,
            "secret.set",
            json!({ "name": "OK", "value": "1234567" }),
        )
        .await
        .expect_err("a value under the minimum is refused");
    assert!(
        short.message.contains("at least 8 bytes") && short.message.contains("scrubbed"),
        "the refusal says why: {}",
        short.message
    );
    assert!(!short.message.contains("1234567"), "{}", short.message);

    refused(
        &test,
        &plain,
        "secret.set",
        json!({ "name": "X", "value": "a-valid-value", "project_id": project["id"] }),
        ErrorCode::Forbidden,
    )
    .await;
    refused(
        &test,
        &plain,
        "secret.delete",
        json!({ "name": "TOKEN" }),
        ErrorCode::Forbidden,
    )
    .await;
    let names = ok(&test, &plain, "secret.list", json!({})).await;
    assert_eq!(
        names["items"].as_array().map(Vec::len),
        Some(2),
        "members see organization names"
    );
    ok(
        &test,
        &plain,
        "secret.list",
        json!({ "project_id": project["id"] }),
    )
    .await;
    refused(
        &test,
        &plain,
        "secret.list",
        json!({ "project_id": private["id"] }),
        ErrorCode::NotFound,
    )
    .await;
    ok(
        &test,
        &owner,
        "secret.list",
        json!({ "project_id": private["id"] }),
    )
    .await;

    let own = ok(
        &test,
        &plain,
        "secret.set",
        json!({ "name": "MINE", "value": "a-valid-value", "member_id": member_id(&plain) }),
    )
    .await;
    assert_eq!(own["scope"], "member");
    assert_eq!(own["member_id"], member_id(&plain));
    refused(
        &test,
        &owner,
        "secret.list",
        json!({ "member_id": member_id(&plain) }),
        ErrorCode::Forbidden,
    )
    .await;
    refused(
        &test,
        &owner,
        "secret.delete",
        json!({ "name": "MINE", "member_id": member_id(&plain) }),
        ErrorCode::Forbidden,
    )
    .await;
    let mine = ok(
        &test,
        &plain,
        "secret.list",
        json!({ "member_id": member_id(&plain) }),
    )
    .await;
    assert_eq!(mine["items"][0]["name"], "MINE");

    let on_issue = ok(
        &test,
        &plain,
        "secret.set",
        json!({ "name": "ISSUE_TOKEN", "value": "a-valid-value", "issue_id": issue["id"] }),
    )
    .await;
    assert_eq!(on_issue["issue_id"], issue["id"]);
    ok(
        &test,
        &plain,
        "secret.delete",
        json!({ "name": "ISSUE_TOKEN", "issue_id": issue["id"] }),
    )
    .await;
    refused(
        &test,
        &plain,
        "secret.delete",
        json!({ "name": "ISSUE_TOKEN", "issue_id": issue["id"] }),
        ErrorCode::NotFound,
    )
    .await;
    refused(
        &test,
        &owner,
        "secret.list",
        json!({ "project_id": project["id"], "member_id": member_id(&owner) }),
        ErrorCode::InvalidInput,
    )
    .await;
    test.drop().await;
}

#[tokio::test]
async fn the_database_is_bound_to_one_master_key() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    assert_eq!(
        test.platform
            .verify_master_key()
            .await
            .expect("first start"),
        MasterKeyCheck::Recorded
    );
    assert_eq!(
        test.platform.verify_master_key().await.expect("next start"),
        MasterKeyCheck::Matches
    );
    ok(
        &test,
        &alpha.principal,
        "secret.set",
        json!({ "name": "TOKEN", "value": VALUES[0] }),
    )
    .await;

    let other = Platform::new(
        test.database().clone(),
        Registry::standard(),
        Keyring::new(MasterKey::from_bytes(&[1; 32])),
    );
    assert!(matches!(
        other.verify_master_key().await,
        Err(StartupError::WrongMasterKey)
    ));
    let error = other
        .call(
            alpha.principal.clone(),
            Via::Api,
            "secret.set",
            json!({ "name": "OTHER", "value": VALUES[1] }),
        )
        .await
        .expect_err("another master key cannot open the organization's key");
    assert_eq!(error.code, ErrorCode::Internal);
    assert_no_value("the error", &error.message);
    test.drop().await;
}

#[tokio::test]
async fn stored_objects_are_sealed_and_every_key_version_stays_readable() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let scratch = tempfile::tempdir().expect("scratch directory");
    let platform = Platform::new(
        test.database().clone(),
        Registry::standard(),
        Keyring::new(master_key()),
    )
    .with_blob_store(BlobStore::local(scratch.path()).expect("a local store"));
    let blobs = platform.blobs().expect("blob service");
    let index = |hash: BlobHash| {
        let db = test.database().clone();
        async move {
            let mut tenant = db.begin_tenant(alpha.id.uuid()).await.expect("tenant");
            let row = tenant.blob(hash).await.expect("index").expect("indexed");
            tenant.commit().await.expect("commit");
            row.key_version
        }
    };
    let file = |hash: BlobHash| {
        std::fs::read(
            scratch
                .path()
                .join(alpha.id.to_string())
                .join(hash.to_string()),
        )
        .expect("object file")
    };

    let first = Bytes::from_static(b"object-plaintext-before-rotation");
    let first_hash = BlobHash::digest(&first);
    blobs
        .put(alpha.id, first_hash, first.clone())
        .await
        .expect("put");
    assert_eq!(index(first_hash).await, 1);
    assert!(
        !file(first_hash)
            .windows(first.len())
            .any(|w| w == first.as_ref()),
        "sealed on disk"
    );

    assert_eq!(
        platform
            .rotate_organization_key(alpha.id)
            .await
            .expect("rotates"),
        2
    );
    let second = Bytes::from_static(b"object-plaintext-after-rotation");
    let second_hash = BlobHash::digest(&second);
    blobs
        .put(alpha.id, second_hash, second.clone())
        .await
        .expect("put");
    assert_eq!(index(second_hash).await, 2);
    assert_eq!(
        blobs.get(alpha.id, first_hash).await.expect("get"),
        Some(first.clone())
    );
    assert_eq!(
        blobs.get(alpha.id, second_hash).await.expect("get"),
        Some(second)
    );
    blobs
        .put(alpha.id, first_hash, first.clone())
        .await
        .expect("a duplicate");
    assert_eq!(index(first_hash).await, 1, "a duplicate keeps its version");

    let legacy = Bytes::from_static(b"object stored as plaintext before encryption");
    let legacy_hash = BlobHash::digest(&legacy);
    std::fs::write(
        scratch
            .path()
            .join(alpha.id.to_string())
            .join(legacy_hash.to_string()),
        &legacy,
    )
    .expect("a plaintext object");
    let mut tenant = test
        .database()
        .begin_tenant(alpha.id.uuid())
        .await
        .expect("tenant");
    tenant
        .index_blob(legacy_hash, 44, 0)
        .await
        .expect("index version zero");
    tenant.commit().await.expect("commit");
    assert_eq!(
        blobs.get(alpha.id, legacy_hash).await.expect("get"),
        Some(legacy)
    );
    test.drop().await;
}
