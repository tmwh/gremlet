//! Team templates through the operation registry (story US-09, section 9.11): the built-in
//! templates, versions and child entries, instantiating a subtree after its preview, saving a
//! team as a template, and the template file's export and import. The browser halves of
//! US-09.1 and US-09.4 wait for the web package (WP-39).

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

fn as_member(org: &TestOrganization) -> Principal {
    let Principal::Member {
        org_id,
        member_id,
        user_id,
        ..
    } = org.principal
    else {
        panic!("a test organization's principal is its owner");
    };
    Principal::Member {
        org_id,
        member_id,
        user_id,
        role: Role::Member,
    }
}

fn defaults_of<'a>(preview: &'a Value, path: &str) -> Vec<&'a str> {
    preview["defaults"]
        .as_array()
        .expect("defaults")
        .iter()
        .filter(|d| d["path"] == path)
        .map(|d| d["field"].as_str().expect("field"))
        .collect()
}

/// US-09 test 1 (the platform's half): instantiating the built-in template under a person in a
/// project shows the preview first, the resolved tree with each team's harness, model, pool,
/// grants, and every default, and then creates both teams with their reporting line.
#[tokio::test]
async fn us_09_1_instantiating_the_built_in_template_previews_then_creates_both_teams() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let project = ok(
        &test,
        &org,
        "project.create",
        json!({ "name": "Gremlet", "key": "GRM", "default_pool": "mac" }),
    )
    .await;
    let project_id = project["id"].clone();

    let list = ok(&test, &org, "template.list", json!({})).await;
    let slugs: Vec<&str> = list["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|t| t["slug"].as_str().expect("slug"))
        .collect();
    assert_eq!(
        slugs,
        [
            "development-claude-code",
            "development-codex",
            "development-oh-my-pi",
            "gremlet"
        ]
    );
    assert!(
        list["items"]
            .as_array()
            .expect("items")
            .iter()
            .all(|t| t["source"] == "builtin")
    );

    let preview = ok(
        &test,
        &org,
        "template.instantiate_preview",
        json!({ "template": "gremlet", "project_id": project_id }),
    )
    .await;
    let teams = preview["teams"].as_array().expect("teams");
    assert_eq!(teams.len(), 2, "{preview}");
    let (management, development) = (&teams[0], &teams[1]);
    assert_eq!(management["path"], "management");
    assert_eq!(management["harness"], "claude_code");
    assert_eq!(management["agents"][0]["model"], "haiku");
    assert_eq!(
        management["grants"],
        json!([{ "capability": "staffing", "scope": "" }])
    );
    assert_eq!(
        management["reports_to_member_id"],
        json!(org.principal.member_id())
    );
    assert_eq!(management["children"][0]["min_standing"], 1);
    assert_eq!(management["children"][0]["max_total"], 3);
    assert_eq!(development["path"], "management/development");
    assert_eq!(development["parent_path"], "management");
    assert_eq!(development["child_key"], "development");
    assert_eq!(development["harness"], "oh_my_pi");
    assert_eq!(development["agents"][0]["model"], "openai-codex/gpt-6-luna");
    assert_eq!(development["agents"][0]["effort"], "low");
    assert_eq!(development["key"], "GRM/development");
    assert_eq!(development["target_pool"], Value::Null);
    let fields = defaults_of(&preview, "management/development");
    assert!(fields.contains(&"target_pool"), "{fields:?}");
    assert!(fields.contains(&"visibility"), "{fields:?}");
    let pool = preview["defaults"]
        .as_array()
        .expect("defaults")
        .iter()
        .find(|d| d["path"] == "management/development" && d["field"] == "target_pool")
        .expect("the pool default");
    assert_eq!(pool["value"], "mac", "the project's default pool is shown");
    assert!(
        defaults_of(&preview, "management").contains(&"responsible_member_id"),
        "{preview}"
    );
    assert_eq!(
        teams.len(),
        ok(&test, &org, "team.list", json!({})).await["items"]
            .as_array()
            .expect("items")
            .len()
            + 2,
        "the preview creates nothing"
    );

    refused(
        &test,
        &org,
        "template.instantiate",
        json!({ "template": "gremlet", "project_id": project_id, "preview_hash": "0".repeat(64) }),
        ErrorCode::Conflict,
    )
    .await;
    let made = ok(
        &test,
        &org,
        "template.instantiate",
        json!({ "template": "gremlet", "project_id": project_id, "preview_hash": preview["hash"] }),
    )
    .await;
    let teams = made["teams"].as_array().expect("teams");
    assert_eq!(teams.len(), 2);
    assert_eq!(teams[1]["parent_team_id"], teams[0]["id"]);
    assert_eq!(teams[0]["parent_team_id"], Value::Null);
    assert_eq!(
        teams[0]["template"],
        json!({ "template": "gremlet", "version": 1, "child_key": null })
    );
    assert_eq!(
        teams[1]["template"],
        json!({ "template": "development-oh-my-pi", "version": 1, "child_key": "development" })
    );
    assert_eq!(teams[0]["agents"][0]["model"], "haiku");
    assert_eq!(teams[1]["agents"][0]["model"], "openai-codex/gpt-6-luna");
    assert_eq!(teams[1]["agents"][0]["effort"], "low");
    assert!(
        teams[1]["settings"]["defaults_applied"]
            .as_array()
            .expect("defaults_applied")
            .iter()
            .any(|d| d["field"] == "target_pool"),
        "the team shows the defaults it got: {}",
        teams[1]["settings"]
    );

    let message = refused(
        &test,
        &org,
        "template.instantiate",
        json!({ "template": "gremlet", "project_id": project_id, "preview_hash": preview["hash"] }),
        ErrorCode::Conflict,
    )
    .await;
    assert!(message.contains("management"), "{message}");
    let again = ok(
        &test,
        &org,
        "template.instantiate_preview",
        json!({ "template": "development-codex", "project_id": project_id,
            "parent_team_id": teams[0]["id"], "slug": "development-codex" }),
    )
    .await;
    assert_eq!(again["teams"][0]["key"], "GRM/development-codex");

    let listed = ok(
        &test,
        &org,
        "template.get",
        json!({ "template": "gremlet" }),
    )
    .await;
    assert_eq!(listed["versions"][0]["team_ids"], json!([teams[0]["id"]]));
    assert_eq!(listed["version"]["children"][0]["latest_version"], 1);
}

