//! Staffing (architecture section 9.11; toward US-18): hiring policies that a narrower scope can
//! only tighten, budgets carved from a subtree ceiling or the project's budget, hire request
//! drafts, submitting and approving hires, and the dismissal and keeping of teams hired on
//! demand, by hand or once they are idle.

#![allow(clippy::unwrap_used, clippy::float_cmp)]

use std::time::SystemTime;

use gremlet_core::Error;
use gremlet_core::id::{IssueId, MemberId, RunId, UserId, WorkerId};
use gremlet_core::model::{Harness, Role, Via};
use gremlet_core::principal::Principal;
use gremlet_core::worker::{Capabilities, HarnessInstallation, WorkerStore};
use gremlet_ops::isolation::Step;
use gremlet_ops::runs::ToolCallRequest;
use gremlet_ops::testing::{OneWorker, RecordingChannel, TestOrganization, TestPlatform};
use serde_json::{Value, json};

struct World {
    test: TestPlatform,
    org: TestOrganization,
    project: String,
}

async fn world() -> Option<World> {
    let test = TestPlatform::new().await?;
    let org = test.organization("acme", "ACME").await;
    let project = test
        .platform
        .call(
            org.principal.clone(),
            Via::Api,
            "project.create",
            json!({ "name": "Core", "key": "CORE",
                "repository": { "provider": "git", "remote_url": "https://example.test/acme/core.git",
                    "default_branch": "main" } }),
        )
        .await
        .unwrap();
    Some(World {
        project: project["id"].as_str().unwrap().to_owned(),
        test,
        org,
    })
}

impl World {
    async fn try_call(&self, name: &str, input: Value) -> Result<Value, Error> {
        self.test
            .platform
            .call(self.org.principal.clone(), Via::Api, name, input)
            .await
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        self.try_call(name, input)
            .await
            .unwrap_or_else(|error| panic!("{name}: {error}"))
    }

    async fn refused(&self, name: &str, input: Value) -> String {
        match self.try_call(name, input).await {
            Ok(value) => panic!("{name} is refused, but returned {value}"),
            Err(error) => error.to_string(),
        }
    }

    /// A team of the project: at the top, or below a parent; standing unless on demand.
    async fn team(&self, name: &str, parent: Option<&str>, on_demand: bool) -> String {
        let mut input = json!({ "project_id": self.project, "name": name, "harness": "codex",
            "lead": { "name": "Lead" },
            "origin": if on_demand { "on_demand" } else { "standing" } });
        if let Some(parent) = parent {
            input["parent_team_id"] = json!(parent);
        }
        self.call("team.create", input).await["id"]
            .as_str()
            .unwrap()
            .to_owned()
    }
}

#[tokio::test]
async fn a_narrower_hiring_policy_only_tightens_and_the_effective_one_names_its_source() {
    let Some(w) = world().await else { return };
    let manager = w.team("Management", None, false).await;
    let child = w.team("Department", Some(&manager), false).await;

    w.call(
        "hiring_policy.set",
        json!({ "mode": "automatic", "max_on_demand_teams": 3, "max_depth": 4 }),
    )
    .await;
    let refused = w
        .refused(
            "hiring_policy.set",
            json!({ "project_id": w.project, "mode": "automatic" }),
        )
        .await;
    assert!(refused.contains("no mode"), "{refused}");
    let refused = w
        .refused(
            "hiring_policy.set",
            json!({ "team_id": manager, "max_on_demand_teams": 5 }),
        )
        .await;
    assert!(refused.contains("policy_looser_than_parent"), "{refused}");
    assert!(refused.contains("max_on_demand_teams"), "{refused}");
    let policy = w
        .call(
            "hiring_policy.set",
            json!({ "team_id": manager, "mode": "propose", "max_on_demand_teams": 2,
                "max_budget_per_hire": { "runs": 10 } }),
        )
        .await;
    assert_eq!(policy["scope"], "team");
    assert_eq!(policy["scope_id"], manager.as_str());

    let refused = w
        .refused(
            "hiring_policy.set",
            json!({ "team_id": child, "mode": "automatic" }),
        )
        .await;
    assert!(
        refused.contains("policy_looser_than_parent") && refused.contains(&manager),
        "a team below is checked against the policy of every team above it: {refused}"
    );
    let refused = w
        .refused(
            "hiring_policy.set",
            json!({ "team_id": child, "max_hires_per_period": 1 }),
        )
        .await;
    assert!(refused.contains("set together"), "{refused}");
    w.call(
        "hiring_policy.set",
        json!({ "team_id": child, "max_depth": 3, "max_hires_per_period": 1,
            "hires_period": "week" }),
    )
    .await;

    let effective = w
        .call("hiring_policy.effective", json!({ "team_id": child }))
        .await;
    assert_eq!(effective["mode"]["value"], "propose");
    assert_eq!(effective["mode"]["source"]["scope_id"], manager.as_str());
    assert_eq!(effective["max_on_demand_teams"]["value"], 2);
    assert_eq!(effective["max_depth"]["value"], 3);
    assert_eq!(effective["max_depth"]["source"]["scope_id"], child.as_str());
    assert_eq!(effective["max_hires_per_period"]["value"]["count"], 1);
    assert_eq!(effective["max_budget_per_hire"]["runs"]["value"], 10.0);
    assert_eq!(
        effective["max_budget_per_hire"]["tokens"]["value"],
        Value::Null
    );
    assert_eq!(effective["idle_dismiss_after_seconds"]["value"], 86_400);
    assert_eq!(
        effective["idle_dismiss_after_seconds"]["source"],
        Value::Null
    );
    assert_eq!(effective["accepts_hires"]["value"], true);
    assert_eq!(effective["counts"]["depth"], 1);
    assert_eq!(effective["counts"]["hires_in_period"], 0);

    let listed = w
        .call("hiring_policy.list", json!({ "team_id": manager }))
        .await;
    assert_eq!(listed["items"].as_array().unwrap().len(), 1);
    let all = w.call("hiring_policy.list", json!({})).await;
    assert_eq!(all["items"].as_array().unwrap().len(), 3);
    assert_eq!(all["items"][0]["scope"], "organization");
}

