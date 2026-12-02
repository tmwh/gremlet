//! Drives (architecture section 8.8, DRV-1): the read and write rule of each scope for a
//! person and for a team, versions, history, restore, the reserved folders, and the quota.

#![allow(clippy::unwrap_used)]

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use gremlet_core::ErrorCode;
use gremlet_core::blob::{BlobHash, DRIVE_SYNC_MAX_BYTES, DRIVE_SYNC_MAX_FILES};
use gremlet_core::id::{IssueId, MemberId, RunId, UserId};
use gremlet_core::model::{Role, Via};
use gremlet_core::principal::Principal;
use gremlet_core::worker::WorkerCredential;
use gremlet_ops::runs::{Command, EndReport, ReportedPhase, StatusReport, ToolCallRequest};
use gremlet_ops::testing::{OneWorker, TestOrganization, TestPlatform, master_key};
use gremlet_ops::toolset::WriteLimits;
use gremlet_ops::{
    BlobStore, DriveOutcome, Keyring, Platform, Registry, ReportedDriveChange,
    ReportedDriveChanges, Retention, RunReport,
};
use serde_json::{Value, json};
use uuid::Uuid;

async fn call(
    platform: &Platform,
    who: &Principal,
    name: &str,
    input: Value,
) -> gremlet_core::Result<Value> {
    platform.call(who.clone(), Via::Api, name, input).await
}

async fn ok(platform: &Platform, who: &Principal, name: &str, input: Value) -> Value {
    call(platform, who, name, input)
        .await
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn refused(result: gremlet_core::Result<Value>) -> (ErrorCode, String) {
    let error = result.expect_err("the call is refused");
    (error.code, error.message)
}

/// A member of the organization who is not an owner or admin.
async fn member(test: &TestPlatform, org: &TestOrganization, name: &str) -> Principal {
    let system = test.database().system();
    let (user, member) = (Uuid::now_v7(), Uuid::now_v7());
    system
        .create_user(user, &format!("{name}@acme.example"), name, None)
        .await
        .unwrap();
    system
        .add_member(member, org.id.uuid(), user, Role::Member.as_str())
        .await
        .unwrap();
    Principal::Member {
        org_id: org.id,
        member_id: MemberId::from_uuid(member),
        user_id: UserId::from_uuid(user),
        role: Role::Member,
    }
}

fn id(value: &Value) -> String {
    value["id"].as_str().unwrap().to_owned()
}

/// Each scope's read and write rule for people: every member reads the organization's Drive
/// and owners and admins change it; a project's and a team's Drive are as visible as the project
/// and team, and anyone who sees them writes them; a member's Drive is that member's alone,
/// owners included.
#[tokio::test]
async fn people_read_and_write_each_scope_as_its_rule_says() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACME").await;
    let platform = &*test.platform;
    let owner = &org.principal;
    let mia = &member(&test, &org, "mia").await;

    let written = ok(
        platform,
        owner,
        "drive.write",
        json!({ "scope": "organization", "path": "handbook.md", "text": "# Handbook" }),
    )
    .await;
    assert_eq!(written["version"], 1);
    assert_eq!(written["media_type"], "text/markdown");
    assert_eq!(written["drive"]["scope"], "organization");
    assert_eq!(written["written_by"]["member_id"], json!(owner.member_id()));
    let read = ok(
        platform,
        mia,
        "drive.read",
        json!({ "scope": "organization", "path": "handbook.md" }),
    )
    .await;
    assert_eq!(read["text"], "# Handbook");
    let (code, message) = refused(
        call(
            platform,
            mia,
            "drive.write",
            json!({ "scope": "organization", "path": "handbook.md", "text": "Mine now" }),
        )
        .await,
    );
    assert_eq!(code, ErrorCode::Forbidden, "{message}");
    assert!(message.contains("drive_read_only"), "{message}");

    let shared = ok(
        platform,
        owner,
        "project.create",
        json!({ "name": "Core", "key": "CORE" }),
    )
    .await;
    let shared_team = ok(
        platform,
        owner,
        "team.create",
        json!({ "project_id": shared["id"], "name": "Builders", "harness": "codex",
            "lead": { "name": "Bo" } }),
    )
    .await;
    let hidden = ok(
        platform,
        owner,
        "project.create",
        json!({ "name": "Vault", "key": "VAULT", "visibility": "private" }),
    )
    .await;
    let hidden_team = ok(
        platform,
        owner,
        "team.create",
        json!({ "project_id": hidden["id"], "name": "Keepers", "harness": "codex",
            "lead": { "name": "Kit" } }),
    )
    .await;

    for (scope, owner_id) in [("project", id(&shared)), ("team", id(&shared_team))] {
        let file = ok(
            platform,
            mia,
            "drive.write",
            json!({ "scope": scope, "scope_id": owner_id, "path": "notes/a.txt", "text": "a" }),
        )
        .await;
        assert_eq!(file["drive"]["scope_id"], owner_id.as_str());
        assert_eq!(file["media_type"], "text/plain");
        let listed = ok(
            platform,
            owner,
            "drive.list",
            json!({ "scope": scope, "scope_id": owner_id }),
        )
        .await;
        assert_eq!(listed["files"][0]["path"], "notes/a.txt");
    }
    for (scope, owner_id) in [("project", id(&hidden)), ("team", id(&hidden_team))] {
        ok(
            platform,
            owner,
            "drive.write",
            json!({ "scope": scope, "scope_id": owner_id, "path": "secret.md", "text": "kept" }),
        )
        .await;
        for name in ["drive.list", "drive.read", "drive.write"] {
            let (code, message) = refused(call(platform, mia, name,
                json!({ "scope": scope, "scope_id": owner_id, "path": "secret.md", "text": "x" })
                    .as_object()
                    .map(|input| {
                        let mut input = input.clone();
                        if name == "drive.list" {
                            input.remove("path");
                        }
                        if name != "drive.write" {
                            input.remove("text");
                        }
                        Value::Object(input)
                    })
                    .unwrap()).await);
            assert_eq!(
                code,
                ErrorCode::NotFound,
                "{name} on a private {scope}: {message}"
            );
        }
    }

    let own = ok(
        platform,
        mia,
        "drive.write",
        json!({ "scope": "member", "path": "todo.md", "text": "- call the bank" }),
    )
    .await;
    assert_eq!(own["drive"]["scope_id"], json!(mia.member_id()));
    let listed = ok(platform, mia, "drive.list", json!({ "scope": "member" })).await;
    assert_eq!(listed["files"].as_array().unwrap().len(), 1);
    let (code, message) = refused(
        call(
            platform,
            owner,
            "drive.read",
            json!({ "scope": "member", "scope_id": mia.member_id(), "path": "todo.md" }),
        )
        .await,
    );
    assert_eq!(
        code,
        ErrorCode::Forbidden,
        "an owner does not read a member's Drive: {message}"
    );
    let mine = ok(platform, owner, "drive.list", json!({ "scope": "member" })).await;
    assert_eq!(
        mine["files"],
        json!([]),
        "the owner's own member Drive is another Drive"
    );
    assert_eq!(
        mine["drive"]["id"],
        Value::Null,
        "nothing was written to it yet"
    );
    let audiences: Vec<(String, String)> = sqlx::query_as(
        "SELECT DISTINCT data->>'path', audience FROM change_event \
         WHERE entity_type = 'drive_file' ORDER BY 1, 2",
    )
    .fetch_all(test.database().pool())
    .await
    .unwrap();
    assert_eq!(
        audiences
            .iter()
            .map(|(path, audience)| (
                path.as_str(),
                audience.split(':').next().unwrap_or_default()
            ))
            .collect::<Vec<_>>(),
        [
            ("handbook.md", "organization"),
            ("notes/a.txt", "project"),
            ("notes/a.txt", "team"),
            ("secret.md", "project"),
            ("secret.md", "team"),
            ("todo.md", "member"),
        ],
        "a Drive is shown to whoever sees its project, its team, or no one but its member: {audiences:?}"
    );
    test.drop().await;
}

