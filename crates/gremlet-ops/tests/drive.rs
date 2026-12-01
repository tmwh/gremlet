//! Drives (architecture section 8.8, DRV-1): the read and write rule of each scope for a
//! person and for a team, versions, history, restore, the reserved folders, and the quota.

#![allow(clippy::unwrap_used)]

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use gremlet_core::ErrorCode;
use gremlet_core::id::{IssueId, MemberId, RunId, UserId};
use gremlet_core::model::{Role, Via};
use gremlet_core::principal::Principal;
use gremlet_ops::runs::ToolCallRequest;
use gremlet_ops::testing::{OneWorker, TestOrganization, TestPlatform, master_key};
use gremlet_ops::{BlobStore, Keyring, Platform, Registry};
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
        json!({ "used_bytes": 600 * 1024, "quota_bytes": 1024 * 1024 })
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
    test.drop().await;
}

struct World {
    test: TestPlatform,
    org: TestOrganization,
    project: String,
    management: String,
    development: String,
    issue: IssueId,
    run: RunId,
}

/// A project with two teams, and a run of the first on an issue.
async fn world() -> Option<World> {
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
    let issue = ok(
        platform,
        owner,
        "issue.create",
        json!({ "title": "Write the plan", "project_id": project["id"],
            "assignee_team_id": management["id"] }),
    )
    .await;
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

/// Each scope's read and write rule for a team: it reads the four Drives of its run, its lead
/// writes its own team's Drive and its project's, a subagent reads, and restoring is a
/// person's.
#[tokio::test]
async fn a_team_reads_its_runs_four_drives_and_its_lead_writes_its_own_and_its_projects() {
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
    for scope in ["organization", "member"] {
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
    let prefs = w
        .tool(
            "lead",
            "r-2",
            "drive_read",
            json!({ "scope": "member", "path": "prefs.md" }),
        )
        .await
        .unwrap();
    assert_eq!(
        prefs["text"], "Short answers.",
        "a team reads its responsible member's Drive"
    );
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
    w.test.drop().await;
}