#[tokio::test]
async fn a_carved_budget_stays_within_what_it_is_carved_from() {
    let Some(w) = world().await else { return };
    let manager = w.team("Management", None, false).await;
    let first = w.team("First", Some(&manager), true).await;
    let second = w.team("Second", Some(&manager), true).await;

    let ceiling = w
        .call(
            "budget.set",
            json!({ "subtree_team_id": manager, "metric": "run_seconds", "period": "week",
                "limit": 1000 }),
        )
        .await;
    assert_eq!(ceiling["scope"], "subtree");
    assert_eq!(ceiling["scope_id"], manager.as_str());

    let carved = w
        .call(
            "budget.set",
            json!({ "team_id": first, "carve": true, "metric": "run_seconds", "period": "week",
                "limit": 600 }),
        )
        .await;
    assert_eq!(carved["carved_from_budget_id"], ceiling["id"]);
    let refused = w
        .refused(
            "budget.set",
            json!({ "team_id": second, "carve": true, "metric": "run_seconds",
                "period": "week", "limit": 500 }),
        )
        .await;
    assert!(refused.contains("budget_exceeds_parent"), "{refused}");
    let raised = w
        .call(
            "budget.set",
            json!({ "team_id": first, "carve": true, "metric": "run_seconds", "period": "week",
                "limit": 900 }),
        )
        .await;
    assert_eq!(
        raised["id"], carved["id"],
        "changing a carved budget counts only its new limit"
    );
    let listed = w
        .call("budget.list", json!({ "subtree_team_id": manager }))
        .await;
    assert_eq!(listed["items"][0]["carved"]["count"], 1);
    assert_eq!(listed["items"][0]["carved"]["sum_of_limits"], 900.0);

    let refused = w
        .refused(
            "budget.set",
            json!({ "team_id": manager, "carve": true, "metric": "runs", "period": "day",
                "limit": 5 }),
        )
        .await;
    assert!(
        refused.contains("budget_exceeds_parent") && refused.contains("no runs budget"),
        "a team at the top carves from its project's budget, and there is none: {refused}"
    );
    let project_budget = w
        .call(
            "budget.set",
            json!({ "project_id": w.project, "metric": "runs", "period": "day", "limit": 8 }),
        )
        .await;
    let top = w
        .call(
            "budget.set",
            json!({ "team_id": manager, "carve": true, "metric": "runs", "period": "day",
                "limit": 5 }),
        )
        .await;
    assert_eq!(top["carved_from_budget_id"], project_budget["id"]);

    let refused = w
        .refused(
            "budget.set",
            json!({ "project_id": w.project, "carve": true, "metric": "runs", "period": "day",
                "limit": 5 }),
        )
        .await;
    assert!(refused.contains("only a team's budget"), "{refused}");
}

#[tokio::test]
async fn a_hire_draft_is_one_request_per_entry_and_issue_until_it_is_withdrawn() {
    let Some(w) = world().await else { return };
    let manager = w.team("Management", None, false).await;
    w.call(
        "hiring_policy.set",
        json!({ "team_id": manager, "max_budget_per_hire": { "runs": 10 } }),
    )
    .await;
    let issue = w
        .call(
            "issue.create",
            json!({ "title": "Two things at once", "assignee_team_id": manager,
                "project_id": w.project }),
        )
        .await;

    let draft = json!({ "team_id": manager, "child_key": "development", "issue": issue["id"],
        "budgets": [{ "metric": "runs", "period": "day", "limit": 10 }] });
    let hire = w.call("hire.draft", draft.clone()).await;
    assert_eq!(hire["state"], "draft");
    assert_eq!(hire["managing_team_id"], manager.as_str());
    assert_eq!(hire["issue_id"], issue["id"]);
    let again = w.call("hire.draft", draft).await;
    assert_eq!(
        again["id"], hire["id"],
        "a retried draft is the same request"
    );

    let refused = w
        .refused(
            "hire.draft",
            json!({ "team_id": manager, "child_key": "development",
                "budgets": [{ "metric": "runs", "period": "day", "limit": 20 }] }),
        )
        .await;
    assert!(refused.contains("over_max_budget_per_hire"), "{refused}");
    let refused = w
        .refused(
            "hire.draft",
            json!({ "team_id": manager, "child_key": "Not A Key" }),
        )
        .await;
    assert!(refused.contains("child_key"), "{refused}");
    let refused = w
        .refused("hire.draft", json!({ "child_key": "development" }))
        .await;
    assert!(
        refused.contains("team_id"),
        "a person names the managing team: {refused}"
    );

    let updated = w
        .call(
            "hire.update",
            json!({ "hire_request_id": hire["id"], "issue": null,
                "budgets": [{ "metric": "runs", "period": "day", "limit": 4 }] }),
        )
        .await;
    assert_eq!(updated["issue_id"], Value::Null);
    assert_eq!(updated["budgets"][0]["limit"], 4.0);

    let withdrawn = w
        .call("hire.withdraw", json!({ "hire_request_id": hire["id"] }))
        .await;
    assert_eq!(withdrawn["state"], "withdrawn");
    let again = w
        .call("hire.withdraw", json!({ "hire_request_id": hire["id"] }))
        .await;
    assert_eq!(again["state"], "withdrawn");
    let refused = w
        .refused(
            "hire.update",
            json!({ "hire_request_id": hire["id"], "budgets": [] }),
        )
        .await;
    assert!(refused.contains("only a draft changes"), "{refused}");

    let read = w
        .call("hire.get", json!({ "hire_request_id": hire["id"] }))
        .await;
    assert_eq!(read["state"], "withdrawn");
    let listed = w
        .call(
            "hire.list",
            json!({ "team_id": manager, "state": "withdrawn" }),
        )
        .await;
    assert_eq!(listed["items"].as_array().unwrap().len(), 1);
    let drafts = w
        .call("hire.list", json!({ "team_id": manager, "state": "draft" }))
        .await;
    assert!(drafts["items"].as_array().unwrap().is_empty());

    let without_issue = json!({ "team_id": manager, "child_key": "development" });
    let first = w.call("hire.draft", without_issue.clone()).await;
    w.call("hire.withdraw", json!({ "hire_request_id": first["id"] }))
        .await;
    let next = w.call("hire.draft", without_issue.clone()).await;
    assert_ne!(
        next["id"], first["id"],
        "a withdrawn hire is not drafted again"
    );
    let retried = w.call("hire.draft", without_issue).await;
    assert_eq!(retried["id"], next["id"], "an open draft is");
    w.call("hire.withdraw", json!({ "hire_request_id": next["id"] }))
        .await;
}