/// Paths are relative and plain, and the reserved folders are refused with what to use
/// instead.
#[tokio::test]
async fn paths_are_checked_and_the_reserved_folders_are_refused() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACME").await;
    let platform = &*test.platform;
    let owner = &org.principal;
    for path in [
        "",
        "/etc/passwd",
        "a//b",
        "../up.md",
        "a/./b",
        "a/",
        "back\\slash",
        "tab\there",
    ] {
        let (code, message) = refused(
            call(
                platform,
                owner,
                "drive.write",
                json!({ "scope": "organization", "path": path, "text": "x" }),
            )
            .await,
        );
        assert_eq!(code, ErrorCode::InvalidInput, "{path:?}: {message}");
    }
    let deep = vec!["d"; 33].join("/");
    let (code, _) = refused(
        call(
            platform,
            owner,
            "drive.write",
            json!({ "scope": "organization", "path": deep, "text": "x" }),
        )
        .await,
    );
    assert_eq!(code, ErrorCode::InvalidInput);
    for (folder, instead) in [
        ("rules", "rule_upsert"),
        ("memory", "memory_write"),
        ("skills", "skills"),
    ] {
        let (code, message) = refused(
            call(
                platform,
                owner,
                "drive.write",
                json!({ "scope": "organization", "path": format!("{folder}/x.md"), "text": "x" }),
            )
            .await,
        );
        assert_eq!(code, ErrorCode::InvalidInput, "{message}");
        assert!(
            message.starts_with("reserved_path:") && message.contains(instead),
            "{message}"
        );
    }
    for path in [
        "Rules/x.md",
        "RULES/x.md",
        "Memory/x.md",
        "skills\u{200B}/x.md",
        "\u{FF52}ules/x.md",
        "ru\u{00AD}les/x.md",
    ] {
        let (code, message) = refused(
            call(
                platform,
                owner,
                "drive.write",
                json!({ "scope": "organization", "path": path, "text": "x" }),
            )
            .await,
        );
        assert_eq!(code, ErrorCode::InvalidInput, "{path:?}: {message}");
        assert!(message.starts_with("reserved_path:"), "{path:?}: {message}");
    }
    for path in [
        "\u{200B}/x.md",
        "a/\u{FEFF}\u{200D}/x.md",
        "\u{200B}..\u{200B}/x.md",
        "rules./x.md",
        "rules /x.md",
        ".. /x.md",
        "notes/plan.md.",
        "notes/plan.md\u{00A0}",
        "a/ \u{3000}/x.md",
    ] {
        let (code, message) = refused(
            call(
                platform,
                owner,
                "drive.write",
                json!({ "scope": "organization", "path": path, "text": "x" }),
            )
            .await,
        );
        assert_eq!(code, ErrorCode::InvalidInput, "{path:?}: {message}");
    }
    ok(
        platform,
        owner,
        "drive.write",
        json!({ "scope": "organization", "path": "Notes/plan.md", "text": "x" }),
    )
    .await;
    ok(
        platform,
        owner,
        "drive.write",
        json!({ "scope": "organization", "path": "Notes/other.md", "text": "x" }),
    )
    .await;
    for (path, taken) in [
        ("notes/b.md", "Notes"),
        ("Notes\u{200B}/b.md", "Notes"),
        ("\u{FF2E}otes/b.md", "Notes"),
        ("Notes/PLAN.md", "Notes/plan.md"),
        ("Notes/pla\u{2060}n.md", "Notes/plan.md"),
    ] {
        let (code, message) = refused(
            call(
                platform,
                owner,
                "drive.write",
                json!({ "scope": "organization", "path": path, "text": "x" }),
            )
            .await,
        );
        assert_eq!(code, ErrorCode::InvalidInput, "{path:?}: {message}");
        assert!(
            message.starts_with("lookalike_path:") && message.contains(taken),
            "{path:?}: {message}"
        );
    }
    for (path, existing) in [
        ("Notes", "Notes/plan.md"),
        ("Notes/plan.md/more.md", "Notes/plan.md"),
    ] {
        let (code, message) = refused(
            call(
                platform,
                owner,
                "drive.write",
                json!({ "scope": "organization", "path": path, "text": "x" }),
            )
            .await,
        );
        assert_eq!(code, ErrorCode::InvalidInput, "{path:?}: {message}");
        assert!(
            message.starts_with("path_conflict:") && message.contains(existing),
            "{path:?}: {message}"
        );
    }
    ok(
        platform,
        owner,
        "drive.write",
        json!({ "scope": "organization", "path": "draft", "text": "x" }),
    )
    .await;
    ok(
        platform,
        owner,
        "drive.delete",
        json!({ "scope": "organization", "path": "draft" }),
    )
    .await;
    ok(
        platform,
        owner,
        "drive.write",
        json!({ "scope": "organization", "path": "draft/one.md", "text": "x" }),
    )
    .await;
    let (code, message) = refused(
        call(
            platform,
            owner,
            "drive.restore",
            json!({ "scope": "organization", "path": "draft", "version": 1 }),
        )
        .await,
    );
    assert_eq!(code, ErrorCode::InvalidInput, "{message}");
    assert!(
        message.starts_with("path_conflict:"),
        "a deleted file comes back only where no folder took its place: {message}"
    );
    for (deleted, taken, code_prefix) in [
        ("x/notes", "x/notes/a.md", "path_conflict:"),
        ("y/a.md", "y/A.md", "lookalike_path:"),
    ] {
        for (name, path) in [
            ("drive.write", deleted),
            ("drive.delete", deleted),
            ("drive.write", taken),
        ] {
            ok(
                platform,
                owner,
                name,
                json!({ "scope": "organization", "path": path, "text": "x" })
                    .as_object()
                    .map(|input| {
                        let mut input = input.clone();
                        if name == "drive.delete" {
                            input.remove("text");
                        }
                        Value::Object(input)
                    })
                    .unwrap(),
            )
            .await;
        }
        let (code, message) = refused(
            call(
                platform,
                owner,
                "drive.write",
                json!({ "scope": "organization", "path": deleted, "text": "back" }),
            )
            .await,
        );
        assert_eq!(code, ErrorCode::InvalidInput, "{deleted}: {message}");
        assert!(
            message.starts_with(code_prefix) && message.contains(taken),
            "a write brings a deleted file back only where nothing took its place: {message}"
        );
    }
    let (code, _) = refused(call(platform, owner, "drive.write",
        json!({ "scope": "organization", "path": "both.md", "text": "x", "content_base64": "eA==" })).await);
    assert_eq!(code, ErrorCode::InvalidInput);
    let (code, _) = refused(
        call(
            platform,
            owner,
            "drive.write",
            json!({ "scope": "organization", "path": "empty.md", "text": "" }),
        )
        .await,
    );
    assert_eq!(code, ErrorCode::InvalidInput);
    let page = ok(
        platform,
        owner,
        "drive.write",
        json!({ "scope": "organization", "path": "page.html", "text": "<script>1</script>",
            "media_type": "text/html" }),
    )
    .await;
    assert_eq!(page["media_type"], "application/octet-stream");
    for media_type in [
        "text/plain,text/html",
        "text/plain; charset=utf-8, text/html",
    ] {
        let (code, message) = refused(
            call(
                platform,
                owner,
                "drive.write",
                json!({ "scope": "organization", "path": "list.txt", "text": "x",
                    "media_type": media_type }),
            )
            .await,
        );
        assert_eq!(code, ErrorCode::InvalidInput, "{media_type}: {message}");
    }
    for path in [
        "report\u{202E}lmth.txt",
        "a/\u{2066}b.md",
        "\u{200F}x.md",
        "notes\u{061C}/x.md",
    ] {
        let (code, message) = refused(
            call(
                platform,
                owner,
                "drive.write",
                json!({ "scope": "organization", "path": path, "text": "x" }),
            )
            .await,
        );
        assert_eq!(code, ErrorCode::InvalidInput, "{path:?}: {message}");
        assert!(message.contains("bidirectional"), "{path:?}: {message}");
    }
    test.drop().await;
}

/// Every write is a version and the later one is current; expected_version refuses a stale
/// write; a deleted file keeps its history and comes back with a restore.
#[tokio::test]
async fn versions_history_conflicts_delete_and_restore() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACME").await;
    let platform = &*test.platform;
    let owner = &org.principal;
    let file = |extra: Value| {
        let mut input = json!({ "scope": "organization", "path": "plan.md" });
        input
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        input
    };
    ok(
        platform,
        owner,
        "drive.write",
        file(json!({ "text": "one", "expected_version": 0 })),
    )
    .await;
    ok(
        platform,
        owner,
        "drive.write",
        file(json!({ "text": "two" })),
    )
    .await;
    let (code, message) = refused(
        call(
            platform,
            owner,
            "drive.write",
            file(json!({ "text": "stale", "expected_version": 1 })),
        )
        .await,
    );
    assert_eq!(code, ErrorCode::Conflict, "{message}");
    assert!(
        message.starts_with("drive_conflict: plan.md is at version 2"),
        "{message}"
    );
    let (code, message) = refused(
        call(
            platform,
            owner,
            "drive.write",
            file(json!({ "text": "new?", "expected_version": 0 })),
        )
        .await,
    );
    assert_eq!(code, ErrorCode::Conflict, "{message}");
    let third = ok(
        platform,
        owner,
        "drive.write",
        file(json!({ "text": "three", "expected_version": 2 })),
    )
    .await;
    assert_eq!(third["version"], 3);
    let (code, message) = refused(call(platform, owner, "drive.write",
        json!({ "scope": "organization", "path": "absent.md", "text": "x", "expected_version": 4 })).await);
    assert_eq!(code, ErrorCode::Conflict, "{message}");

    let history = ok(
        platform,
        owner,
        "drive.history",
        file(json!({ "limit": 2 })),
    )
    .await;
    let versions: Vec<i64> = history["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["version"].as_i64().unwrap())
        .collect();
    assert_eq!(versions, [3, 2]);
    assert_eq!(history["next_before_version"], 2);
    let older = ok(
        platform,
        owner,
        "drive.history",
        file(json!({ "before_version": 2 })),
    )
    .await;
    assert_eq!(older["versions"][0]["version"], 1);
    assert_eq!(older["next_before_version"], Value::Null);
    let first = ok(platform, owner, "drive.read", file(json!({ "version": 1 }))).await;
    assert_eq!(first["text"], "one");
    assert_eq!(
        first["file"]["version"], 3,
        "the file is described by its current version"
    );

    let deleted = ok(platform, owner, "drive.delete", file(json!({}))).await;
    assert!(deleted["deleted_at"].is_string());
    assert_eq!(deleted["deleted_by"]["member_id"], json!(owner.member_id()));
    assert_eq!(deleted["deleted_by"]["run_id"], Value::Null);
    let again = ok(platform, owner, "drive.delete", file(json!({}))).await;
    assert_eq!(again["deleted_at"], deleted["deleted_at"]);
    let listed = ok(
        platform,
        owner,
        "drive.list",
        json!({ "scope": "organization" }),
    )
    .await;
    assert_eq!(listed["files"], json!([]));
    let listed = ok(
        platform,
        owner,
        "drive.list",
        json!({ "scope": "organization", "include_deleted": true }),
    )
    .await;
    assert_eq!(listed["files"][0]["path"], "plan.md");
    let (code, _) = refused(call(platform, owner, "drive.read", file(json!({}))).await);
    assert_eq!(code, ErrorCode::NotFound);
    let history = ok(platform, owner, "drive.history", file(json!({}))).await;
    assert_eq!(history["versions"].as_array().unwrap().len(), 3);

    let restored = ok(
        platform,
        owner,
        "drive.restore",
        file(json!({ "version": 1 })),
    )
    .await;
    assert_eq!(restored["version"], 4);
    assert_eq!(restored["deleted_at"], Value::Null);
    assert_eq!(restored["deleted_by"], Value::Null);
    assert_eq!(restored["replaced_version"], Value::Null);
    let current = ok(platform, owner, "drive.read", file(json!({}))).await;
    assert_eq!(current["text"], "one");
    assert_eq!(current["version"]["restored_from_version"], 1);
    assert_eq!(current["version"]["replaced_version"], Value::Null);
    assert_eq!(current["version"]["started_from_version"], Value::Null);
    assert_eq!(current["version"]["sha256"], first["version"]["sha256"]);
    let (code, _) = refused(
        call(
            platform,
            owner,
            "drive.restore",
            file(json!({ "version": 9 })),
        )
        .await,
    );
    assert_eq!(code, ErrorCode::NotFound);

    let bytes = [0_u8, 159, 146, 150];
    ok(
        platform,
        owner,
        "drive.write",
        json!({ "scope": "organization", "path": "blob.bin",
        "content_base64": STANDARD.encode(bytes) }),
    )
    .await;
    let binary = ok(
        platform,
        owner,
        "drive.read",
        json!({ "scope": "organization", "path": "blob.bin" }),
    )
    .await;
    assert_eq!(binary["text"], Value::Null);
    assert_eq!(binary["content_base64"], STANDARD.encode(bytes));
    assert_eq!(binary["file"]["media_type"], "application/octet-stream");
    test.drop().await;
}