/// US-09 test 2 (the part templates decide): the development team the built-in template
/// creates has write access to the repository and the management team has none.
#[tokio::test]
async fn us_09_2_the_development_team_writes_and_the_management_team_has_no_access() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let project = ok(
        &test,
        &org,
        "project.create",
        json!({ "name": "Gremlet", "key": "GRM" }),
    )
    .await;
    let preview = ok(
        &test,
        &org,
        "template.instantiate_preview",
        json!({ "template": "gremlet", "project_id": project["id"] }),
    )
    .await;
    let made = ok(
        &test,
        &org,
        "template.instantiate",
        json!({ "template": "gremlet", "project_id": project["id"], "preview_hash": preview["hash"] }),
    )
    .await;
    assert_eq!(made["teams"][0]["repo_access"], "none");
    assert_eq!(made["teams"][1]["repo_access"], "write");
}

/// US-09 test 3: every agent a template creates has a name, a gremlin avatar, and a role.
#[tokio::test]
async fn us_09_3_every_agent_from_a_template_has_a_name_an_avatar_and_a_role() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let project = ok(
        &test,
        &org,
        "project.create",
        json!({ "name": "Gremlet", "key": "GRM" }),
    )
    .await;
    for template in [
        "development-claude-code",
        "development-codex",
        "development-oh-my-pi",
    ] {
        let slug = template.trim_start_matches("development-");
        let preview = ok(
            &test,
            &org,
            "template.instantiate_preview",
            json!({ "template": template, "project_id": project["id"], "slug": slug }),
        )
        .await;
        let made = ok(
            &test,
            &org,
            "template.instantiate",
            json!({ "template": template, "project_id": project["id"], "slug": slug,
                "preview_hash": preview["hash"] }),
        )
        .await;
        let team = &made["teams"][0];
        assert_eq!(team["repo_access"], "write", "{template}");
        for agent in team["agents"].as_array().expect("agents") {
            assert!(!agent["name"].as_str().expect("name").is_empty());
            assert!(!agent["avatar_seed"].as_str().expect("avatar").is_empty());
            assert!(!agent["role_description"].as_str().expect("role").is_empty());
            assert_eq!(agent["effort"], "low");
        }
    }
}