#[tokio::test]
async fn a_team_hired_on_demand_is_dismissed_with_its_subtree_and_returns_its_budget() {
    let Some(w) = world().await else { return };
    let manager = w.team("Management", None, false).await;
    let hired = w.team("Hired", Some(&manager), true).await;
    let below = w.team("Hired below", Some(&hired), true).await;
    let blocked = w.team("Blocked", Some(&manager), true).await;
    let standing = w.team("Standing", Some(&blocked), false).await;
    let busy = w.team("Busy", Some(&manager), true).await;

    let ceiling = w
        .call(
            "budget.set",
            json!({ "subtree_team_id": manager, "metric": "tokens", "period": "month",
                "limit": 1000 }),
        )
        .await;
    let carved = w
        .call(
            "budget.set",
            json!({ "team_id": hired, "carve": true, "metric": "tokens", "period": "month",
                "limit": 400 }),
        )
        .await;

    let refused = w
        .refused("team.dismiss", json!({ "team_id": manager }))
        .await;
    assert!(
        refused.contains("standing team is not dismissed"),
        "{refused}"
    );
    let refused = w
        .refused("team.dismiss", json!({ "team_id": blocked }))
        .await;
    assert!(
        refused.contains("standing_below") && refused.contains(&standing),
        "{refused}"
    );
    w.call(
        "issue.create",
        json!({ "title": "Still open", "assignee_team_id": busy, "project_id": w.project }),
    )
    .await;
    let refused = w.refused("team.dismiss", json!({ "team_id": busy })).await;
    assert!(
        refused.contains("team_busy") && refused.contains("1 open issues"),
        "{refused}"
    );

    let dismissal = w.call("team.dismiss", json!({ "team_id": hired })).await;
    assert_eq!(dismissal["dismissed"], json!([hired, below]));
    assert_eq!(dismissal["budgets_returned"], json!([carved["id"]]));
    let team = w.call("team.get", json!({ "team_id": hired })).await;
    assert!(team["dismissed_at"].is_string());
    assert!(team["archived_at"].is_string());
    let listed = w
        .call("budget.list", json!({ "subtree_team_id": manager }))
        .await;
    assert_eq!(listed["items"][0]["id"], ceiling["id"]);
    assert_eq!(listed["items"][0]["carved"]["count"], 0);

    let kept = w.call("team.keep", json!({ "team_id": busy })).await;
    assert_eq!(kept["origin"], "standing");
    let refused = w.refused("team.keep", json!({ "team_id": busy })).await;
    assert!(refused.contains("only a team hired on demand"), "{refused}");
    let refused = w.refused("team.keep", json!({ "team_id": hired })).await;
    assert!(refused.contains("only a team hired on demand"), "{refused}");
}