/// The quota counts the content the organization's Drives keep, each content once: new content
/// past it is refused with the numbers, while a restore or a write of content already kept adds
/// nothing, so a file deleted on a full Drive comes back.
#[tokio::test]
async fn the_quota_counts_content_once_and_a_restore_on_a_full_drive_succeeds() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACME").await;
    let scratch = tempfile::tempdir().unwrap();
    let platform = Platform::new(
        test.database().clone(),
        Registry::standard(),
        Keyring::new(master_key()),
    )
    .with_blob_store(BlobStore::local(scratch.path()).unwrap())
    .with_drive_quota(Some(1));
    let owner = &org.principal;
    let big = |byte: &str| byte.repeat(600 * 1024);
    ok(
        &platform,
        owner,
        "drive.write",
        json!({ "scope": "organization", "path": "a.txt", "text": big("a") }),
    )
    .await;
    let usage = ok(&platform, owner, "drive.usage", json!({})).await;
    assert_eq!(
        usage,
        json!({ "drive": null, "used_bytes": 600 * 1024, "quota_bytes": 1024 * 1024 })
    );
    let (code, message) = refused(
        call(
            &platform,
            owner,
            "drive.write",
            json!({ "scope": "organization", "path": "a.txt", "text": big("b") }),
        )
        .await,
    );
    assert_eq!(code, ErrorCode::Conflict, "{message}");
    assert_eq!(
        message,
        "drive_full: the organization's Drives hold 0.6 of their 1 MiB of stored content, and \
         this file adds 0.6 MiB; ask the operator to raise GREMLET_DRIVE_QUOTA_MIB"
    );
    ok(
        &platform,
        owner,
        "drive.write",
        json!({ "scope": "organization", "path": "copy.txt", "text": big("a") }),
    )
    .await;
    ok(
        &platform,
        owner,
        "drive.delete",
        json!({ "scope": "organization", "path": "a.txt" }),
    )
    .await;
    let restored = ok(
        &platform,
        owner,
        "drive.restore",
        json!({ "scope": "organization", "path": "a.txt", "version": 1 }),
    )
    .await;
    assert_eq!(
        restored["version"], 2,
        "a restore of kept content fits a full Drive"
    );
    let usage = ok(&platform, owner, "drive.usage", json!({})).await;
    assert_eq!(usage["used_bytes"], 600 * 1024, "content is counted once");
    let unlimited = ok(&test.platform, owner, "drive.usage", json!({})).await;
    assert_eq!(unlimited["quota_bytes"], Value::Null);

    let diary = "s".repeat(100 * 1024);
    ok(
        &platform,
        owner,
        "drive.write",
        json!({ "scope": "member", "path": "diary.md", "text": diary }),
    )
    .await;
    let mia = &member(&test, &org, "mia").await;
    let (code, message) = refused(call(&platform, mia, "drive.usage", json!({})).await);
    assert_eq!(
        code,
        ErrorCode::Forbidden,
        "only owners and admins read the total: {message}"
    );
    let shared = ok(
        &platform,
        mia,
        "drive.usage",
        json!({ "scope": "organization" }),
    )
    .await;
    assert_eq!(shared["used_bytes"], 600 * 1024);
    let (code, _) = refused(
        call(
            &platform,
            mia,
            "drive.usage",
            json!({ "scope": "member", "scope_id": owner.member_id() }),
        )
        .await,
    );
    assert_eq!(code, ErrorCode::Forbidden, "another member's figure");
    ok(
        &platform,
        mia,
        "drive.write",
        json!({ "scope": "member", "path": "guess.md", "text": diary }),
    )
    .await;
    let mine = ok(&platform, mia, "drive.usage", json!({ "scope": "member" })).await;
    assert_eq!(
        mine["used_bytes"],
        100 * 1024,
        "a right guess of another Drive's content adds its full size"
    );
    assert_eq!(mine["drive"]["scope_id"], json!(mia.member_id()));
    let total = ok(&platform, owner, "drive.usage", json!({})).await;
    assert_eq!(
        total["used_bytes"],
        800 * 1024,
        "content is counted once per Drive"
    );
    let (code, message) = refused(
        call(
            &platform,
            mia,
            "drive.write",
            json!({ "scope": "member", "path": "copy.txt", "text": big("a") }),
        )
        .await,
    );
    assert_eq!(code, ErrorCode::Conflict, "{message}");
    assert_eq!(
        message,
        "drive_full: the organization's Drives have no room for this file's 0.6 MiB within \
         their 1 MiB; ask an owner or admin, who can have the operator raise \
         GREMLET_DRIVE_QUOTA_MIB",
        "content another Drive holds counts in full, and a member is not told the total"
    );
    test.drop().await;
}

struct World {
    test: TestPlatform,
    org: TestOrganization,
    worker: WorkerCredential,
    project: String,
    management: String,
    development: String,
    issue: IssueId,
    run: RunId,
}

/// A project with two teams, and a run of the first on an issue.
async fn world() -> Option<World> {
    world_where(false).await
}

/// As world, and when handed_on, the issue is made by the member mia, who hands it to the
/// owner, so the run is the owner's.
async fn world_where(handed_on: bool) -> Option<World> {
    let test = TestPlatform::new().await?;
    let org = test.organization("acme", "ACME").await;
    let worker = test.online_worker(&org).await;
    let platform = &*test.platform;
    let owner = &org.principal;
    let project = ok(
        platform,
        owner,
        "project.create",
        json!({ "name": "Core", "key": "CORE" }),
    )
    .await;
    ok(
        platform,
        owner,
        "organization_key.set",
        json!({ "harness": "codex", "api_key": "sk-test-not-a-real-key" }),
    )
    .await;
    let management = ok(
        platform,
        owner,
        "team.create",
        json!({ "project_id": project["id"], "name": "Management", "harness": "codex",
            "lead": { "name": "Pip" } }),
    )
    .await;
    ok(
        platform,
        owner,
        "agent.add",
        json!({ "team_id": management["id"], "name": "Scout", "handle": "g-scout" }),
    )
    .await;
    let development = ok(
        platform,
        owner,
        "team.create",
        json!({ "project_id": project["id"], "name": "Development", "harness": "codex",
            "lead": { "name": "Dot" } }),
    )
    .await;
    let creator = if handed_on {
        member(&test, &org, "mia").await
    } else {
        owner.clone()
    };
    let issue = ok(
        platform,
        &creator,
        "issue.create",
        json!({ "title": "Write the plan", "project_id": project["id"],
            "assignee_team_id": management["id"] }),
    )
    .await;
    if handed_on {
        ok(
            platform,
            &creator,
            "issue.update",
            json!({ "issue": issue["id"], "responsible_member_id": owner.member_id() }),
        )
        .await;
    }
    platform
        .orchestrate(org.id, &OneWorker(worker.worker_id), platform.runs())
        .await
        .unwrap();
    let runs = ok(platform, owner, "run.list", json!({ "issue": issue["id"] })).await;
    Some(World {
        project: id(&project),
        management: id(&management),
        development: id(&development),
        issue: id(&issue).parse().unwrap(),
        run: id(&runs["items"][0]).parse().unwrap(),
        test,
        org,
        worker,
    })
}

impl World {
    async fn tool(
        &self,
        agent: &str,
        call_id: &str,
        tool: &str,
        arguments: Value,
    ) -> gremlet_core::Result<Value> {
        self.test
            .platform
            .route_tool_call(&ToolCallRequest {
                org_id: self.org.id,
                issue_id: self.issue,
                run_id: self.run,
                attempt: 1,
                responsible_member_id: self.org.principal.member_id(),
                call_id: call_id.to_owned(),
                agent: agent.to_owned(),
                tool: tool.to_owned(),
                arguments,
            })
            .await
    }
}