fn docs_file(model: Option<&str>) -> Value {
    let mut lead = json!({ "name": "Quill", "role_description": "Writes the docs." });
    if let Some(model) = model {
        lead["model"] = json!(model);
        lead["effort"] = json!("low");
        lead["tools"] = json!(["read", "edit"]);
    }
    json!({
        "format": 1,
        "root": { "template": "docs-office", "version": 1 },
        "templates": [
            { "slug": "docs-office", "name": "Docs office", "versions": [{
                "version": 1,
                "node": { "name": "Docs office", "harness": "claude_code", "repo_access": "read",
                    "grants": [{ "capability": "staffing" }],
                    "lead": { "name": "Ink", "model": "haiku", "effort": "low", "tools": ["read"] },
                    "rules": [{ "key": "tone", "description": "How the docs sound",
                        "load_mode": "always", "body": "Plain words." }] },
                "children": [{ "key": "writers", "template": "docs", "version": 1,
                    "min_standing": 2, "max_total": 4 }]
            }]},
            { "slug": "docs", "name": "Docs", "versions": [{
                "version": 1,
                "node": { "name": "Docs", "harness": "codex", "lead": lead }
            }]}
        ]
    })
}

/// US-09 test 4 (the platform's half): importing a template file shows the same kind of
/// preview, refuses a reference cycle and conflicting versions, and lists as a default every
/// value the file did not state.
#[tokio::test]
async fn us_09_4_an_import_previews_refuses_cycles_and_conflicts_and_lists_every_default() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;

    let preview = ok(
        &test,
        &org,
        "template.import_preview",
        json!({ "file": docs_file(None) }),
    )
    .await;
    assert_eq!(preview["conflicts"], json!([]));
    assert_eq!(
        preview["versions"],
        json!([
            { "template": "docs", "version": 1, "action": "add" },
            { "template": "docs-office", "version": 1, "action": "add" }
        ])
    );
    let tree = preview["tree"].as_array().expect("tree");
    assert_eq!(tree.len(), 2);
    assert_eq!(tree[1]["path"], "docs-office/writers");
    assert_eq!(tree[1]["min_standing"], 2);
    assert_eq!(tree[1]["max_total"], 4);
    assert_eq!(tree[1]["harness"], "codex");
    assert_eq!(tree[0]["rules"], json!(["tone"]));
    let writers = defaults_of(&preview, "docs-office/writers");
    for field in [
        "repo_access",
        "grants",
        "lead.model",
        "lead.effort",
        "lead.tools",
        "target_pool",
    ] {
        assert!(writers.contains(&field), "{field} is listed: {writers:?}");
    }
    let office = defaults_of(&preview, "docs-office");
    assert_eq!(office, ["target_pool"], "the root states everything else");

    let member = as_member(&org);
    let error = call(
        &test,
        &member,
        "template.import_apply",
        json!({ "file": docs_file(None), "preview_hash": preview["hash"] }),
    )
    .await
    .expect_err("a member cannot import");
    assert_eq!(error.code, ErrorCode::Forbidden);

    let applied = ok(
        &test,
        &org,
        "template.import_apply",
        json!({ "file": docs_file(None), "preview_hash": preview["hash"] }),
    )
    .await;
    let sources: Vec<&Value> = applied["templates"]
        .as_array()
        .expect("templates")
        .iter()
        .map(|t| &t["source"])
        .collect();
    assert_eq!(sources, [&json!("imported"), &json!("imported")]);

    let same = ok(
        &test,
        &org,
        "template.import_preview",
        json!({ "file": docs_file(None) }),
    )
    .await;
    assert!(
        same["versions"]
            .as_array()
            .expect("versions")
            .iter()
            .all(|v| v["action"] == "skip"),
        "{same}"
    );
    let differing = ok(
        &test,
        &org,
        "template.import_preview",
        json!({ "file": docs_file(Some("gpt-6-luna")) }),
    )
    .await;
    assert_eq!(differing["conflicts"][0]["template"], "docs", "{differing}");
    refused(
        &test,
        &org,
        "template.import_apply",
        json!({ "file": docs_file(Some("gpt-6-luna")), "preview_hash": differing["hash"] }),
        ErrorCode::Conflict,
    )
    .await;

    let mut cycle = docs_file(None);
    cycle["templates"][1]["versions"][0]["children"] = json!([{ "key": "office", "template": "docs-office", "version": 1, "min_standing": 0, "max_total": 1 }]);
    cycle["templates"][1]["versions"][0]["node"]["grants"] = json!([{ "capability": "staffing" }]);
    let message = refused(
        &test,
        &org,
        "template.import_preview",
        json!({ "file": cycle }),
        ErrorCode::Conflict,
    )
    .await;
    assert!(message.contains("contains itself"), "{message}");

    let mut builtin = ok(
        &test,
        &org,
        "template.export",
        json!({ "template": "gremlet" }),
    )
    .await["file"]
        .clone();
    builtin["templates"][0]["versions"][0]["node"]["repo_access"] = json!("write");
    let changed = ok(
        &test,
        &org,
        "template.import_preview",
        json!({ "file": builtin }),
    )
    .await;
    assert_eq!(changed["conflicts"][0]["template"], "gremlet", "{changed}");

    let mut incomplete = docs_file(None);
    incomplete["templates"]
        .as_array_mut()
        .expect("templates")
        .pop();
    let message = refused(
        &test,
        &org,
        "template.import_preview",
        json!({ "file": incomplete }),
        ErrorCode::InvalidInput,
    )
    .await;
    assert!(message.contains("incomplete"), "{message}");

    let mut future = docs_file(None);
    future["format"] = json!(2);
    refused(
        &test,
        &org,
        "template.import_preview",
        json!({ "file": future }),
        ErrorCode::InvalidInput,
    )
    .await;

    let project = ok(
        &test,
        &org,
        "project.create",
        json!({ "name": "Docs", "key": "DOC" }),
    )
    .await;
    let preview = ok(
        &test,
        &org,
        "template.instantiate_preview",
        json!({ "template": "docs-office", "project_id": project["id"] }),
    )
    .await;
    let paths: Vec<&str> = preview["teams"]
        .as_array()
        .expect("teams")
        .iter()
        .map(|t| t["path"].as_str().expect("path"))
        .collect();
    assert_eq!(
        paths,
        ["docs-office", "docs-office/docs", "docs-office/docs-2"]
    );
    assert_eq!(preview["teams"][2]["name"], "Docs 2");
    let made = ok(
        &test,
        &org,
        "template.instantiate",
        json!({ "template": "docs-office", "project_id": project["id"], "preview_hash": preview["hash"] }),
    )
    .await;
    let office = &made["teams"][0];
    let rules = ok(
        &test,
        &org,
        "rule.list",
        json!({ "owner_type": "team", "team_id": office["id"] }),
    )
    .await;
    assert_eq!(rules["items"][0]["key"], "tone", "{rules}");
}

