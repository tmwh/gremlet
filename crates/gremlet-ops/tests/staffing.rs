//! Staffing (architecture section 9.11; toward US-18): hiring policies that a narrower scope can
//! only tighten, budgets carved from a subtree ceiling or the project's budget, hire request
//! drafts, and the dismissal and keeping of teams hired on demand.

#![allow(clippy::unwrap_used, clippy::float_cmp)]

use gremlet_core::Error;
use gremlet_core::model::Via;
use gremlet_ops::testing::{TestOrganization, TestPlatform};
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