/// Each scope's read and write rule for a team: it reads the organization's Drive, its
/// project's and its own and no member's, its lead writes its own team's Drive and its
/// project's, a subagent reads, restoring is a person's, and another organization's Drives
/// are out of reach.
#[tokio::test]
async fn a_team_reads_its_runs_three_drives_and_its_lead_writes_its_own_and_its_projects() {
    let Some(w) = world().await else {
        return;
    };
    let platform = &*w.test.platform;
    let owner = &w.org.principal;
    ok(
        platform,
        owner,
        "drive.write",
        json!({ "scope": "organization", "path": "handbook.md", "text": "Be kind." }),
    )
    .await;
    ok(
        platform,
        owner,
        "drive.write",
        json!({ "scope": "member", "path": "prefs.md", "text": "Short answers." }),
    )
    .await;
    ok(
        platform,
        owner,
        "drive.write",
        json!({ "scope": "team", "scope_id": w.development, "path": "theirs.md", "text": "x" }),
    )
    .await;

    let ours = w
        .tool(
            "lead",
            "d-1",
            "drive_write",
            json!({ "scope": "team", "path": "plan.md", "text": "Step one." }),
        )
        .await
        .unwrap();
    assert_eq!(ours["drive"]["scope_id"], w.management.as_str());
    assert_eq!(ours["written_by"]["team_id"], w.management.as_str());
    assert_eq!(ours["written_by"]["agent"], "lead");
    assert_eq!(ours["written_by"]["run_id"], json!(w.run));
    assert_eq!(ours["written_by"]["member_id"], json!(owner.member_id()));
    let project = w
        .tool(
            "lead",
            "d-2",
            "drive_write",
            json!({ "scope": "project", "path": "decisions.md", "text": "Use Postgres." }),
        )
        .await
        .unwrap();
    assert_eq!(project["drive"]["scope_id"], w.project.as_str());
    let (code, message) = refused(
        w.tool(
            "lead",
            "d-3",
            "drive_write",
            json!({ "scope": "team", "path": "plan.md", "text": "Stale.", "expected_version": 0 }),
        )
        .await,
    );
    assert_eq!(code, ErrorCode::Conflict, "{message}");
    for scope in ["organization"] {
        let (code, message) = refused(
            w.tool(
                "lead",
                &format!("d-{scope}"),
                "drive_write",
                json!({ "scope": scope, "path": "x.md", "text": "x" }),
            )
            .await,
        );
        assert_eq!(code, ErrorCode::Forbidden, "{scope}: {message}");
        assert!(message.contains("drive_read_only"), "{message}");
    }

    let handbook = w
        .tool(
            "lead",
            "r-1",
            "drive_read",
            json!({ "scope": "organization", "path": "handbook.md" }),
        )
        .await
        .unwrap();
    assert_eq!(handbook["text"], "Be kind.");
    assert_eq!(handbook["file"]["provenance"], "member");
    assert_eq!(handbook["version"]["provenance"], "member");
    for (call_id, tool, arguments) in [
        (
            "r-2",
            "drive_read",
            json!({ "scope": "member", "path": "prefs.md" }),
        ),
        ("r-2b", "drive_list", json!({ "scope": "member" })),
        (
            "r-2c",
            "drive_write",
            json!({ "scope": "member", "path": "x.md", "text": "x" }),
        ),
    ] {
        let (code, message) = refused(w.tool("lead", call_id, tool, arguments).await);
        assert_eq!(
            code,
            ErrorCode::Forbidden,
            "a team reads no member's Drive: {tool}: {message}"
        );
    }
    let (code, message) = refused(
        w.tool(
            "lead",
            "r-3",
            "drive_list",
            json!({ "scope": "team", "scope_id": w.development }),
        )
        .await,
    );
    assert_eq!(
        code,
        ErrorCode::Forbidden,
        "another team's Drive: {message}"
    );
    let history = w
        .tool(
            "lead",
            "r-4",
            "drive_history",
            json!({ "scope": "team", "path": "plan.md" }),
        )
        .await
        .unwrap();
    assert_eq!(history["versions"][0]["written_by"]["agent"], "lead");
    let gone = w
        .tool(
            "lead",
            "d-4",
            "drive_delete",
            json!({ "scope": "team", "path": "plan.md" }),
        )
        .await
        .unwrap();
    assert_eq!(gone["deleted_by"]["run_id"], json!(w.run));
    assert_eq!(gone["deleted_by"]["agent"], "lead");

    let listed = w
        .tool(
            "g-scout",
            "s-1",
            "drive_list",
            json!({ "scope": "project" }),
        )
        .await
        .unwrap();
    assert_eq!(listed["files"][0]["path"], "decisions.md");
    let (code, message) = refused(
        w.tool(
            "g-scout",
            "s-2",
            "drive_write",
            json!({ "scope": "team", "path": "notes.md", "text": "x" }),
        )
        .await,
    );
    assert_eq!(code, ErrorCode::Forbidden, "a subagent reads: {message}");
    let (code, message) = refused(
        w.tool(
            "lead",
            "s-3",
            "drive_restore",
            json!({ "scope": "team", "path": "plan.md", "version": 1 }),
        )
        .await,
    );
    assert_eq!(
        code,
        ErrorCode::NotFound,
        "restoring is a person's: {message}"
    );
    let restored = ok(
        platform,
        owner,
        "drive.restore",
        json!({ "scope": "team", "scope_id": w.management, "path": "plan.md", "version": 1 }),
    )
    .await;
    assert_eq!(restored["written_by"]["team_id"], Value::Null);
    assert_eq!(
        restored["provenance"], "other_team",
        "a person reads a team's text as another's"
    );
    let plan = w
        .tool(
            "lead",
            "r-6",
            "drive_read",
            json!({ "scope": "team", "path": "plan.md" }),
        )
        .await
        .unwrap();
    assert_eq!(plan["text"], "Step one.");
    assert_eq!(
        plan["version"]["provenance"], "own_team",
        "a restore keeps the provenance of the version it copied"
    );
    assert_eq!(plan["file"]["provenance"], "own_team");
    let history = w
        .tool(
            "lead",
            "r-7",
            "drive_history",
            json!({ "scope": "team", "path": "plan.md" }),
        )
        .await
        .unwrap();
    assert_eq!(history["versions"][0]["provenance"], "own_team");

    ok(
        platform,
        owner,
        "drive.write",
        json!({ "scope": "team", "scope_id": w.management, "path": "big.txt",
            "text": "x".repeat(1024 * 1024 + 1) }),
    )
    .await;
    let (code, message) = refused(
        w.tool(
            "lead",
            "r-5",
            "drive_read",
            json!({ "scope": "team", "path": "big.txt" }),
        )
        .await,
    );
    assert_eq!(code, ErrorCode::InvalidInput, "{message}");
    assert!(
        message.starts_with("file_too_large: big.txt is 1.1 MiB"),
        "{message}"
    );

    let before = ok(platform, owner, "drive.usage", json!({})).await;
    let bravo = w.test.organization("bravo", "BRAVO").await;
    let theirs = &bravo.principal;
    let their_project = ok(
        platform,
        theirs,
        "project.create",
        json!({ "name": "Core", "key": "CORE" }),
    )
    .await;
    let their_team = ok(
        platform,
        theirs,
        "team.create",
        json!({ "project_id": their_project["id"], "name": "Ops", "harness": "codex",
            "lead": { "name": "Oz" } }),
    )
    .await;
    for (scope, scope_id) in [
        ("organization", None),
        ("project", Some(id(&their_project))),
        ("team", Some(id(&their_team))),
        ("member", None),
    ] {
        let mut input = json!({ "scope": scope, "path": "bravo.md", "text": "b".repeat(5000) });
        if let Some(scope_id) = &scope_id {
            input["scope_id"] = json!(scope_id);
        }
        ok(platform, theirs, "drive.write", input).await;
    }
    for (scope, scope_id) in [
        ("project", id(&their_project)),
        ("team", id(&their_team)),
        ("member", theirs.member_id().to_string()),
    ] {
        for tool in ["drive_list", "drive_read", "drive_write", "drive_history"] {
            let (code, message) = refused(
                w.tool(
                    "lead",
                    &format!("x-{scope}-{tool}"),
                    tool,
                    json!({ "scope": scope, "scope_id": scope_id, "path": "bravo.md",
                        "text": "x" }),
                )
                .await,
            );
            assert!(
                matches!(code, ErrorCode::Forbidden | ErrorCode::InvalidInput),
                "{tool} on bravo's {scope}: {code:?} {message}"
            );
            assert!(!message.contains("bbbb"), "{message}");
        }
    }
    let listed = w
        .tool(
            "lead",
            "x-org",
            "drive_list",
            json!({ "scope": "organization" }),
        )
        .await
        .unwrap();
    assert!(
        listed["files"]
            .as_array()
            .unwrap()
            .iter()
            .all(|file| file["path"] != "bravo.md"),
        "{listed}"
    );
    let after = ok(platform, owner, "drive.usage", json!({})).await;
    assert_eq!(
        after["used_bytes"], before["used_bytes"],
        "another organization's writes leave the usage alone"
    );
    w.test.drop().await;
}

/// A member makes an issue for a team and hands it to the owner, so the team runs for the
/// owner: the team still reads no member's Drive, and the owner's private files stay theirs.
#[tokio::test]
async fn a_team_reads_no_member_drive_when_an_issue_is_handed_to_that_member() {
    let Some(w) = world_where(true).await else {
        return;
    };
    let platform = &*w.test.platform;
    let owner = &w.org.principal;
    ok(
        platform,
        owner,
        "drive.write",
        json!({ "scope": "member", "path": "diary.md", "text": "Private." }),
    )
    .await;
    for (call_id, tool, arguments) in [
        (
            "m-1",
            "drive_read",
            json!({ "scope": "member", "path": "diary.md" }),
        ),
        ("m-2", "drive_list", json!({ "scope": "member" })),
        (
            "m-3",
            "drive_history",
            json!({ "scope": "member", "path": "diary.md" }),
        ),
        (
            "m-4",
            "drive_read",
            json!({ "scope": "member", "scope_id": owner.member_id(), "path": "diary.md" }),
        ),
    ] {
        let (code, message) = refused(w.tool("lead", call_id, tool, arguments).await);
        assert_eq!(code, ErrorCode::Forbidden, "{tool}: {message}");
        assert!(!message.contains("Private."), "{message}");
    }
    w.test.drop().await;
}

impl World {
    /// The content uploaded by the run's worker, as the worker does before its write-back.
    async fn upload(&self, platform: &Platform, bytes: &[u8]) -> BlobHash {
        let hash = BlobHash::digest(bytes);
        platform
            .accept_drive_content(&self.worker, self.run, 1, hash, bytes.to_vec().into())
            .await
            .unwrap();
        hash
    }

    fn report(&self, changes: Vec<ReportedDriveChange>) -> ReportedDriveChanges {
        ReportedDriveChanges {
            run_id: self.run,
            attempt: 1,
            abandoned: None,
            changes,
        }
    }