/// Authoring: create, publish with changed child entries, save a team as a template or a new
/// version of one, archive and restore, and export a closure; built-ins stay read-only.
#[tokio::test]
async fn templates_are_authored_versioned_saved_from_teams_archived_and_exported() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let node = json!({ "name": "Product", "harness": "claude_code", "repo_access": "read",
        "grants": [{ "capability": "staffing" }],
        "lead": { "name": "Wren", "role_description": "Leads product.", "model": "haiku", "effort": "low" } });
    let created = ok(
        &test,
        &org,
        "template.create",
        json!({ "slug": "product", "name": "Product", "version": { "node": node,
            "children": [{ "key": "development", "template": "development-codex", "version": 1,
                "min_standing": 1, "max_total": 2 }] } }),
    )
    .await;
    assert_eq!(created["source"], "authored");
    assert_eq!(created["current_version"], 1);
    assert_eq!(
        created["version"]["children"][0]["template"],
        "development-codex"
    );

    let published = ok(
        &test,
        &org,
        "template.publish",
        json!({ "template": "product", "version": { "note": "Two developers.", "node": node,
            "children": [{ "key": "development", "template": "development-codex", "version": 1,
                "min_standing": 2, "max_total": 3 }] } }),
    )
    .await;
    assert_eq!(published["current_version"], 2);
    assert_eq!(published["version"]["note"], "Two developers.");
    assert_eq!(published["versions"].as_array().expect("versions").len(), 2);
    let first = ok(
        &test,
        &org,
        "template.get",
        json!({ "template": "product", "version": 1 }),
    )
    .await;
    assert_eq!(
        first["version"]["children"][0]["min_standing"], 1,
        "a version never changes"
    );

    let message = refused(
        &test,
        &org,
        "template.publish",
        json!({ "template": "product", "version": { "node": node,
            "children": [{ "key": "self", "template": "product", "version": 2,
                "min_standing": 0, "max_total": 1 }] } }),
        ErrorCode::Conflict,
    )
    .await;
    assert!(message.contains("contain itself"), "{message}");
    let mut lonely = node.clone();
    lonely["name"] = json!("Lonely");
    refused(
        &test,
        &org,
        "template.create",
        json!({ "slug": "lonely", "name": "Lonely", "version": { "node": lonely } }),
        ErrorCode::InvalidInput,
    )
    .await;
    for (operation, input) in [
        (
            "template.publish",
            json!({ "template": "gremlet", "version": { "node": node } }),
        ),
        ("template.archive", json!({ "template": "gremlet" })),
        (
            "template.create",
            json!({ "slug": "development-codex", "name": "Mine", "version": { "node": node } }),
        ),
    ] {
        refused(&test, &org, operation, input, ErrorCode::Conflict).await;
    }
    let member = as_member(&org);
    let error = call(
        &test,
        &member,
        "template.create",
        json!({ "slug": "mine", "name": "Mine", "version": { "node": node } }),
    )
    .await
    .expect_err("a member cannot author templates");
    assert_eq!(error.code, ErrorCode::Forbidden);

    let archived = ok(
        &test,
        &org,
        "template.archive",
        json!({ "template": "product" }),
    )
    .await;
    assert!(archived["archived_at"].is_string());
    let listed = ok(&test, &org, "template.list", json!({})).await;
    assert!(
        !listed["items"]
            .as_array()
            .expect("items")
            .iter()
            .any(|t| t["slug"] == "product")
    );
    let project = ok(
        &test,
        &org,
        "project.create",
        json!({ "name": "Shop", "key": "SHOP" }),
    )
    .await;
    refused(
        &test,
        &org,
        "template.instantiate_preview",
        json!({ "template": "product", "project_id": project["id"] }),
        ErrorCode::Conflict,
    )
    .await;
    ok(
        &test,
        &org,
        "template.restore",
        json!({ "template": "product" }),
    )
    .await;
    let preview = ok(
        &test,
        &org,
        "template.instantiate_preview",
        json!({ "template": "product", "project_id": project["id"] }),
    )
    .await;
    assert_eq!(preview["teams"].as_array().expect("teams").len(), 3);
    let made = ok(
        &test,
        &org,
        "template.instantiate",
        json!({ "template": "product", "project_id": project["id"], "preview_hash": preview["hash"] }),
    )
    .await;
    let product = made["teams"][0].clone();

    ok(
        &test,
        &org,
        "agent.add",
        json!({ "team_id": product["id"], "name": "Scout", "role_description": "Finds facts." }),
    )
    .await;
    let saved = ok(
        &test,
        &org,
        "template.save_team",
        json!({ "team_id": product["id"], "template": "product", "note": "With a scout." }),
    )
    .await;
    assert_eq!(saved["current_version"], 3);
    assert_eq!(saved["version"]["node"]["roster"][0]["name"], "Scout");
    assert_eq!(
        saved["version"]["children"][0]["min_standing"], 2,
        "the team's entries are kept"
    );
    let fresh = ok(
        &test,
        &org,
        "template.save_team",
        json!({ "team_id": made["teams"][1]["id"], "template": "shop-dev" }),
    )
    .await;
    assert_eq!(fresh["current_version"], 1);
    assert_eq!(fresh["source"], "authored");
    assert_eq!(fresh["version"]["node"]["harness"], "codex");

    let exported = ok(
        &test,
        &org,
        "template.export",
        json!({ "template": "product" }),
    )
    .await;
    assert_eq!(exported["file_name"], "product-v3.gremlet-template.json");
    let slugs: Vec<&str> = exported["file"]["templates"]
        .as_array()
        .expect("templates")
        .iter()
        .map(|t| t["slug"].as_str().expect("slug"))
        .collect();
    assert_eq!(slugs, ["product", "development-codex"]);
    let other = test.organization("other", "OTH").await;
    let preview = ok(
        &test,
        &other,
        "template.import_preview",
        json!({ "file": exported["file"] }),
    )
    .await;
    assert_eq!(preview["conflicts"], json!([]));
    assert_eq!(
        preview["versions"],
        json!([
            { "template": "development-codex", "version": 1, "action": "skip" },
            { "template": "product", "version": 3, "action": "add" }
        ])
    );
    let imported = ok(
        &test,
        &other,
        "template.import_apply",
        json!({ "file": exported["file"], "preview_hash": preview["hash"] }),
    )
    .await;
    let product = imported["templates"]
        .as_array()
        .expect("templates")
        .iter()
        .find(|t| t["slug"] == "product")
        .expect("product");
    assert_eq!(product["source"], "imported");
    assert_eq!(product["current_version"], 3);
}