#[tokio::test]
async fn us_18_2_a_submitted_hire_is_checked_and_a_team_a_person_hires_is_standing() {
    let Some(w) = world().await else { return };
    let project = w
        .call(
            "project.create",
            json!({ "name": "Linux", "key": "LNX", "default_pool": "linux" }),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let node = |name: &str| {
        json!({ "name": name, "harness": "codex", "repo_access": "write",
            "lead": { "name": "Lead" } })
    };
    w.call(
        "template.create",
        json!({ "slug": "dev-codex", "name": "Development", "version": { "node": node("Development") } }),
    )
    .await;
    w.call(
        "template.create",
        json!({ "slug": "manager", "name": "Management", "version": { "node": node("Management"),
            "children": [{ "key": "dev", "template": "dev-codex", "version": 1,
                "min_standing": 0, "max_total": 2 }] } }),
    )
    .await;
    let placement = json!({ "template": "manager", "project_id": project });
    let preview = w
        .call("template.instantiate_preview", placement.clone())
        .await;
    let mut instantiate = placement.clone();
    instantiate["preview_hash"] = preview["hash"].clone();
    let made = w.call("template.instantiate", instantiate).await;
    let manager = made["teams"][0]["id"].as_str().unwrap().to_owned();
    w.call("hiring_policy.set", json!({ "mode": "automatic" }))
        .await;
    let ceiling = w
        .call(
            "budget.set",
            json!({ "subtree_team_id": manager, "metric": "runs", "period": "day", "limit": 10 }),
        )
        .await;
    let issue = |title: &'static str| {
        let w = &w;
        let manager = manager.clone();
        let project = project.clone();
        async move {
            w.call(
                "issue.create",
                json!({ "title": title, "assignee_team_id": manager, "project_id": project }),
            )
            .await["id"]
                .as_str()
                .unwrap()
                .to_owned()
        }
    };
    let submit = |issue: String, key: &'static str| {
        let w = &w;
        let manager = manager.clone();
        async move {
            let draft = w
                .call(
                    "hire.draft",
                    json!({ "team_id": manager, "child_key": key, "issue": issue,
                        "budgets": [{ "metric": "runs", "period": "day", "limit": 4 }] }),
                )
                .await;
            w.call("hire.submit", json!({ "hire_request_id": draft["id"] }))
                .await
        }
    };

    let unknown_issue = issue("Unknown entry").await;
    let unknown = submit(unknown_issue.clone(), "design").await;
    assert_eq!(unknown["state"], "denied");
    assert_eq!(unknown["refusal"]["code"], "no_child_entry");
    let redraft = w
        .call(
            "hire.draft",
            json!({ "team_id": manager, "child_key": "design", "issue": unknown_issue }),
        )
        .await;
    assert_ne!(
        redraft["id"], unknown["id"],
        "a denied hire is not drafted again"
    );
    assert_eq!(redraft["state"], "draft");
    w.call("hire.withdraw", json!({ "hire_request_id": redraft["id"] }))
        .await;

    let no_worker = submit(issue("Nobody can run it").await, "dev").await;
    assert_eq!(no_worker["state"], "denied");
    assert_eq!(
        no_worker["refusal"]["code"], "staffing_capacity",
        "{no_worker}"
    );

    w.call(
        "organization_key.set",
        json!({ "harness": "codex", "api_key": "[redacted]" }),
    )
    .await;
    let (worker, connection) = w
        .test
        .enrolled_worker(w.org.id, "builder", Some("linux"))
        .await;
    let credential = w.test.database().credential(worker).await.unwrap().unwrap();
    w.test
        .database()
        .set_capabilities(
            &credential,
            connection,
            Capabilities {
                harnesses: vec![HarnessInstallation {
                    harness: Harness::Codex,
                    version: "0.9.0".to_owned(),
                }],
                max_attempts: Some(8),
            },
            SystemTime::now(),
        )
        .await
        .unwrap();

    let first_issue = issue("Two things at once").await;
    let hired = submit(first_issue.clone(), "dev").await;
    assert_eq!(hired["state"], "ready", "{hired}");
    let redraft = w
        .call(
            "hire.draft",
            json!({ "team_id": manager, "child_key": "dev", "issue": first_issue }),
        )
        .await;
    assert_ne!(
        redraft["id"], hired["id"],
        "a ready hire is not drafted again"
    );
    assert_eq!(redraft["state"], "draft");
    w.call("hire.withdraw", json!({ "hire_request_id": redraft["id"] }))
        .await;
    assert_eq!(hired["revived"], false);
    assert_eq!(
        hired["preview"]["payer_member_id"],
        w.org.principal.member_id().to_string()
    );
    assert_eq!(
        hired["preview"]["budgets"][0]["carved_from_budget_id"],
        ceiling["id"]
    );
    assert!(
        hired["preview"]["limits"]
            .as_array()
            .unwrap()
            .iter()
            .any(|limit| limit["name"] == "max_total" && limit["count"] == 1),
        "{hired}"
    );
    let team_id = hired["created_team_id"].as_str().unwrap().to_owned();
    let team = w.call("team.get", json!({ "team_id": team_id })).await;
    assert_eq!(
        team["origin"], "standing",
        "a team a person hires is standing (ORG-10)"
    );
    assert_eq!(team["parent_team_id"], manager.as_str());
    assert_eq!(team["template"]["child_key"], "dev");
    let carved = w.call("budget.list", json!({ "team_id": team_id })).await;
    assert_eq!(carved["items"][0]["carved_from_budget_id"], ceiling["id"]);

    let free = submit(issue("While it is free").await, "dev").await;
    assert_eq!(free["state"], "denied");
    assert_eq!(free["refusal"]["code"], "free_team_exists");
    assert_eq!(free["refusal"]["team_id"], team_id.as_str());
    assert!(
        free["refusal"]["message"]
            .as_str()
            .unwrap()
            .starts_with(&format!("{} ({team_id})", team["name"].as_str().unwrap()))
    );

    let refused = w
        .refused("team.dismiss", json!({ "team_id": team_id }))
        .await;
    assert!(
        refused.contains("standing team is not dismissed"),
        "{refused}"
    );

    w.call(
        "hiring_policy.set",
        json!({ "team_id": manager, "mode": "off" }),
    )
    .await;
    let off = submit(issue("Not now").await, "dev").await;
    assert_eq!(off["state"], "denied");
    assert_eq!(off["refusal"]["code"], "staffing_off");
}