    async fn history(&self, scope: &str, scope_id: &str, path: &str) -> Value {
        ok(
            &self.test.platform,
            &self.org.principal,
            "drive.history",
            json!({ "scope": scope, "scope_id": scope_id, "path": path }),
        )
        .await
    }
}

fn written(
    scope: &str,
    path: &str,
    base_version: u32,
    hash: BlobHash,
    size: usize,
) -> ReportedDriveChange {
    ReportedDriveChange {
        scope: scope.to_owned(),
        path: path.to_owned(),
        base_version,
        sha256: Some(hash),
        size: size as u64,
        deleted: false,
        link: false,
    }
}

fn linked(scope: &str, path: &str) -> ReportedDriveChange {
    ReportedDriveChange {
        link: true,
        ..deleted(scope, path, 0)
    }
}

fn deleted(scope: &str, path: &str, base_version: u32) -> ReportedDriveChange {
    ReportedDriveChange {
        scope: scope.to_owned(),
        path: path.to_owned(),
        base_version,
        sha256: None,
        size: 0,
        deleted: true,
        link: false,
    }
}

fn outcome(outcomes: &[DriveOutcome], path: &str) -> DriveOutcome {
    outcomes
        .iter()
        .find(|o| o.path == path)
        .unwrap_or_else(|| panic!("an outcome for {path}: {outcomes:?}"))
        .clone()
}

/// Appendix A, the write-back (D3): the assignment carries the organization's, the project's,
/// and the team's Drives without the reserved folders, and no member Drive on a shared worker.
/// At the run's end each change becomes a version by the run's team; a file a person changed
/// meanwhile still gets the run's version, which names the one it replaced; writes into the
/// organization's Drive or a reserved folder, a deletion of a file that changed, and content the
/// worker never uploaded are refused; and the run's transcript says all of it.
#[tokio::test]
async fn a_run_s_drive_changes_are_written_back_as_versions_by_the_run() {
    let Some(w) = world().await else {
        return;
    };
    let platform = &*w.test.platform;
    let owner = &w.org.principal;
    let team = |path: &str, text: &str| json!({ "scope": "team", "scope_id": w.management, "path": path, "text": text });
    let project = |path: &str, text: &str| json!({ "scope": "project", "scope_id": w.project, "path": path, "text": text });
    for input in [
        team("plan.md", "Step one."),
        project("old.md", "Old."),
        project("kept.md", "Kept."),
    ] {
        ok(platform, owner, "drive.write", input).await;
    }
    ok(
        platform,
        owner,
        "drive.write",
        json!({ "scope": "member", "path": "prefs.md", "text": "Short." }),
    )
    .await;

    let assign = platform
        .runs()
        .outbox(&w.worker)
        .await
        .unwrap()
        .into_iter()
        .find_map(|outgoing| match outgoing.command {
            Command::Assign(assign) => Some(*assign),
            _ => None,
        })
        .unwrap();
    let scopes: Vec<(&str, bool)> = assign
        .drives
        .iter()
        .map(|d| (d.scope.as_str(), d.writable))
        .collect();
    assert_eq!(
        scopes,
        [("organization", false), ("project", true), ("team", true)],
        "an assignment never carries a member's Drive"
    );

    ok(
        platform,
        owner,
        "drive.write",
        team("plan.md", "A person's step two."),
    )
    .await;
    ok(
        platform,
        owner,
        "drive.write",
        project("kept.md", "Kept, edited."),
    )
    .await;

    let ours = w.upload(platform, b"The run's plan.").await;
    let fresh = w.upload(platform, b"New notes.").await;
    let outcomes = platform
        .accept_drive_changes(
            &w.worker,
            w.report(vec![
                written("team", "plan.md", 1, ours, 15),
                written("team", "notes/new.md", 0, fresh, 10),
                written("organization", "handbook.md", 0, fresh, 10),
                written("team", "rules/deploy.md", 0, fresh, 10),
                written("team", "PLAN.md", 0, fresh, 10),
                written("team", "plan.md/inside.md", 0, fresh, 10),
                written("team", "nul.txt", 0, fresh, 10),
                linked("team", "sub"),
                written(
                    "team",
                    "stolen.md",
                    0,
                    BlobHash::digest(b"never uploaded"),
                    14,
                ),
                deleted("project", "old.md", 1),
                deleted("project", "kept.md", 1),
            ]),
        )
        .await
        .unwrap();

    let plan = outcome(&outcomes, "plan.md");
    assert_eq!(
        (plan.version, plan.replaced_version),
        (Some(3), Some(2)),
        "{plan:?}"
    );
    assert_eq!(outcome(&outcomes, "notes/new.md").version, Some(1));
    assert!(outcome(&outcomes, "old.md").deleted);
    for (path, code) in [
        ("handbook.md", "drive_read_only"),
        ("rules/deploy.md", "reserved_path"),
        ("PLAN.md", "lookalike_path"),
        ("plan.md/inside.md", "path_conflict"),
        ("nul.txt", "unportable_path"),
        ("sub", "link"),
        ("stolen.md", "content_missing"),
        ("kept.md", "changed_since_prepare"),
    ] {
        let refused = outcome(&outcomes, path).refused.unwrap_or_default();
        assert!(refused.starts_with(code), "{path}: {refused}");
    }

    let history = w.history("team", &w.management, "plan.md").await;
    let version = &history["versions"][0];
    assert_eq!(version["version"], 3);
    assert_eq!(version["replaced_version"], 2);
    assert_eq!(version["written_by"]["team_id"], w.management.as_str());
    assert_eq!(version["written_by"]["agent"], "lead", "the lead's handle");
    assert_eq!(version["written_by"]["run_id"], json!(w.run));
    assert_eq!(version["written_by"]["member_id"], json!(owner.member_id()));
    let new = w.history("team", &w.management, "notes/new.md").await;
    assert_eq!(new["file"]["media_type"], "text/markdown");
    let kept = ok(
        platform,
        owner,
        "drive.read",
        json!({ "scope": "project", "scope_id": w.project, "path": "kept.md" }),
    )
    .await;
    assert_eq!(
        kept["text"], "Kept, edited.",
        "a changed file is not deleted"
    );

    let transcript = ok(
        platform,
        owner,
        "issue.transcript",
        json!({ "issue": w.issue.to_string(), "limit": 100 }),
    )
    .await;
    let synced = transcript["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "drive.synced")
        .unwrap()
        .clone();
    let payload = &synced["payload"];
    assert!(
        payload["written"].as_array().unwrap().contains(
            &json!({ "scope": "team", "path": "plan.md", "version": 3, "replaced_version": 2 })
        ),
        "{payload}"
    );
    assert_eq!(
        payload["deleted"],
        json!([{ "scope": "project", "path": "old.md" }])
    );
    assert_eq!(payload["refused"].as_array().unwrap().len(), 8, "{payload}");
    assert!(
        payload["text"]
            .as_str()
            .unwrap()
            .contains("version 3 replaced version 2"),
        "{payload}"
    );

    let again = platform
        .accept_drive_changes(
            &w.worker,
            w.report(vec![written("team", "plan.md", 1, ours, 15)]),
        )
        .await
        .unwrap_err();
    assert_eq!(
        again.code,
        ErrorCode::Conflict,
        "one write-back per attempt: {again}"
    );
    w.test.drop().await;
}

/// The write-back counts each written file against the run's write limits, like drive_write.
#[tokio::test]
async fn a_write_back_counts_against_the_run_s_write_limits() {
    let Some(w) = world().await else {
        return;
    };
    let limited = Platform::new(
        w.test.database().clone(),
        Registry::standard(),
        Keyring::new(master_key()),
    )
    .with_write_limits(WriteLimits {
        writes_per_run: 2,
        ..WriteLimits::default()
    });
    let hashes = [
        w.upload(&w.test.platform, b"one").await,
        w.upload(&w.test.platform, b"two").await,
        w.upload(&w.test.platform, b"six").await,
    ];
    let outcomes = limited
        .accept_drive_changes(
            &w.worker,
            w.report(vec![
                written("team", "1.md", 0, hashes[0], 3),
                written("team", "2.md", 0, hashes[1], 3),
                written("team", "3.md", 0, hashes[2], 3),
            ]),
        )
        .await
        .unwrap();
    assert_eq!(outcome(&outcomes, "2.md").version, Some(1));
    let refused = outcome(&outcomes, "3.md").refused.unwrap_or_default();
    assert!(refused.contains("2 writing calls"), "{refused}");
    w.test.drop().await;
}

/// Section 8.8: the write-back takes exactly the content its attempt uploaded, whatever the
/// content store held before. The team restores its own earlier version through the workspace,
/// another team's exact text is taken on the same terms as a one-character edit of it and keeps
/// that team as its source, and content in the store that this attempt did not upload is
/// refused.
#[tokio::test]
async fn a_write_back_takes_the_content_its_attempt_uploaded_and_keeps_another_team_s_source() {
    let Some(w) = world().await else {
        return;
    };
    let platform = &*w.test.platform;
    let owner = &w.org.principal;
    for text in ["Version one.", "Version two."] {
        ok(
            platform,
            owner,
            "drive.write",
            json!({ "scope": "team", "scope_id": w.management, "path": "plan.md", "text": text }),
        )
        .await;
    }
    ok(
        platform,
        owner,
        "drive.write",
        json!({ "scope": "project", "scope_id": w.project, "path": "shared.md",
            "text": "From development." }),
    )
    .await;
    let development = w
        .development
        .parse::<gremlet_core::id::TeamId>()
        .unwrap()
        .uuid();
    sqlx::query(
        "UPDATE drive_file_version v SET content_team_id = $1 FROM drive_file f \
         WHERE f.id = v.file_id AND f.path = 'shared.md'",
    )
    .bind(development)
    .execute(w.test.database().pool())
    .await
    .unwrap();
    let stored = BlobHash::digest(b"In the store already.");
    platform
        .blobs()
        .unwrap()
        .upload(&w.worker, stored, b"In the store already.".to_vec().into())
        .await
        .unwrap();

    let first = w.upload(platform, b"Version one.").await;
    let exact = w.upload(platform, b"From development.").await;
    let edited = w.upload(platform, b"From development!").await;
    let outcomes = platform
        .accept_drive_changes(
            &w.worker,
            w.report(vec![
                written("team", "plan.md", 2, first, 12),
                written("team", "exact.md", 0, exact, 17),
                written("team", "edited.md", 0, edited, 17),
                written("team", "stored.md", 0, stored, 21),
            ]),
        )
        .await
        .unwrap();
    assert_eq!(
        outcome(&outcomes, "plan.md").version,
        Some(3),
        "{outcomes:?}"
    );
    assert_eq!(
        outcome(&outcomes, "exact.md").version,
        Some(1),
        "{outcomes:?}"
    );
    assert_eq!(
        outcome(&outcomes, "edited.md").version,
        Some(1),
        "{outcomes:?}"
    );
    let missing = outcome(&outcomes, "stored.md").refused.unwrap_or_default();
    assert!(missing.starts_with("content_missing"), "{missing}");
    let restored = ok(
        platform,
        owner,
        "drive.read",
        json!({ "scope": "team", "scope_id": w.management, "path": "plan.md" }),
    )
    .await;
    assert_eq!(restored["text"], "Version one.", "{restored}");

    let management = w
        .management
        .parse::<gremlet_core::id::TeamId>()
        .unwrap()
        .uuid();
    let sources: Vec<(String, Option<Uuid>)> = sqlx::query_as(
        "SELECT f.path, v.content_team_id FROM drive_file_version v \
         JOIN drive_file f ON f.id = v.file_id \
         WHERE f.path IN ('exact.md', 'edited.md') ORDER BY f.path",
    )
    .fetch_all(w.test.database().pool())
    .await
    .unwrap();
    assert_eq!(
        sources,
        [
            ("edited.md".to_owned(), Some(management)),
            ("exact.md".to_owned(), Some(development)),
        ],
        "an exact copy keeps the other team as its source, an edited one is the run's team's"
    );

    for path in ["con.txt", "notes/a:b.md"] {
        let (code, message) = refused(
            call(
                platform,
                owner,
                "drive.write",
                json!({ "scope": "project", "scope_id": w.project, "path": path, "text": "x" }),
            )
            .await,
        );
        assert_eq!(code, ErrorCode::InvalidInput, "{path}: {message}");
        assert!(message.starts_with("unportable_path"), "{message}");
    }
    w.test.drop().await;
}

/// The write-back is fenced like the change report: only the worker that holds the run's
/// current attempt writes back, and not once the run ended.
#[tokio::test]
async fn only_the_worker_holding_the_current_attempt_writes_back() {
    let Some(w) = world().await else {
        return;
    };
    let platform = &*w.test.platform;
    let other = w.test.online_worker(&w.org).await;
    let hash = w.upload(platform, b"x").await;
    let refused = platform
        .accept_drive_content(&other, w.run, 1, hash, b"x".to_vec().into())
        .await
        .unwrap_err();
    assert_eq!(
        refused.code,
        ErrorCode::Conflict,
        "another worker's upload: {refused}"
    );
    let stranger = w.test.organization("stranger", "STR").await;
    let foreign = w.test.online_worker(&stranger).await;
    let refused = platform
        .accept_drive_content(&foreign, w.run, 1, hash, b"x".to_vec().into())
        .await
        .unwrap_err();
    assert!(
        matches!(refused.code, ErrorCode::Conflict | ErrorCode::NotFound),
        "another organization's worker: {refused}"
    );
    let change = || vec![written("team", "x.md", 0, hash, 1)];
    let refused = platform
        .accept_drive_changes(&other, w.report(change()))
        .await
        .unwrap_err();
    assert_eq!(
        refused.code,
        ErrorCode::Conflict,
        "another worker: {refused}"
    );
    let stale = ReportedDriveChanges {
        attempt: 2,
        ..w.report(change())
    };
    let refused = platform
        .accept_drive_changes(&w.worker, stale)
        .await
        .unwrap_err();
    assert_eq!(
        refused.code,
        ErrorCode::Conflict,
        "a stale attempt: {refused}"
    );
    platform
        .report_run(
            w.org.id,
            w.run,
            1,
            RunReport::Ended {
                failure: None,
                note: None,
            },
        )
        .await
        .unwrap();
    let refused = platform
        .accept_drive_changes(&w.worker, w.report(change()))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Conflict, "an ended run: {refused}");
    w.test.drop().await;
}