/// A grant is limited by its capability group alone, so a template cannot carry a scope either,
/// and a scope an earlier version stored in one is dropped when a team is hired from it.
#[tokio::test]
async fn a_template_carries_no_grant_scope_and_a_stored_one_is_dropped_when_a_team_is_hired() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let org = test.organization("acme", "ACM").await;
    let project = ok(
        &test,
        &org,
        "project.create",
        json!({ "name": "Gremlet", "key": "GRM" }),
    )
    .await;
    let scoped = json!({ "name": "Scoped", "harness": "claude_code",
        "grants": [{ "capability": "projects.manage", "scope": "work" }],
        "lead": { "name": "Wren" } });
    let message = refused(
        &test,
        &org,
        "template.create",
        json!({ "slug": "scoped", "name": "Scoped", "version": { "node": scoped } }),
        ErrorCode::InvalidInput,
    )
    .await;
    assert!(message.contains("capability group alone"), "{message}");

    let clean = json!({ "name": "Scoped", "harness": "claude_code",
        "grants": [{ "capability": "projects.manage" }],
        "lead": { "name": "Wren" } });
    ok(
        &test,
        &org,
        "template.create",
        json!({ "slug": "scoped", "name": "Scoped", "version": { "node": clean } }),
    )
    .await;
    sqlx::query(
        "UPDATE team_template_version SET node = jsonb_set(node, '{grants,0,scope}', '\"work\"') \
         WHERE org_id = $1 AND template_id IN (SELECT id FROM team_template WHERE org_id = $1 AND slug = 'scoped')",
    )
    .bind(org.id.uuid())
    .execute(test.database().pool())
    .await
    .unwrap();
    let preview = ok(
        &test,
        &org,
        "template.instantiate_preview",
        json!({ "template": "scoped", "project_id": project["id"] }),
    )
    .await;
    let made = ok(
        &test,
        &org,
        "template.instantiate",
        json!({ "template": "scoped", "project_id": project["id"], "preview_hash": preview["hash"] }),
    )
    .await;
    assert_eq!(
        made["teams"][0]["grants"],
        json!([{ "capability": "projects.manage", "scope": "" }]),
        "{made}"
    );
}