/// US-18.1: with the first development team busy, the management team hires a second one
/// automatically, inside its policy and with no approval; the new team takes its template's name
/// and key with the next number, carves its budget from the manager's, and runs on Codex.
#[tokio::test]
async fn us_18_1_a_busy_first_team_brings_an_automatic_second_hire() {
    let Some(w) = world().await else { return };
    let node = |name: &str, grants: Value| {
        json!({ "name": name, "harness": "codex", "repo_access": "write", "grants": grants,
            "lead": { "name": "Lead" } })
    };
    w.call(
        "template.create",
        json!({ "slug": "dev-codex", "name": "Development",
            "version": { "node": node("Development", json!([])) } }),
    )
    .await;
    w.call(
        "template.create",
        json!({ "slug": "manager", "name": "Management",
            "version": { "node": node("Management", json!([{ "capability": "staffing" }])),
            "children": [{ "key": "dev", "template": "dev-codex", "version": 1,
                "min_standing": 1, "max_total": 2 }] } }),
    )
    .await;
    let placement = json!({ "template": "manager", "project_id": w.project });
    let preview = w
        .call("template.instantiate_preview", placement.clone())
        .await;
    let mut instantiate = placement;
    instantiate["preview_hash"] = preview["hash"].clone();
    let made = w.call("template.instantiate", instantiate).await;
    let manager = made["teams"][0]["id"].as_str().unwrap().to_owned();
    let first = made["teams"][1]["id"].as_str().unwrap().to_owned();
    let ceiling = w
        .call(
            "budget.set",
            json!({ "subtree_team_id": manager, "metric": "runs", "period": "day", "limit": 10 }),
        )
        .await;
    w.call("hiring_policy.set", json!({ "mode": "automatic" }))
        .await;
    w.call(
        "organization_key.set",
        json!({ "harness": "codex", "api_key": "[redacted]" }),
    )
    .await;
    let (worker, connection) = w
        .test
        .enrolled_worker(w.org.id, "builder", Some("linux"))
        .await;
    let credential = w.test.database().credential(worker).await.unwrap().unwrap();
    w.test
        .database()
        .set_capabilities(
            &credential,
            connection,
            Capabilities {
                harnesses: vec![HarnessInstallation {
                    harness: Harness::Codex,
                    version: "0.9.0".to_owned(),
                }],
                max_attempts: Some(8),
            },
            SystemTime::now(),
        )
        .await
        .unwrap();

    w.call(
        "issue.create",
        json!({ "title": "The first team is busy", "assignee_team_id": first,
            "project_id": w.project }),
    )
    .await;
    let issue: IssueId = w
        .call(
            "issue.create",
            json!({ "title": "And a second thing at once", "assignee_team_id": manager,
                "project_id": w.project }),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    w.test
        .platform
        .orchestrate(w.org.id, &OneWorker(worker), w.test.platform.runs())
        .await
        .unwrap();
    let runs = w.call("run.list", json!({ "issue": issue })).await;
    let run_id: RunId = runs["items"][0]["id"].as_str().unwrap().parse().unwrap();
    let tool = |call_id: &'static str, tool: &'static str, arguments: Value| {
        let w = &w;
        async move {
            w.test
                .platform
                .route_tool_call(&ToolCallRequest {
                    org_id: w.org.id,
                    issue_id: issue,
                    run_id,
                    attempt: 1,
                    responsible_member_id: w.org.principal.member_id(),
                    call_id: call_id.to_owned(),
                    agent: "lead".to_owned(),
                    tool: tool.to_owned(),
                    arguments,
                })
                .await
                .unwrap_or_else(|error| panic!("{tool}: {error}"))
        }
    };
    let draft = tool(
        "d-1",
        "hire_draft",
        json!({ "child_key": "dev", "budgets": [{ "metric": "runs", "period": "day",
            "limit": 4 }] }),
    )
    .await;
    let hired = tool(
        "s-1",
        "hire_submit",
        json!({ "hire_request_id": draft["id"] }),
    )
    .await;
    assert_eq!(hired["state"], "ready", "{hired}");
    assert!(
        hired["approval_id"].is_null(),
        "an automatic hire within the policy needs no approval: {hired}"
    );
    let team_id = hired["created_team_id"].as_str().unwrap().to_owned();
    let team = w.call("team.get", json!({ "team_id": team_id })).await;
    assert_eq!(team["name"], "Development 2", "{team}");
    assert_eq!(team["slug"], "dev-2", "{team}");
    assert_eq!(team["harness"], "codex", "the second team runs on Codex");
    assert_eq!(team["origin"], "on_demand");
    assert_eq!(team["parent_team_id"], manager.as_str());
    let carved = w.call("budget.list", json!({ "team_id": team_id })).await;
    assert_eq!(carved["items"][0]["carved_from_budget_id"], ceiling["id"]);

    let work: IssueId = w
        .call(
            "issue.create",
            json!({ "title": "Hand this to the second team", "assignee_team_id": team_id,
                "project_id": w.project }),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    w.test
        .platform
        .orchestrate(w.org.id, &OneWorker(worker), w.test.platform.runs())
        .await
        .unwrap();
    let runs = w.call("run.list", json!({ "issue": work })).await;
    let first_run = &runs["items"][0];
    assert_eq!(first_run["team_id"], team_id.as_str(), "{runs}");
}

#[tokio::test]
async fn a_team_hire_waits_for_capacity_then_for_approval_and_runs_once_approved() {
    let Some(w) = world().await else { return };
    let worker = w.test.online_worker(&w.org).await;
    w.call(
        "organization_key.set",
        json!({ "harness": "codex", "api_key": "[redacted]" }),
    )
    .await;
    let node = |name: &str, grants: Value| {
        json!({ "name": name, "harness": "codex", "repo_access": "write", "grants": grants,
            "lead": { "name": "Lead" } })
    };
    w.call(
        "template.create",
        json!({ "slug": "dev-codex", "name": "Development",
            "version": { "node": node("Development", json!([])) } }),
    )
    .await;
    w.call(
        "template.create",
        json!({ "slug": "manager", "name": "Management",
            "version": { "node": node("Management", json!([{ "capability": "staffing" }])),
            "children": [{ "key": "dev", "template": "dev-codex", "version": 1,
                "min_standing": 0, "max_total": 2 }] } }),
    )
    .await;
    let placement = json!({ "template": "manager", "project_id": w.project });
    let preview = w
        .call("template.instantiate_preview", placement.clone())
        .await;
    let mut instantiate = placement;
    instantiate["preview_hash"] = preview["hash"].clone();
    let manager = w.call("template.instantiate", instantiate).await["teams"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let issue = w
        .call(
            "issue.create",
            json!({ "title": "Two things at once", "project_id": w.project,
                "assignee_team_id": manager }),
        )
        .await;
    w.test
        .platform
        .orchestrate(
            w.org.id,
            &OneWorker(worker.worker_id),
            w.test.platform.runs(),
        )
        .await
        .unwrap();
    let issue_id: IssueId = issue["id"].as_str().unwrap().parse().unwrap();
    let runs = w.call("run.list", json!({ "issue": issue_id })).await;
    let run_id: RunId = runs["items"][0]["id"].as_str().unwrap().parse().unwrap();
    let tool = |call_id: &'static str, tool: &'static str, arguments: Value| {
        let w = &w;
        async move {
            w.test
                .platform
                .route_tool_call(&ToolCallRequest {
                    org_id: w.org.id,
                    issue_id,
                    run_id,
                    attempt: 1,
                    responsible_member_id: w.org.principal.member_id(),
                    call_id: call_id.to_owned(),
                    agent: "lead".to_owned(),
                    tool: tool.to_owned(),
                    arguments,
                })
                .await
                .unwrap_or_else(|error| panic!("{tool}: {error}"))
        }
    };

    let draft = tool(
        "d-1",
        "hire_draft",
        json!({ "child_key": "dev", "issue": issue_id }),
    )
    .await;
    assert_eq!(draft["managing_team_id"], manager.as_str());
    assert_eq!(draft["requested_by_agent"], "lead");
    let waiting = tool(
        "s-1",
        "hire_submit",
        json!({ "hire_request_id": draft["id"] }),
    )
    .await;
    assert_eq!(waiting["state"], "pending", "{waiting}");
    let ask = w.call("ask.get", json!({ "id": waiting["ask_id"] })).await;
    assert!(
        ask["prompt"]
            .as_str()
            .unwrap()
            .starts_with("staffing_capacity:"),
        "{ask}"
    );

    let (builder, connection) = w.test.enrolled_worker(w.org.id, "builder", None).await;
    let credential = w
        .test
        .database()
        .credential(builder)
        .await
        .unwrap()
        .unwrap();
    w.test
        .database()
        .set_capabilities(
            &credential,
            connection,
            Capabilities {
                harnesses: vec![HarnessInstallation {
                    harness: Harness::Codex,
                    version: "0.9.0".to_owned(),
                }],
                max_attempts: Some(8),
            },
            SystemTime::now(),
        )
        .await
        .unwrap();
    let proposed = tool(
        "s-2",
        "hire_submit",
        json!({ "hire_request_id": draft["id"] }),
    )
    .await;
    assert_eq!(proposed["state"], "pending", "{proposed}");
    assert!(proposed["approval_id"].is_string(), "{proposed}");
    assert_eq!(proposed["preview"]["mode"], "propose");
    let teams = w
        .call("team.list", json!({ "project_id": w.project }))
        .await;
    assert_eq!(
        teams["items"].as_array().unwrap().len(),
        1,
        "nothing is hired yet"
    );

    let approved = w
        .call(
            "approval.decide",
            json!({ "id": proposed["approval_id"], "decision": "approve" }),
        )
        .await;
    assert_eq!(approved["state"], "executed", "{approved}");
    let hired = w
        .call("hire.get", json!({ "hire_request_id": draft["id"] }))
        .await;
    assert_eq!(hired["state"], "ready", "{hired}");
    let team = w
        .call("team.get", json!({ "team_id": hired["created_team_id"] }))
        .await;
    assert_eq!(team["origin"], "on_demand");
    assert_eq!(team["parent_team_id"], manager.as_str());
    assert_eq!(team["slug"], "dev");

    w.call(
        "team.dismiss",
        json!({ "team_id": hired["created_team_id"] }),
    )
    .await;
    let draft = w
        .call(
            "hire.draft",
            json!({ "team_id": manager, "child_key": "dev", "issue": issue_id }),
        )
        .await;
    let back = w
        .call("hire.submit", json!({ "hire_request_id": draft["id"] }))
        .await;
    assert_eq!(back["state"], "ready", "{back}");
    assert_eq!(back["revived"], true);
    assert_eq!(back["created_team_id"], hired["created_team_id"]);
    let team = w
        .call("team.get", json!({ "team_id": back["created_team_id"] }))
        .await;
    assert_eq!(team["archived_at"], Value::Null);
    assert_eq!(team["dismissed_at"], Value::Null);
    assert_eq!(
        team["origin"], "standing",
        "a person who brings a team back keeps it"
    );
}

/// A member of the organization besides its owner.
async fn member(w: &World, name: &str) -> Principal {
    let (user_id, member_id) = (UserId::new(), MemberId::new());
    let system = w.test.database().system();
    system
        .create_user(user_id.uuid(), &format!("{name}@example.com"), name, None)
        .await
        .unwrap();
    system
        .add_member(
            member_id.uuid(),
            w.org.id.uuid(),
            user_id.uuid(),
            Role::Member.as_str(),
        )
        .await
        .unwrap();
    Principal::Member {
        org_id: w.org.id,
        member_id,
        user_id,
        role: Role::Member,
    }
}

/// A shared worker that offers `harness`.
async fn builder(w: &World, harness: Harness) {
    let (builder, connection) = w.test.enrolled_worker(w.org.id, "builder", None).await;
    let credential = w
        .test
        .database()
        .credential(builder)
        .await
        .unwrap()
        .unwrap();
    w.test
        .database()
        .set_capabilities(
            &credential,
            connection,
            Capabilities {
                harnesses: vec![HarnessInstallation {
                    harness,
                    version: "0.9.0".to_owned(),
                }],
                max_attempts: Some(8),
            },
            SystemTime::now(),
        )
        .await
        .unwrap();
}

/// A management team made from a template whose child entries are `children`, each
/// `(key, node)` of a template of its own.
async fn manager(w: &World, children: &[(&str, Value)]) -> String {
    let mut entries = Vec::new();
    for (key, node) in children {
        w.call(
            "template.create",
            json!({ "slug": format!("{key}-template"), "name": key, "version": { "node": node } }),
        )
        .await;
        entries.push(
            json!({ "key": key, "template": format!("{key}-template"), "version": 1,
            "min_standing": 0, "max_total": 2 }),
        );
    }
    w.call(
        "template.create",
        json!({ "slug": "manager", "name": "Management",
            "version": { "node": { "name": "Management", "harness": "codex",
                "grants": [{ "capability": "staffing" }], "lead": { "name": "Lead" } },
            "children": entries } }),
    )
    .await;
    let placement = json!({ "template": "manager", "project_id": w.project });
    let preview = w
        .call("template.instantiate_preview", placement.clone())
        .await;
    let mut instantiate = placement;
    instantiate["preview_hash"] = preview["hash"].clone();
    w.call("template.instantiate", instantiate).await["teams"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn a_hire_approval_goes_to_the_policy_approver_and_a_rejection_wakes_the_team_with_the_reply()
{
    let Some(w) = world().await else { return };
    let worker = w.test.online_worker(&w.org).await;
    w.call(
        "organization_key.set",
        json!({ "harness": "codex", "api_key": "[redacted]" }),
    )
    .await;
    builder(&w, Harness::Codex).await;
    let manager = manager(
        &w,
        &[(
            "dev",
            json!({ "name": "Development", "harness": "codex", "lead": { "name": "Lead" } }),
        )],
    )
    .await;
    let approver = member(&w, "approver").await;
    w.call(
        "hiring_policy.set",
        json!({ "team_id": manager, "approver_member_id": approver.member_id() }),
    )
    .await;

    let issue = w
        .call(
            "issue.create",
            json!({ "title": "More hands", "project_id": w.project,
                "assignee_team_id": manager }),
        )
        .await;
    w.test
        .platform
        .orchestrate(
            w.org.id,
            &OneWorker(worker.worker_id),
            w.test.platform.runs(),
        )
        .await
        .unwrap();
    let issue_id: IssueId = issue["id"].as_str().unwrap().parse().unwrap();
    let runs = w.call("run.list", json!({ "issue": issue_id })).await;
    let run_id: RunId = runs["items"][0]["id"].as_str().unwrap().parse().unwrap();
    let tool = |call_id: &'static str, tool: &'static str, arguments: Value| {
        let w = &w;
        async move {
            w.test
                .platform
                .route_tool_call(&ToolCallRequest {
                    org_id: w.org.id,
                    issue_id,
                    run_id,
                    attempt: 1,
                    responsible_member_id: w.org.principal.member_id(),
                    call_id: call_id.to_owned(),
                    agent: "lead".to_owned(),
                    tool: tool.to_owned(),
                    arguments,
                })
                .await
                .unwrap_or_else(|error| panic!("{tool}: {error}"))
        }
    };
    let draft = tool(
        "d-1",
        "hire_draft",
        json!({ "child_key": "dev", "issue": issue_id }),
    )
    .await;
    let proposed = tool(
        "s-1",
        "hire_submit",
        json!({ "hire_request_id": draft["id"] }),
    )
    .await;
    assert_eq!(proposed["state"], "pending", "{proposed}");

    let approval = w
        .call("approval.get", json!({ "id": proposed["approval_id"] }))
        .await;
    assert_eq!(
        approval["decidable_by_member_id"],
        json!(approver.member_id())
    );
    assert_eq!(approval["can_decide"], false, "{approval}");
    let refused = w
        .refused(
            "approval.decide",
            json!({ "id": proposed["approval_id"], "decision": "approve" }),
        )
        .await;
    assert!(refused.contains("hiring policy's approver"), "{refused}");

    let rejected = w
        .test
        .platform
        .call(
            approver,
            Via::Api,
            "approval.decide",
            json!({ "id": proposed["approval_id"], "decision": "reject",
                "note": "Give the work to the standing team." }),
        )
        .await
        .unwrap();
    assert_eq!(rejected["state"], "rejected", "{rejected}");
    let denied = w
        .call("hire.get", json!({ "hire_request_id": draft["id"] }))
        .await;
    assert_eq!(denied["state"], "denied");
    assert_eq!(
        denied["refusal"],
        json!({ "code": "approval_rejected", "message": "Give the work to the standing team." })
    );
    let woke: Vec<Value> =
        sqlx::query_scalar("SELECT payload FROM trigger WHERE kind = 'approval_decided'")
            .fetch_all(w.test.database().pool())
            .await
            .unwrap();
    assert_eq!(woke.len(), 1, "{woke:?}");
    let detail = &woke[0]["detail"];
    assert_eq!(detail["hire_request_id"], draft["id"], "{woke:?}");
    assert_eq!(detail["child_key"], "dev");
    assert_eq!(detail["note"], "Give the work to the standing team.");
}

#[tokio::test]
async fn a_team_hired_on_demand_is_dismissed_once_idle_for_its_managing_team_policy() {
    let Some(w) = world().await else { return };
    let manager = w.team("Management", None, false).await;
    let idle = w.team("Idle", Some(&manager), true).await;
    let busy = w.team("Busy", Some(&manager), true).await;
    let patient = w.team("Patient", None, false).await;
    let waiting = w.team("Waiting", Some(&patient), true).await;
    w.call(
        "issue.create",
        json!({ "title": "Still open", "assignee_team_id": busy, "project_id": w.project }),
    )
    .await;
    w.call(
        "hiring_policy.set",
        json!({ "team_id": manager, "idle_dismiss_after_seconds": 1 }),
    )
    .await;
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;

    assert_eq!(w.test.platform.sweep_idle_teams(w.org.id).await.unwrap(), 1);
    let team = w.call("team.get", json!({ "team_id": idle })).await;
    assert!(team["dismissed_at"].is_string(), "{team}");
    for kept in [&busy, &waiting] {
        let team = w.call("team.get", json!({ "team_id": kept })).await;
        assert!(team["dismissed_at"].is_null(), "{team}");
    }
    let (via, summary): (String, String) =
        sqlx::query_as("SELECT via, summary FROM audit_event WHERE operation = 'team.dismiss'")
            .fetch_one(w.test.database().pool())
            .await
            .unwrap();
    assert_eq!(via, "system");
    assert!(
        summary.contains(&idle) && summary.contains("dismissed after 1 seconds"),
        "{summary}"
    );
    assert_eq!(w.test.platform.sweep_idle_teams(w.org.id).await.unwrap(), 0);
}

#[tokio::test]
async fn the_capacity_check_reads_the_hired_team_models_not_the_managing_team() {
    let Some(w) = world().await else { return };
    builder(&w, Harness::OhMyPi).await;
    w.call(
        "organization_key.set",
        json!({ "harness": "oh_my_pi", "provider": "openai", "api_key": "[redacted]" }),
    )
    .await;
    let pi = |model: &str| {
        json!({ "name": "Development", "harness": "oh_my_pi", "lead": { "name": "Lead",
            "model": model } })
    };
    let manager = manager(
        &w,
        &[
            ("google", pi("google/gemini-2.5-pro")),
            ("openai", pi("openai/gpt-5")),
        ],
    )
    .await;

    let submit = |key: &'static str| {
        let w = &w;
        let manager = manager.clone();
        async move {
            let draft = w
                .call(
                    "hire.draft",
                    json!({ "team_id": manager, "child_key": key }),
                )
                .await;
            w.call("hire.submit", json!({ "hire_request_id": draft["id"] }))
                .await
        }
    };
    let refused = submit("google").await;
    assert_eq!(refused["state"], "denied", "{refused}");
    assert_eq!(refused["refusal"]["code"], "staffing_capacity", "{refused}");
    let hired = submit("openai").await;
    assert_eq!(hired["state"], "ready", "{hired}");
}

#[tokio::test]
async fn a_team_above_the_top_of_its_range_is_not_kept() {
    let Some(w) = world().await else { return };
    let manager = manager(
        &w,
        &[(
            "dev",
            json!({ "name": "Development", "harness": "codex", "lead": { "name": "Lead" } }),
        )],
    )
    .await;
    let mut hired = Vec::new();
    for name in ["Core team 1", "Core team 2", "Core team 3"] {
        hired.push(w.team(name, Some(&manager), true).await);
    }
    for id in &hired {
        let id: gremlet_core::id::TeamId = id.parse().unwrap();
        sqlx::query(
            "UPDATE team SET template_child_id = (SELECT id FROM team_template_child \
             WHERE key = 'dev') WHERE id = $1",
        )
        .bind(id.uuid())
        .execute(w.test.database().pool())
        .await
        .unwrap();
    }

    let refused = w.refused("team.keep", json!({ "team_id": hired[1] })).await;
    assert!(
        refused.contains(
            "above_range: Core team 2 is above the top of its range. Management has 3 dev teams \
             and the range is up to 2. A team above the range is not kept: it stays hired on \
             demand."
        ),
        "{refused}"
    );
    let team = w.call("team.get", json!({ "team_id": hired[1] })).await;
    assert_eq!(team["origin"], "on_demand");

    w.call("team.dismiss", json!({ "team_id": hired[2] })).await;
    let kept = w.call("team.keep", json!({ "team_id": hired[1] })).await;
    assert_eq!(kept["origin"], "standing");
}

/// TMW-172: a team that fails to be dismissed is skipped; the other idle teams are dismissed,
/// the teams with work are dispatched, and the team is dismissed once it can be.
#[tokio::test]
async fn an_idle_team_that_fails_to_be_dismissed_does_not_keep_the_others() {
    let Some(w) = world().await else { return };
    let manager = w.team("Management", None, false).await;
    let broken = w.team("Idle", Some(&manager), true).await;
    let fine = w.team("Also idle", Some(&manager), true).await;
    let standing = w.team("Standing", None, false).await;
    w.call(
        "hiring_policy.set",
        json!({ "team_id": manager, "idle_dismiss_after_seconds": 1 }),
    )
    .await;
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let team: gremlet_core::id::TeamId = broken.parse().unwrap();
    w.test.platform.fail_item(Step::IdleTeams, team.uuid());
    let queued = w
        .call(
            "issue.create",
            json!({ "title": "Ship it", "assignee_team_id": standing, "project_id": w.project }),
        )
        .await;
    let channel = RecordingChannel::default();
    let pass = async || {
        w.test
            .platform
            .orchestrate(w.org.id, &OneWorker(WorkerId::new()), &channel)
            .await
            .unwrap();
    };
    let dismissed = async |team: &str| {
        w.call("team.get", json!({ "team_id": team })).await["dismissed_at"].is_string()
    };
    pass().await;
    assert!(dismissed(&fine).await);
    assert!(!dismissed(&broken).await, "the failing team is kept");
    assert_eq!(
        channel.assignments()[0].issue_id.to_string(),
        queued["id"].as_str().unwrap(),
        "dispatch ran"
    );

    w.test.platform.heal_item(Step::IdleTeams, team.uuid());
    pass().await;
    assert!(dismissed(&broken).await);
}