/// An attempt uploads no more than its write-back carries: past `DRIVE_SYNC_MAX_FILES`
/// different contents or `DRIVE_SYNC_MAX_BYTES`, an upload is refused, and the same content
/// again is still taken.
#[tokio::test]
async fn an_attempt_s_uploads_stop_at_the_write_back_s_limits() {
    let Some(w) = world().await else {
        return;
    };
    let platform = &*w.test.platform;
    let kept = w.upload(platform, b"kept").await;
    let pool = w.test.database().pool();
    let org = w.org.id.uuid();
    let fill = |files: i64, size: i64| {
        sqlx::query(
            "WITH filler AS ( \
                 INSERT INTO blob (org_id, hash, size, key_version) \
                 SELECT $1, sha256(convert_to('filler ' || n || ' ' || $3, 'UTF8')), $4, 0 \
                 FROM generate_series(1, $3) n RETURNING hash) \
             INSERT INTO drive_upload (org_id, run_id, attempt, hash) \
             SELECT $1, $2, 1, hash FROM filler",
        )
        .bind(org)
        .bind(w.run.uuid())
        .bind(files)
        .bind(size)
        .execute(pool)
    };
    fill(1, DRIVE_SYNC_MAX_BYTES as i64 - 4 - 3).await.unwrap();
    let refused = platform
        .accept_drive_content(
            &w.worker,
            w.run,
            1,
            BlobHash::digest(b"four"),
            b"four".to_vec().into(),
        )
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Conflict, "{refused}");
    assert!(refused.message.starts_with("over_limit"), "{refused}");
    w.upload(platform, b"kept").await;
    w.upload(platform, b"one").await;

    sqlx::query("DELETE FROM drive_upload WHERE hash <> $1")
        .bind(kept.as_bytes().as_slice())
        .execute(pool)
        .await
        .unwrap();
    fill(DRIVE_SYNC_MAX_FILES as i64 - 1, 1).await.unwrap();
    let refused = platform
        .accept_drive_content(
            &w.worker,
            w.run,
            1,
            BlobHash::digest(b"x"),
            b"x".to_vec().into(),
        )
        .await
        .unwrap_err();
    assert!(refused.message.starts_with("over_limit"), "{refused}");
    w.upload(platform, b"kept").await;
    w.test.drop().await;
}

/// Once the attempt's write-back is recorded, the attempt uploads nothing more.
#[tokio::test]
async fn an_upload_after_the_write_back_is_refused() {
    let Some(w) = world().await else {
        return;
    };
    let platform = &*w.test.platform;
    let hash = w.upload(platform, b"notes").await;
    platform
        .accept_drive_changes(
            &w.worker,
            w.report(vec![written("team", "notes.md", 0, hash, 5)]),
        )
        .await
        .unwrap();
    for bytes in [&b"notes"[..], b"more notes"] {
        let refused = platform
            .accept_drive_content(
                &w.worker,
                w.run,
                1,
                BlobHash::digest(bytes),
                bytes.to_vec().into(),
            )
            .await
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::Conflict, "{refused}");
        assert!(refused.message.starts_with("drive_synced"), "{refused}");
    }
    w.test.drop().await;
}

/// An attempt marked finished while it is still the run's current attempt (as the
/// reconciliation marks one lost) uploads and writes back nothing, as the release of its
/// uploads already treats it as ended.
#[tokio::test]
async fn an_attempt_marked_finished_while_still_current_uploads_and_writes_back_nothing() {
    let Some(w) = world().await else {
        return;
    };
    let platform = &*w.test.platform;
    let hash = w.upload(platform, b"before").await;
    sqlx::query(
        "UPDATE run_attempt SET phase = 'lost', ended_at = now() WHERE run_id = $1 AND attempt = 1",
    )
    .bind(w.run.uuid())
    .execute(w.test.database().pool())
    .await
    .unwrap();
    let current: i32 = sqlx::query_scalar("SELECT current_attempt FROM run WHERE id = $1")
        .bind(w.run.uuid())
        .fetch_one(w.test.database().pool())
        .await
        .unwrap();
    assert_eq!(current, 1, "still the run's current attempt");
    let refused = platform
        .accept_drive_content(&w.worker, w.run, 1, hash, b"before".to_vec().into())
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Conflict, "{refused}");
    let refused = platform
        .accept_drive_changes(
            &w.worker,
            w.report(vec![written("team", "before.md", 0, hash, 6)]),
        )
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Conflict, "{refused}");
    w.test.drop().await;
}

/// The number of this test database's lock waits, of advisory locks or of row locks.
async fn lock_waits(w: &World) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM pg_locks WHERE NOT granted \
         AND database = (SELECT oid FROM pg_database WHERE datname = current_database())",
    )
    .fetch_one(w.test.database().pool())
    .await
    .unwrap()
}

async fn until_lock_waits(w: &World, count: i64) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while lock_waits(w).await < count {
        assert!(std::time::Instant::now() < deadline, "no upload waited");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

/// An upload waits for the run's lock and for another upload of the same content no longer
/// than `UPLOAD_LOCK_WAIT`, and is then answered as one to try again; once the lock is free it is
/// taken.
#[tokio::test]
async fn an_upload_waits_for_a_held_lock_no_longer_than_its_bound() {
    let Some(w) = world().await else {
        return;
    };
    let platform = &*w.test.platform;
    let bytes = b"waits".to_vec();
    let hash = BlobHash::digest(&bytes);
    let bound = gremlet_ops::UPLOAD_LOCK_WAIT + std::time::Duration::from_secs(5);

    let mut run = w.test.database().pool().begin().await.unwrap();
    sqlx::query("SELECT 1 FROM run WHERE id = $1 FOR UPDATE")
        .bind(w.run.uuid())
        .execute(&mut *run)
        .await
        .unwrap();
    let started = std::time::Instant::now();
    let refused = platform
        .accept_drive_content(&w.worker, w.run, 1, hash, bytes.clone().into())
        .await
        .unwrap_err();
    assert_eq!(
        refused.code,
        ErrorCode::TryAgain,
        "the run's lock: {refused}"
    );
    assert!(started.elapsed() < bound, "{:?}", started.elapsed());
    drop(run);

    let mut held = w
        .test
        .database()
        .begin_tenant(w.org.id.uuid())
        .await
        .unwrap();
    held.lock_blob_hash(hash).await.unwrap();
    let started = std::time::Instant::now();
    let refused = platform
        .accept_drive_content(&w.worker, w.run, 1, hash, bytes.clone().into())
        .await
        .unwrap_err();
    assert_eq!(
        refused.code,
        ErrorCode::TryAgain,
        "the content's lock: {refused}"
    );
    assert!(started.elapsed() < bound, "{:?}", started.elapsed());
    drop(held);

    w.upload(platform, &bytes).await;
    w.test.drop().await;
}

/// The fence is checked again after the content is stored: content an attempt uploaded while it
/// ended is not recorded for it but handed to retention.
#[tokio::test]
async fn content_stored_for_an_attempt_that_ended_meanwhile_is_handed_to_retention() {
    let Some(w) = world().await else {
        return;
    };
    let platform = w.test.platform.clone();
    let bytes = b"stored while it ended".to_vec();
    let hash = BlobHash::digest(&bytes);
    let mut held = w
        .test
        .database()
        .begin_tenant(w.org.id.uuid())
        .await
        .unwrap();
    held.lock_blob_hash(hash).await.unwrap();
    let upload = tokio::spawn({
        let worker = w.worker.clone();
        let run = w.run;
        let bytes = bytes.clone();
        async move {
            platform
                .accept_drive_content(&worker, run, 1, hash, bytes.into())
                .await
        }
    });
    until_lock_waits(&w, 1).await;
    sqlx::query(
        "UPDATE run_attempt SET phase = 'lost', ended_at = now() WHERE run_id = $1 AND attempt = 1",
    )
    .bind(w.run.uuid())
    .execute(w.test.database().pool())
    .await
    .unwrap();
    held.commit().await.unwrap();
    let refused = upload.await.unwrap().unwrap_err();
    assert_eq!(refused.code, ErrorCode::Conflict, "{refused}");
    let pool = w.test.database().pool();
    let recorded: i64 = sqlx::query_scalar("SELECT count(*) FROM drive_upload WHERE hash = $1")
        .bind(hash.as_bytes().as_slice())
        .fetch_one(pool)
        .await
        .unwrap();
    assert_eq!(recorded, 0, "not recorded for the ended attempt");
    let released: i64 =
        sqlx::query_scalar("SELECT count(*) FROM drive_upload_released WHERE hash = $1")
            .bind(hash.as_bytes().as_slice())
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(released, 1, "handed to retention");
    w.test.drop().await;
}

/// When the attempt ends, the records of what it uploaded and no version uses are deleted; the
/// one a version uses stays.
#[tokio::test]
async fn an_attempt_s_unused_uploads_are_gone_when_it_ends() {
    let Some(w) = world().await else {
        return;
    };
    let platform = &*w.test.platform;
    let used = w.upload(platform, b"used").await;
    w.upload(platform, b"never used").await;
    w.upload(platform, b"refused").await;
    let outcomes = platform
        .accept_drive_changes(
            &w.worker,
            w.report(vec![
                written("team", "used.md", 0, used, 4),
                written(
                    "organization",
                    "refused.md",
                    0,
                    BlobHash::digest(b"refused"),
                    7,
                ),
            ]),
        )
        .await
        .unwrap();
    assert!(outcome(&outcomes, "refused.md").refused.is_some());
    let uploads = || {
        sqlx::query_scalar::<_, Vec<u8>>("SELECT hash FROM drive_upload WHERE run_id = $1")
            .bind(w.run.uuid())
            .fetch_all(w.test.database().pool())
    };
    assert_eq!(uploads().await.unwrap().len(), 3);
    platform
        .worker_status(
            &w.worker,
            &StatusReport {
                run_id: w.run.to_string(),
                attempt: 1,
                phase: ReportedPhase::Ended,
                end: Some(EndReport {
                    reason: "completed".to_owned(),
                    ..EndReport::default()
                }),
                reason: String::new(),
                blocked_reason: None,
                disk: Value::Null,
            },
        )
        .await
        .unwrap();
    assert_eq!(uploads().await.unwrap(), [used.as_bytes().to_vec()]);
    w.test.drop().await;
}

/// Content an attempt uploaded and never wrote back is kept by the retention pass while the
/// attempt may still write it back, even when the pass is handed the same bytes, and collected,
/// object and all, once the attempt ended.
#[tokio::test]
async fn an_unused_upload_s_content_is_kept_while_pending_and_collected_after_its_attempt() {
    let Some(w) = world().await else {
        return;
    };
    let platform = &*w.test.platform;
    let unused = w.upload(platform, b"never written back").await;
    let later = time::OffsetDateTime::now_utc() + time::Duration::days(2);
    let blobs = || {
        sqlx::query_scalar::<_, Vec<u8>>("SELECT hash FROM blob WHERE hash = $1")
            .bind(unused.as_bytes().to_vec())
            .fetch_all(w.test.database().pool())
    };
    let mut tenant = w
        .test
        .database()
        .begin_tenant(w.org.id.uuid())
        .await
        .unwrap();
    let collected = tenant
        .collect_blobs(&[unused.as_bytes().to_vec()], later)
        .await
        .unwrap();
    tenant.commit().await.unwrap();
    assert!(collected.is_empty(), "a pending upload holds its content");
    let sessions = platform.sessions().unwrap();
    let policy = Retention::default();
    sessions
        .apply_retention(w.org.id, later, &policy)
        .await
        .unwrap();
    assert_eq!(blobs().await.unwrap().len(), 1);

    platform
        .worker_status(
            &w.worker,
            &StatusReport {
                run_id: w.run.to_string(),
                attempt: 1,
                phase: ReportedPhase::Ended,
                end: Some(EndReport {
                    reason: "completed".to_owned(),
                    ..EndReport::default()
                }),
                reason: String::new(),
                blocked_reason: None,
                disk: Value::Null,
            },
        )
        .await
        .unwrap();
    let report = sessions
        .apply_retention(w.org.id, later, &policy)
        .await
        .unwrap();
    assert_eq!(report.objects_deleted, 1, "{report:?}");
    assert!(blobs().await.unwrap().is_empty());
    let released: i64 = sqlx::query_scalar("SELECT count(*) FROM drive_upload_released")
        .fetch_one(w.test.database().pool())
        .await
        .unwrap();
    assert_eq!(released, 0);
    w.test.drop().await;
}

/// 252-L2: retention's deletion of an object it unindexed and an upload of the same bytes
/// exclude each other. An upload that indexes the content again before the deletion keeps the
/// object; a deletion that comes first is followed by an upload that stores it again; each waits
/// while the other holds the hash; and an upload refreshes the content's last reference.
#[tokio::test]
async fn a_re_upload_and_retention_s_deletion_of_its_object_exclude_each_other() {
    let Some(w) = world().await else {
        return;
    };
    let platform = &*w.test.platform;
    let blobs = platform.blobs().unwrap().clone();
    let org = w.org.id;
    let db = w.test.database();
    let collect = |hash: BlobHash, idle_before: time::OffsetDateTime| async move {
        let mut tenant = db.begin_tenant(org.uuid()).await.unwrap();
        let collected = tenant
            .collect_blobs(&[hash.as_bytes().to_vec()], idle_before)
            .await
            .unwrap();
        tenant.commit().await.unwrap();
        collected.len()
    };
    let later = time::OffsetDateTime::now_utc() + time::Duration::days(2);

    let again = b"uploaded again".to_vec();
    let hash = BlobHash::digest(&again);
    blobs.put(org, hash, again.clone().into()).await.unwrap();
    assert_eq!(collect(hash, later).await, 1, "the pass unindexed it");
    blobs.put(org, hash, again.clone().into()).await.unwrap();
    assert!(!blobs.delete_unindexed_object(org, hash).await.unwrap());
    assert_eq!(blobs.get(org, hash).await.unwrap().unwrap(), again);

    let first = b"deleted first".to_vec();
    let hash = BlobHash::digest(&first);
    blobs.put(org, hash, first.clone().into()).await.unwrap();
    assert_eq!(collect(hash, later).await, 1);
    assert!(blobs.delete_unindexed_object(org, hash).await.unwrap());
    blobs.put(org, hash, first.clone().into()).await.unwrap();
    assert_eq!(blobs.get(org, hash).await.unwrap().unwrap(), first);

    let waits = b"waits for the lock".to_vec();
    let hash = BlobHash::digest(&waits);
    let mut held = db.begin_tenant(org.uuid()).await.unwrap();
    held.lock_blob_hash(hash).await.unwrap();
    let upload = tokio::spawn({
        let (blobs, waits) = (blobs.clone(), waits.clone());
        async move { blobs.put(org, hash, waits.into()).await }
    });
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(
        !upload.is_finished(),
        "an upload waits while retention holds the hash"
    );
    held.commit().await.unwrap();
    upload.await.unwrap().unwrap();

    let mut tenant = db.begin_tenant(org.uuid()).await.unwrap();
    let row = tenant.blob(hash).await.unwrap().unwrap();
    tenant.commit().await.unwrap();
    assert_eq!(collect(hash, later).await, 1);
    let mut held = db.begin_tenant(org.uuid()).await.unwrap();
    held.lock_blob_hash(hash).await.unwrap();
    let deletion = tokio::spawn({
        let blobs = blobs.clone();
        async move { blobs.delete_unindexed_object(org, hash).await }
    });
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(
        !deletion.is_finished(),
        "the deletion waits while an upload holds the hash"
    );
    held.index_blob(hash, row.size, row.key_version)
        .await
        .unwrap();
    held.commit().await.unwrap();
    assert!(
        !deletion.await.unwrap().unwrap(),
        "the upload indexed it, so the object stays"
    );
    assert_eq!(blobs.get(org, hash).await.unwrap().unwrap(), waits);

    sqlx::query(
        "UPDATE blob SET created_at = now() - interval '3 days', \
         last_referenced_at = now() - interval '3 days' WHERE hash = $1",
    )
    .bind(hash.as_bytes().to_vec())
    .execute(db.pool())
    .await
    .unwrap();
    blobs.put(org, hash, waits.clone().into()).await.unwrap();
    let a_day_ago = time::OffsetDateTime::now_utc() - time::Duration::days(1);
    assert_eq!(collect(hash, a_day_ago).await, 0, "the upload refreshed it");
    w.test.drop().await;
}

/// 252-I4: retention sweeps an object that no index row names once it is older than the grace,
/// as an upload leaves one when its index write fails after the object is stored; a recent one
/// and an indexed one stay.
#[tokio::test]
async fn retention_sweeps_an_object_no_index_row_names_once_past_the_grace() {
    let Some(w) = world().await else {
        return;
    };
    let platform = &*w.test.platform;
    let blobs = platform.blobs().unwrap().clone();
    let sessions = platform.sessions().unwrap();
    let org = w.org.id;
    let db = w.test.database();
    let orphan = b"stored and never indexed".to_vec();
    let hash = BlobHash::digest(&orphan);
    blobs.put(org, hash, orphan.clone().into()).await.unwrap();
    let mut tenant = db.begin_tenant(org.uuid()).await.unwrap();
    let row = tenant.blob(hash).await.unwrap().unwrap();
    tenant.commit().await.unwrap();
    sqlx::query("DELETE FROM blob WHERE hash = $1")
        .bind(hash.as_bytes().to_vec())
        .execute(db.pool())
        .await
        .unwrap();
    let indexed = b"stored and indexed".to_vec();
    let indexed_hash = BlobHash::digest(&indexed);
    blobs
        .put(org, indexed_hash, indexed.clone().into())
        .await
        .unwrap();
    let now = time::OffsetDateTime::now_utc();
    let report = sessions
        .apply_retention(org, now, &Retention::default())
        .await
        .unwrap();
    assert_eq!(
        report.orphans_deleted, 0,
        "a recent orphan stays: {report:?}"
    );

    let later = now + time::Duration::days(2);
    let report = sessions
        .apply_retention(org, later, &Retention::default())
        .await
        .unwrap();
    assert_eq!(report.orphans_deleted, 1, "{report:?}");
    assert_eq!(
        blobs.get(org, indexed_hash).await.unwrap().unwrap(),
        indexed
    );
    let mut tenant = db.begin_tenant(org.uuid()).await.unwrap();
    tenant
        .index_blob(hash, row.size, row.key_version)
        .await
        .unwrap();
    tenant.commit().await.unwrap();
    assert!(
        blobs.get(org, hash).await.unwrap().is_none(),
        "the orphan's object is gone"
    );
    w.test.drop().await;
}

/// 284-L1: a pass lists only the share of an organization's objects the policy allows, and the
/// next pass goes on from where it stopped instead of listing everything again.
#[tokio::test]
async fn a_pass_sweeps_its_share_of_the_objects_and_the_next_goes_on_from_there() {
    let Some(w) = world().await else {
        return;
    };
    let platform = &*w.test.platform;
    let blobs = platform.blobs().unwrap().clone();
    let sessions = platform.sessions().unwrap();
    let org = w.org.id;
    let db = w.test.database();
    let mut orphans = Vec::new();
    for n in 0..3 {
        let bytes = format!("no index row names this one {n}").into_bytes();
        let hash = BlobHash::digest(&bytes);
        blobs.put(org, hash, bytes.into()).await.unwrap();
        sqlx::query("DELETE FROM blob WHERE hash = $1")
            .bind(hash.as_bytes().to_vec())
            .execute(db.pool())
            .await
            .unwrap();
        orphans.push(hash);
    }
    let later = time::OffsetDateTime::now_utc() + time::Duration::days(2);
    let share = Retention {
        sweep_listed: 1,
        ..Retention::default()
    };
    let mut deleted = 0;
    for pass in 0..6 {
        let report = sessions.apply_retention(org, later, &share).await.unwrap();
        assert!(
            report.orphans_deleted <= 1,
            "pass {pass} examines its window and no more: {report:?}"
        );
        deleted += report.orphans_deleted;
    }
    assert_eq!(
        deleted,
        orphans.len(),
        "the passes together look at every object"
    );
    let report = sessions.apply_retention(org, later, &share).await.unwrap();
    assert_eq!(report.orphans_deleted, 0, "{report:?}");
    for hash in &orphans {
        assert!(blobs.get(org, *hash).await.unwrap().is_none(), "{hash}");
    }
    w.test.drop().await;
}

/// Released content that a Drive version or a pending upload holds survives the pass, and the
/// pass forgets the release a version holds; an upload of an attempt that ended without the
/// trigger seeing it, as before the migration, is released and collected by the pass.
#[tokio::test]
async fn retention_keeps_released_content_still_held_and_releases_what_the_trigger_missed() {
    let Some(w) = world().await else {
        return;
    };
    let platform = &*w.test.platform;
    let db = w.test.database();
    let used = w.upload(platform, b"used").await;
    let pending = w.upload(platform, b"pending").await;
    platform
        .accept_drive_changes(
            &w.worker,
            w.report(vec![written("team", "used.md", 0, used, 4)]),
        )
        .await
        .unwrap();
    for hash in [used, pending] {
        sqlx::query("INSERT INTO drive_upload_released (org_id, hash) VALUES ($1, $2)")
            .bind(w.org.id.uuid())
            .bind(hash.as_bytes().to_vec())
            .execute(db.pool())
            .await
            .unwrap();
    }
    let present = |hash: BlobHash| async move {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM blob WHERE hash = $1")
            .bind(hash.as_bytes().to_vec())
            .fetch_one(db.pool())
            .await
            .unwrap()
            == 1
    };
    let released = || async {
        sqlx::query_scalar::<_, Vec<u8>>("SELECT hash FROM drive_upload_released ORDER BY hash")
            .fetch_all(db.pool())
            .await
            .unwrap()
    };
    let sessions = platform.sessions().unwrap();
    let later = time::OffsetDateTime::now_utc() + time::Duration::days(2);
    let report = sessions
        .apply_retention(w.org.id, later, &Retention::default())
        .await
        .unwrap();
    assert_eq!(report.objects_deleted, 0, "{report:?}");
    assert!(present(used).await && present(pending).await);
    assert_eq!(
        released().await,
        [pending.as_bytes().to_vec()],
        "the version's is settled"
    );

    platform
        .worker_status(
            &w.worker,
            &StatusReport {
                run_id: w.run.to_string(),
                attempt: 1,
                phase: ReportedPhase::Ended,
                end: Some(EndReport {
                    reason: "completed".to_owned(),
                    ..EndReport::default()
                }),
                reason: String::new(),
                blocked_reason: None,
                disk: Value::Null,
            },
        )
        .await
        .unwrap();
    let missed = b"ended before the trigger".to_vec();
    let missed_hash = BlobHash::digest(&missed);
    platform
        .blobs()
        .unwrap()
        .put(w.org.id, missed_hash, missed.into())
        .await
        .unwrap();
    sqlx::query("INSERT INTO drive_upload (org_id, run_id, attempt, hash) VALUES ($1, $2, 1, $3)")
        .bind(w.org.id.uuid())
        .bind(w.run.uuid())
        .bind(missed_hash.as_bytes().to_vec())
        .execute(db.pool())
        .await
        .unwrap();
    let report = sessions
        .apply_retention(w.org.id, later, &Retention::default())
        .await
        .unwrap();
    assert_eq!(report.objects_deleted, 2, "{report:?}");
    assert!(present(used).await);
    assert!(!present(pending).await && !present(missed_hash).await);
    assert!(released().await.is_empty());
    w.test.drop().await;
}

/// The quota applies to the write-back: a version past it is refused and noted, and the rest of
/// the write-back still happens.
#[tokio::test]
async fn the_quota_refuses_a_written_back_version_and_the_rest_is_written() {
    let Some(w) = world().await else {
        return;
    };
    let scratch = tempfile::tempdir().unwrap();
    let platform = Platform::new(
        w.test.database().clone(),
        Registry::standard(),
        Keyring::new(master_key()),
    )
    .with_blob_store(BlobStore::local(scratch.path()).unwrap())
    .with_drive_quota(Some(1));
    let big = vec![b'a'; 600 * 1024];
    let bigger = vec![b'b'; 600 * 1024];
    let (first, second) = (
        w.upload(&platform, &big).await,
        w.upload(&platform, &bigger).await,
    );
    let small = w.upload(&platform, b"small").await;
    let outcomes = platform
        .accept_drive_changes(
            &w.worker,
            w.report(vec![
                written("team", "a.bin", 0, first, big.len()),
                written("team", "b.bin", 0, second, bigger.len()),
                written("team", "c.txt", 0, small, 5),
            ]),
        )
        .await
        .unwrap();
    assert_eq!(outcome(&outcomes, "a.bin").version, Some(1));
    let full = outcome(&outcomes, "b.bin").refused.unwrap_or_default();
    assert!(full.starts_with("drive_full:"), "{full}");
    assert_eq!(outcome(&outcomes, "c.txt").version, Some(1));
    assert_eq!(
        w.history("team", &w.management, "a.bin").await["file"]["media_type"],
        "text/plain"
    );
    w.test.drop().await;
}
