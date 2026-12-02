//! Notifications and web push through the platform (NTF-1 to NTF-3, WEB-4; architecture
//! sections 8.16 and 12.3; WP-29). Story US-21; a test name carries the acceptance test of
//! docs/m1-specification.md section 4 whose platform side it checks.

#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use gremlet_core::id::{IssueId, MemberId, PushSubscriptionId, RunId, UserId};
use gremlet_core::model::{Role, Via};
use gremlet_core::principal::Principal;
use gremlet_core::worker::WorkerCredential;
use gremlet_integrations::fake_push::{BrowserKeys, FakePushService};
use gremlet_ops::runs::ToolCallRequest;
use gremlet_ops::testing::{OneWorker, TestOrganization, TestPlatform};
use gremlet_ops::{Platform, PushSettings, RunReport};
use serde_json::{Value, json};

struct World {
    test: TestPlatform,
    org: TestOrganization,
    worker: WorkerCredential,
    project: String,
    team: String,
}

async fn world(push: PushSettings) -> Option<World> {
    let test = TestPlatform::with_push(push).await?;
    let org = test.organization("acme", "ACME").await;
    let worker = test.online_worker(&org).await;
    let mut w = World {
        test,
        org,
        worker,
        project: String::new(),
        team: String::new(),
    };
    w.project = id(&w
        .ok("project.create", json!({ "name": "Core", "key": "CORE" }))
        .await);
    w.ok(
        "organization_key.set",
        json!({ "harness": "codex", "api_key": "sk-test-not-a-real-key" }),
    )
    .await;
    w.team = id(&w
        .ok(
            "team.create",
            json!({ "project_id": w.project, "name": "Development", "harness": "codex",
                "lead": { "name": "Dot" } }),
        )
        .await);
    Some(w)
}

fn id(value: &Value) -> String {
    value["id"].as_str().unwrap().to_owned()
}

struct Run {
    issue: IssueId,
    run: RunId,
}

impl World {
    fn platform(&self) -> &Platform {
        &self.test.platform
    }

    async fn call(&self, who: &Principal, name: &str, input: Value) -> Value {
        self.platform()
            .call(who.clone(), Via::Api, name, input)
            .await
            .unwrap_or_else(|error| panic!("{name}: {error}"))
    }

    async fn ok(&self, name: &str, input: Value) -> Value {
        self.call(&self.org.principal, name, input).await
    }

    async fn member(&self, name: &str) -> Principal {
        let org_id = self.org.principal.org_id();
        let (user_id, member_id) = (UserId::new(), MemberId::new());
        let system = self.test.database().system();
        system
            .create_user(user_id.uuid(), &format!("{name}@example.com"), name, None)
            .await
            .unwrap();
        system
            .add_member(member_id.uuid(), org_id.uuid(), user_id.uuid(), "member")
            .await
            .unwrap();
        Principal::Member {
            org_id,
            member_id,
            user_id,
            role: Role::Member,
        }
    }

    async fn orchestrate(&self) {
        self.platform()
            .orchestrate(
                self.org.id,
                &OneWorker(self.worker.worker_id),
                self.platform().runs(),
            )
            .await
            .unwrap();
    }

    /// An issue for the team, responsible: the owner, and the run the orchestrator starts.
    async fn run(&self, title: &str) -> Run {
        let issue = self
            .ok(
                "issue.create",
                json!({ "title": title, "project_id": self.project, "assignee_team_id": self.team }),
            )
            .await;
        self.orchestrate().await;
        let issue: IssueId = issue["id"].as_str().unwrap().parse().unwrap();
        let runs = self.ok("run.list", json!({ "issue": issue })).await;
        Run {
            issue,
            run: runs["items"][0]["id"].as_str().unwrap().parse().unwrap(),
        }
    }

    async fn tool(&self, run: &Run, call_id: &str, tool: &str, arguments: Value) -> Value {
        self.platform()
            .route_tool_call(&ToolCallRequest {
                org_id: self.org.id,
                issue_id: run.issue,
                run_id: run.run,
                attempt: 1,
                responsible_member_id: self.org.principal.member_id(),
                call_id: call_id.to_owned(),
                agent: "lead".to_owned(),
                tool: tool.to_owned(),
                arguments,
            })
            .await
            .unwrap_or_else(|error| panic!("{tool}: {error}"))
    }

    async fn report(&self, run: &Run, report: RunReport) {
        self.platform()
            .report_run(self.org.id, run.run, 1, report)
            .await
            .unwrap();
    }

    async fn inbox(&self, who: &Principal, filter: &str) -> Vec<Value> {
        self.call(who, "notification.list", json!({ "filter": filter }))
            .await["items"]
            .as_array()
            .unwrap()
            .clone()
    }

    async fn count(&self, who: &Principal) -> (i64, i64) {
        let count = self.call(who, "notification.count", json!({})).await;
        (
            count["unread"].as_i64().unwrap(),
            count["action_required"].as_i64().unwrap(),
        )
    }

    /// An issue for the team that `who` is responsible for, and the run the orchestrator starts.
    async fn run_for(&self, who: &Principal, title: &str) -> Run {
        let issue = self
            .ok(
                "issue.create",
                json!({ "title": title, "project_id": self.project, "assignee_team_id": self.team }),
            )
            .await;
        self.ok(
            "issue.update",
            json!({ "issue": issue["id"], "responsible_member_id": who.member_id() }),
        )
        .await;
        self.orchestrate().await;
        let issue: IssueId = issue["id"].as_str().unwrap().parse().unwrap();
        let runs = self.ok("run.list", json!({ "issue": issue })).await;
        Run {
            issue,
            run: runs["items"][0]["id"].as_str().unwrap().parse().unwrap(),
        }
    }

    async fn updates_unread(&self, who: &Principal) -> i64 {
        self.call(who, "notification.count", json!({})).await["updates_unread"]
            .as_i64()
            .unwrap()
    }

    /// The pushes waiting to be sent, by subscription, taken so they are not sent.
    async fn take_pushes(&self) -> Vec<PushSubscriptionId> {
        let mut tenant = self
            .test
            .database()
            .begin_tenant(self.org.id.uuid())
            .await
            .unwrap();
        let taken = tenant.claim_push_deliveries(100).await.unwrap();
        tenant.commit().await.unwrap();
        taken
            .into_iter()
            .map(|delivery| PushSubscriptionId::from_uuid(delivery.subscription_id))
            .collect()
    }

    /// A subscription of `who` at `endpoint`, which may be plain http for the fake.
    async fn subscribe(
        &self,
        who: &Principal,
        endpoint: &str,
        keys: &BrowserKeys,
    ) -> PushSubscriptionId {
        let mut tenant = self
            .test
            .database()
            .begin_tenant(self.org.id.uuid())
            .await
            .unwrap();
        let row = tenant
            .upsert_push_subscription(&gremlet_db::NewPushSubscription {
                id: uuid::Uuid::now_v7(),
                member_id: who.member_id().uuid(),
                endpoint,
                p256dh: &keys.p256dh,
                auth: &keys.auth,
                device: None,
            })
            .await
            .unwrap();
        tenant.commit().await.unwrap();
        PushSubscriptionId::from_uuid(row.id)
    }

    async fn subscriptions(&self, who: &Principal) -> Vec<Value> {
        self.call(who, "push_subscription.list", json!({})).await["items"]
            .as_array()
            .unwrap()
            .clone()
    }
}

fn kinds(items: &[Value]) -> Vec<&str> {
    items
        .iter()
        .map(|item| item["kind"].as_str().unwrap())
        .collect()
}

async fn eventually<T>(what: &str, mut check: impl AsyncFnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(found) = check().await {
            return found;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// US-21.1, platform side: the inbox lists the asks and approvals the member may answer, failed
/// runs on the member's issues with the error, and mentions; each cause raises one card; read
/// state is the member's own and the same through every client; settling a cause resolves its
/// card, and opening the issue reads its cards.
#[tokio::test]
async fn us_21_1_the_inbox_lists_what_the_member_may_answer_with_read_state_per_member() {
    let Some(w) = world(PushSettings::default()).await else {
        return;
    };
    let owner = w.org.principal.clone();
    let colleague = w.member("colleague").await;

    let run = w.run("Set up the database").await;
    let question = w
        .tool(
            &run,
            "q-1",
            "ask_question",
            json!({ "prompt": "Which database?\nPostgres or SQLite." }),
        )
        .await;
    let comment = json!({ "issue": run.issue, "body": "Asked for by the team" });
    let approval = w
        .tool(
            &run,
            "a-1",
            "ask_approval",
            json!({ "summary": "Post the plan", "tool": "comment_add", "input": comment }),
        )
        .await;
    w.report(
        &run,
        RunReport::Ended {
            failure: None,
            note: None,
        },
    )
    .await;

    let failed = w.run("Migrate the data").await;
    w.report(&failed, RunReport::Running).await;
    w.report(
        &failed,
        RunReport::Ended {
            failure: Some("the harness exited with status 3".to_owned()),
            note: None,
        },
    )
    .await;

    w.call(
        &colleague,
        "comment.add",
        json!({ "issue": run.issue, "body": "Can you look at this?", "mentions": [owner.member_id()] }),
    )
    .await;
    w.call(
        &colleague,
        "comment.add",
        json!({ "issue": run.issue, "body": "A note to myself", "mentions": [colleague.member_id()] }),
    )
    .await;

    let inbox = w.inbox(&owner, "all").await;
    assert_eq!(
        kinds(&inbox),
        ["mention", "run_failed", "approval", "ask"],
        "the run that ended on the ask and the approval raises no card of its own: {inbox:#?}"
    );
    let ask = &inbox[3];
    assert_eq!(ask["title"], "Answer: Which database?");
    assert_eq!(
        ask["parts"],
        json!({ "kind": "ask", "ask": "question", "prompt": "Which database?" })
    );
    assert_eq!(
        ask["reference"],
        json!({ "kind": "ask", "id": question["id"] })
    );
    assert_eq!(ask["team_id"], json!(w.team));
    assert_eq!(ask["excerpt"], "Which database?\nPostgres or SQLite.");
    assert_eq!(ask["action_required"], true);
    assert_eq!(ask["issue"]["id"], json!(run.issue));
    assert_eq!(ask["issue"]["key"], "CORE-1");
    assert_eq!(ask["url"], "/issues?issue=CORE-1");
    assert_eq!(inbox[2]["title"], "Approve or deny: Post the plan");
    assert_eq!(
        inbox[2]["parts"],
        json!({ "kind": "approval", "summary": "Post the plan" })
    );
    assert_eq!(
        inbox[2]["reference"],
        json!({ "kind": "approval", "id": approval["approval_id"] })
    );
    assert_eq!(inbox[1]["issue"]["key"], "CORE-2");
    assert_eq!(
        inbox[1]["title"],
        "A run failed: the harness exited with status 3"
    );
    assert_eq!(
        inbox[1]["parts"],
        json!({ "kind": "run_failed", "said": "the harness exited with status 3" })
    );
    assert_eq!(
        inbox[1]["reference"],
        json!({ "kind": "run", "id": failed.run })
    );
    assert_eq!(inbox[1]["team_id"], json!(w.team));
    assert_eq!(inbox[1]["excerpt"], "the harness exited with status 3");
    assert_eq!(inbox[0]["title"], "Mentioned: Can you look at this?");
    assert_eq!(
        inbox[0]["parts"],
        json!({ "kind": "mention", "comment": "Can you look at this?" })
    );
    assert_eq!(inbox[0]["reference"]["kind"], "comment");
    assert_eq!(inbox[0]["team_id"], Value::Null, "a person mentioned");
    assert_eq!(inbox[0]["action_required"], false);
    assert!(
        w.inbox(&colleague, "all").await.is_empty(),
        "no card for mentioning yourself, and none of the owner's"
    );
    assert_eq!(w.count(&owner).await, (4, 3));
    assert_eq!(kinds(&w.inbox(&owner, "updates").await), ["mention"]);
    assert_eq!(w.updates_unread(&owner).await, 1);

    w.report(
        &run,
        RunReport::Ended {
            failure: None,
            note: None,
        },
    )
    .await;
    assert_eq!(
        w.count(&owner).await,
        (4, 3),
        "a cause reported twice keeps one card"
    );

    let marked = w
        .call(
            &owner,
            "notification.mark_read",
            json!({ "ids": [inbox[0]["id"]] }),
        )
        .await;
    assert_eq!(marked["items"][0]["id"], inbox[0]["id"]);
    assert!(marked["items"][0]["read_at"].is_string());
    let again = w
        .call(
            &owner,
            "notification.mark_read",
            json!({ "ids": [inbox[0]["id"]] }),
        )
        .await;
    assert_eq!(again["items"], json!([]), "already read: nothing changed");
    let refused = w
        .call(
            &colleague,
            "notification.mark_read",
            json!({ "ids": [inbox[1]["id"]] }),
        )
        .await;
    assert_eq!(
        refused["items"],
        json!([]),
        "another member's card is not theirs to mark"
    );
    assert_eq!(w.count(&owner).await, (3, 3));
    assert_eq!(w.updates_unread(&owner).await, 0);
    let unread = w.inbox(&owner, "unread").await;
    assert_eq!(kinds(&unread), ["run_failed", "approval", "ask"]);

    w.ok(
        "ask.answer",
        json!({ "id": question["id"], "text": "Postgres" }),
    )
    .await;
    w.ok(
        "approval.decide",
        json!({ "id": approval["approval_id"], "decision": "reject" }),
    )
    .await;
    let open = w.inbox(&owner, "action_required").await;
    assert_eq!(kinds(&open), ["run_failed"]);
    let all = w.inbox(&owner, "all").await;
    assert!(
        all[3]["resolved_at"].is_string(),
        "the answered ask is resolved"
    );
    assert_eq!(all[3]["resolved_by_member_id"], json!(owner.member_id()));
    assert_eq!(all[3]["resolved_by_team_id"], Value::Null);
    assert_eq!(all[3]["moved_to_member_id"], Value::Null);
    assert!(all[3]["read_at"].is_null(), "resolving does not read it");
    assert_eq!(
        kinds(&w.inbox(&owner, "updates").await),
        ["mention", "approval", "ask"],
        "settled cards join the ones that ask nothing"
    );
    assert_eq!(w.updates_unread(&owner).await, 2);

    w.ok("issue.mark_read", json!({ "issue": run.issue })).await;
    assert_eq!(
        kinds(&w.inbox(&owner, "unread").await),
        ["run_failed"],
        "opening CORE-1 read its cards"
    );
    let all_read = w.ok("notification.mark_all_read", json!({})).await;
    assert_eq!(all_read["updated"], 1);
    assert_eq!(w.count(&owner).await, (0, 1));

    let page = w.ok("notification.list", json!({ "limit": 2 })).await;
    assert_eq!(page["items"].as_array().unwrap().len(), 2);
    let next = w
        .ok(
            "notification.list",
            json!({ "limit": 2, "cursor": page["next_cursor"] }),
        )
        .await;
    assert_eq!(next["items"][0]["id"], all[2]["id"]);
    w.test.drop().await;
}

/// A card shows what its issue holds, so a member gets cards only about issues they may read:
/// a project turned private takes its cards out of a member's inbox, badge, and pushes, and
/// nothing is raised for them while it stays private, not even an agent's mention.
#[tokio::test]
async fn a_member_gets_no_card_about_an_issue_they_may_not_read() {
    let Some(w) = world(PushSettings::default()).await else {
        return;
    };
    let mia = w.member("mia").await;
    let phone = w
        .subscribe(&mia, "http://push.invalid/mia", &BrowserKeys::new())
        .await;

    let failed = w.run_for(&mia, "Price the offer").await;
    w.report(&failed, RunReport::Running).await;
    w.report(
        &failed,
        RunReport::Ended {
            failure: Some("offer price 41.5M rejected by the board".to_owned()),
            note: None,
        },
    )
    .await;
    let asked = w.run_for(&mia, "Draft the letter").await;
    w.tool(
        &asked,
        "q-1",
        "ask_question",
        json!({ "prompt": "Which tone for the board?" }),
    )
    .await;
    w.report(
        &asked,
        RunReport::Ended {
            failure: None,
            note: None,
        },
    )
    .await;
    let owners = w.run("Write the board memo").await;
    w.tool(
        &owners,
        "c-1",
        "comment_add",
        json!({ "issue": owners.issue, "body": "Mia, the board wants 41.5M", "mentions": [mia.member_id()] }),
    )
    .await;
    let before = kinds(&w.inbox(&mia, "all").await)
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    assert!(before.contains(&"run_failed".to_owned()), "{before:?}");
    assert!(before.contains(&"ask".to_owned()), "{before:?}");
    assert!(before.contains(&"mention".to_owned()), "{before:?}");

    w.ok(
        "project.update",
        json!({ "project_id": w.project, "visibility": "private" }),
    )
    .await;
    assert!(
        w.inbox(&mia, "all").await.is_empty(),
        "the issues are private"
    );
    assert_eq!(w.count(&mia).await, (0, 0), "and so is the badge");
    assert!(
        !w.take_pushes().await.contains(&phone),
        "nothing about them reaches mia's phone"
    );
    let marked = w.call(&mia, "notification.mark_all_read", json!({})).await;
    assert_eq!(marked["updated"], 0, "nor is anything marked for her");
    w.tool(
        &owners,
        "c-2",
        "comment_add",
        json!({ "issue": owners.issue, "body": "Mia, it is 42M now", "mentions": [mia.member_id()] }),
    )
    .await;

    w.ok(
        "project.update",
        json!({ "project_id": w.project, "visibility": "organization" }),
    )
    .await;
    let after = kinds(&w.inbox(&mia, "all").await)
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    assert_eq!(
        after, before,
        "the cards come back with the access, and none was raised while the project was private"
    );
    w.test.drop().await;
}

/// A push endpoint is the push service's: one at a loopback, private, link-local, or reserved
/// address is refused, however it is written; a member registers at most 30; and an endpoint
/// another member registers again leaves the first member's devices, which they see.
#[tokio::test]
async fn push_endpoints_are_push_services_and_one_members_each() {
    let Some(w) = world(PushSettings::default()).await else {
        return;
    };
    let colleague = w.member("colleague").await;
    let keys = BrowserKeys::new();
    use base64::Engine as _;
    let b64 = |bytes: &[u8]| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
    let at = |endpoint: &str| {
        json!({ "endpoint": endpoint,
            "keys": { "p256dh": b64(&keys.p256dh), "auth": b64(&keys.auth) } })
    };
    for endpoint in [
        "https://127.0.0.1:5432/x",
        "https://169.254.169.254/latest/meta-data",
        "https://[::ffff:10.0.0.1]/push",
        "https://[fec0::1]/push",
        "https://2130706433/push",
        "https://localhost/push",
        "https://LOCALHOST./push",
    ] {
        let error = w
            .platform()
            .call(
                w.org.principal.clone(),
                Via::Api,
                "push_subscription.create",
                at(endpoint),
            )
            .await
            .expect_err(endpoint);
        assert_eq!(
            error.code,
            gremlet_core::ErrorCode::InvalidInput,
            "{endpoint}"
        );
        assert!(error.to_string().contains("address"), "{endpoint}: {error}");
    }

    let shared = w
        .call(
            &colleague,
            "push_subscription.create",
            at("https://push.example.net/push/shared"),
        )
        .await;
    let mine = w
        .ok(
            "push_subscription.create",
            at("https://push.example.net/push/shared"),
        )
        .await;
    assert_ne!(mine["id"], shared["id"], "a new subscription, the owner's");
    assert!(
        w.subscriptions(&colleague).await.is_empty(),
        "it left the colleague's devices"
    );
    let shared_id: PushSubscriptionId = shared["id"].as_str().unwrap().parse().unwrap();
    let told: Vec<String> = sqlx::query_scalar(
        "SELECT audience FROM change_event
         WHERE entity_type = 'push_subscription' AND operation = 'deleted' AND entity_id = $1",
    )
    .bind(shared_id.uuid())
    .fetch_all(w.test.database().pool())
    .await
    .unwrap();
    assert_eq!(
        told,
        [format!("member:{}", colleague.member_id())],
        "the colleague's devices list is told"
    );

    for n in 1..30 {
        w.ok(
            "push_subscription.create",
            at(&format!("https://push.example.net/push/{n}")),
        )
        .await;
    }
    let error = w
        .platform()
        .call(
            w.org.principal.clone(),
            Via::Api,
            "push_subscription.create",
            at("https://push.example.net/push/31"),
        )
        .await
        .expect_err("over the cap");
    assert_eq!(error.code, gremlet_core::ErrorCode::Conflict, "{error}");
    w.ok(
        "push_subscription.create",
        at("https://push.example.net/push/1"),
    )
    .await;

    let registrations = (0..60).map(|n| {
        w.platform().call(
            colleague.clone(),
            Via::Api,
            "push_subscription.create",
            at(&format!("https://push.example.net/push/race-{n}")),
        )
    });
    let accepted = futures_util::future::join_all(registrations)
        .await
        .into_iter()
        .filter(Result::is_ok)
        .count();
    assert_eq!(accepted, 30, "registrations at once still stop at the cap");
    assert_eq!(w.subscriptions(&colleague).await.len(), 30);
    w.test.drop().await;
}

/// An endpoint stored before the rules, or a name that rebinds to a private address after it was
/// registered, is refused when the instance connects, however the name is written: the client
/// connects only to addresses the rules allow, whatever name it asks about.
#[tokio::test]
async fn a_push_never_connects_to_a_private_address() {
    let Some(w) = world(PushSettings::default()).await else {
        return;
    };
    let push = FakePushService::start().await;
    let port = push.endpoint("x");
    let port = port
        .trim_start_matches("http://127.0.0.1:")
        .trim_end_matches("/x");
    let owner = w.org.principal.clone();
    let keys = BrowserKeys::new();
    for host in [
        "127.0.0.1",
        "localhost",
        "localhost.",
        "LocalHost.",
        "ⓛocalhost",
    ] {
        w.subscribe(&owner, &format!("http://{host}:{port}/{host}"), &keys)
            .await;
    }
    let run = w.run("Set up the database").await;
    w.tool(
        &run,
        "q-1",
        "ask_question",
        json!({ "prompt": "Which database?" }),
    )
    .await;
    w.orchestrate().await;
    let failed = eventually("every push refused", async || {
        let subscriptions = w.subscriptions(&owner).await;
        subscriptions
            .iter()
            .all(|subscription| subscription["failed_count"] == 1)
            .then_some(subscriptions)
    })
    .await;
    assert_eq!(failed.len(), 5);
    assert!(push.received().is_empty(), "nothing reached the address");
    w.test.drop().await;
}

/// US-21.1, platform side: someone else becomes responsible for the issue after the ask was
/// raised. The open cards go with the issue: settled for the earlier member, raised for the new
/// one, who is the one person who answers; nobody is pushed about a change they made.
#[tokio::test]
async fn us_21_1_the_open_cards_follow_the_issue_to_its_new_responsible_member() {
    let Some(w) = world(PushSettings::default()).await else {
        return;
    };
    let owner = w.org.principal.clone();
    let colleague = w.member("colleague").await;

    let run = w.run("Set up the database").await;
    let question = w
        .tool(
            &run,
            "q-1",
            "ask_question",
            json!({ "prompt": "Which database?" }),
        )
        .await;
    w.report(
        &run,
        RunReport::Ended {
            failure: None,
            note: None,
        },
    )
    .await;
    let raised = w.inbox(&owner, "action_required").await;
    assert_eq!(kinds(&raised), ["ask"], "one card for one decision");
    let phone = w
        .subscribe(&colleague, "http://push.invalid/phone", &BrowserKeys::new())
        .await;
    w.subscribe(&owner, "http://push.invalid/laptop", &BrowserKeys::new())
        .await;

    w.ok(
        "issue.update",
        json!({ "issue": run.issue, "responsible_member_id": colleague.member_id() }),
    )
    .await;
    assert_eq!(w.count(&owner).await, (1, 0), "nothing needs the owner now");
    let moved = &w.inbox(&owner, "updates").await[0];
    assert_eq!(moved["id"], raised[0]["id"]);
    assert!(moved["resolved_at"].is_string());
    assert_eq!(moved["resolved_by_member_id"], json!(owner.member_id()));
    assert_eq!(moved["moved_to_member_id"], json!(colleague.member_id()));
    let taken = w.inbox(&colleague, "action_required").await;
    assert_eq!(kinds(&taken), ["ask"]);
    assert_ne!(taken[0]["id"], raised[0]["id"]);
    for field in ["reference", "parts", "team_id", "title", "excerpt", "issue"] {
        assert_eq!(taken[0][field], raised[0][field], "{field}");
    }
    assert_eq!(w.count(&colleague).await, (1, 1));
    assert_eq!(
        w.take_pushes().await,
        [phone],
        "the new responsible member is pushed"
    );

    w.ok(
        "issue.update",
        json!({ "issue": run.issue, "responsible_member_id": owner.member_id() }),
    )
    .await;
    assert_eq!(w.count(&colleague).await, (1, 0));
    let back = w.inbox(&owner, "action_required").await;
    assert_eq!(kinds(&back), ["ask"], "the owner took the issue back");
    assert!(back[0]["read_at"].is_null());
    assert!(
        w.take_pushes().await.is_empty(),
        "no push for the one who made the change"
    );

    w.ok(
        "ask.answer",
        json!({ "id": question["id"], "text": "Postgres" }),
    )
    .await;
    assert_eq!(w.count(&owner).await.1, 0);
    assert_eq!(w.count(&colleague).await.1, 0);
    w.test.drop().await;
}

/// A deliverable a team submits asks the responsible member for a review until someone reviews
/// it, and a review by someone else tells the responsible member what was decided.
#[tokio::test]
async fn a_deliverable_asks_for_a_review_and_tells_the_responsible_member_the_decision() {
    let Some(w) = world(PushSettings::default()).await else {
        return;
    };
    let owner = w.org.principal.clone();
    let reviewer = w.member("reviewer").await;
    let run = w.run("Write the release notes").await;
    let deliverable = w
        .tool(
            &run,
            "d-1",
            "deliverable_submit",
            json!({ "issue": run.issue, "kind": "link", "title": "Release notes",
                "url": "https://example.com/notes", "note": "Covers 0.2" }),
        )
        .await;
    let open = w.inbox(&owner, "action_required").await;
    assert_eq!(kinds(&open), ["review_requested"]);
    assert_eq!(open[0]["title"], "Review: Release notes");
    assert_eq!(open[0]["excerpt"], "Covers 0.2");

    w.call(
        &reviewer,
        "deliverable.review",
        json!({ "id": deliverable["id"], "decision": "request_changes",
            "body": "Cover the retry limit too." }),
    )
    .await;
    assert!(w.inbox(&owner, "action_required").await.is_empty());
    let inbox = w.inbox(&owner, "all").await;
    assert_eq!(kinds(&inbox), ["review_decided", "review_requested"]);
    assert_eq!(inbox[0]["title"], "Changes requested: Release notes");
    assert_eq!(inbox[0]["excerpt"], "Cover the retry limit too.");
    assert!(w.inbox(&reviewer, "all").await.is_empty());
    w.test.drop().await;
}

/// A failed run's card stays open until a later run of its issue starts, and a worker that
/// refuses to start a run raises a card the run's start resolves.
#[tokio::test]
async fn a_later_run_of_the_issue_resolves_its_run_cards() {
    let Some(w) = world(PushSettings::default()).await else {
        return;
    };
    let owner = w.org.principal.clone();
    let failed = w.run("Migrate the data").await;
    w.report(&failed, RunReport::Running).await;
    w.report(
        &failed,
        RunReport::Ended {
            failure: Some("out of memory".to_owned()),
            note: None,
        },
    )
    .await;
    assert_eq!(
        kinds(&w.inbox(&owner, "action_required").await),
        ["run_failed"]
    );

    w.ok(
        "comment.add",
        json!({ "issue": failed.issue, "body": "Try again with less data" }),
    )
    .await;
    w.orchestrate().await;
    let runs = w.ok("run.list", json!({ "issue": failed.issue })).await;
    let retry = Run {
        issue: failed.issue,
        run: runs["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|run| run["id"] != json!(failed.run))
            .expect("a second run")["id"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap(),
    };
    w.report(
        &retry,
        RunReport::Refused {
            reason: gremlet_core::model::RunBlockedReason::DiskPressure,
        },
    )
    .await;
    let open = w.inbox(&owner, "action_required").await;
    assert_eq!(kinds(&open), ["assignment_refused", "run_failed"]);
    assert_eq!(
        open[0]["title"],
        "A worker refused to start the run: disk pressure"
    );

    w.orchestrate().await;
    let placed = w.ok("run.get", json!({ "run_id": retry.run })).await;
    assert_eq!(placed["state"], "starting", "{placed}");
    let attempt = u32::try_from(placed["attempt"].as_u64().unwrap()).unwrap();
    w.platform()
        .report_run(w.org.id, retry.run, attempt, RunReport::Running)
        .await
        .unwrap();
    assert!(
        w.inbox(&owner, "action_required").await.is_empty(),
        "the run started: the refusal and the earlier failure are settled"
    );
    w.test.drop().await;
}

/// US-21.2, platform side: a member's push rules choose what pushes; a push reaches the
/// subscribed browser's push service encrypted to its keys and signed with the instance's VAPID
/// key, carrying the kind, the issue's key, the title, and the issue's path; a subscription the
/// push service no longer knows is deleted, and a failing one backs off.
#[tokio::test]
async fn us_21_2_an_ask_pushes_the_issue_to_the_subscribed_browser() {
    let Some(w) = world(PushSettings {
        subject: "https://gremlet.example.test".to_owned(),
        timeout: Duration::from_secs(5),
        allow_private: true,
    })
    .await
    else {
        return;
    };
    let push = FakePushService::start().await;
    let owner = w.org.principal.clone();
    let colleague = w.member("colleague").await;
    let public_key = w.ok("push.public_key", json!({})).await["public_key"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        w.ok("push.public_key", json!({})).await["public_key"],
        public_key
    );

    let phone = BrowserKeys::new();
    let laptop = BrowserKeys::new();
    w.subscribe(&owner, &push.endpoint("phone"), &phone).await;
    let stale = w
        .subscribe(&owner, &push.endpoint("gone"), &BrowserKeys::new())
        .await;
    let failing = w.subscribe(&owner, &push.endpoint("fail"), &laptop).await;

    let run = w.run("Set up the database").await;
    w.tool(
        &run,
        "q-1",
        "ask_question",
        json!({ "prompt": "Which database?" }),
    )
    .await;
    w.orchestrate().await;
    let received = eventually("three pushes", async || {
        let received = push.received();
        (received.len() == 3).then_some(received)
    })
    .await;
    let to_phone = received.iter().find(|push| push.path == "phone").unwrap();
    let header = |name: &str| to_phone.headers[name].to_str().unwrap().to_owned();
    assert_eq!(header("content-encoding"), "aes128gcm");
    assert_eq!(header("urgency"), "high");
    assert_eq!(header("ttl"), "86400");
    let authorization = header("authorization");
    assert!(authorization.starts_with("vapid t="), "{authorization}");
    assert!(
        authorization.ends_with(&format!(", k={public_key}")),
        "{authorization}"
    );
    let payload: Value = serde_json::from_slice(&phone.open(&to_phone.body).unwrap()).unwrap();
    assert_eq!(
        payload,
        json!({ "kind": "ask", "issue": "CORE-1", "title": "Answer: Which database?",
            "url": "/issues?issue=CORE-1" })
    );

    let subscriptions = eventually("the answers recorded", async || {
        let subscriptions = w.subscriptions(&owner).await;
        (subscriptions.len() == 2).then_some(subscriptions)
    })
    .await;
    assert!(
        subscriptions
            .iter()
            .all(|subscription| subscription["id"] != json!(stale)),
        "the subscription the push service no longer knows is deleted"
    );
    let failed = subscriptions
        .iter()
        .find(|subscription| subscription["id"] == json!(failing))
        .unwrap();
    assert_eq!(failed["failed_count"], 1);
    let delivered = subscriptions
        .iter()
        .find(|subscription| subscription["id"] != json!(failing))
        .unwrap();
    assert!(delivered["last_success_at"].is_string());

    w.call(
        &colleague,
        "comment.add",
        json!({ "issue": run.issue, "body": "A mention", "mentions": [owner.member_id()] }),
    )
    .await;
    w.orchestrate().await;
    let rules = w.ok("notification_rules.get", json!({})).await;
    assert_eq!(rules["default"], true);
    assert!(
        !rules["push_kinds"]
            .as_array()
            .unwrap()
            .contains(&json!("mention"))
    );
    let rules = w
        .ok(
            "notification_rules.update",
            json!({ "push_kinds": ["mention", "mention"] }),
        )
        .await;
    assert_eq!(rules["push_kinds"], json!(["mention"]));
    w.call(
        &colleague,
        "comment.add",
        json!({ "issue": run.issue, "body": "Another mention", "mentions": [owner.member_id()] }),
    )
    .await;
    w.report(
        &run,
        RunReport::Ended {
            failure: None,
            note: None,
        },
    )
    .await;
    w.orchestrate().await;
    eventually("the mention's push", async || {
        let received = push.received();
        received
            .iter()
            .any(|push| push.path == "phone" && push.headers["urgency"] == "normal")
            .then_some(())
    })
    .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let to_phone: Vec<_> = push
        .received()
        .into_iter()
        .filter(|push| push.path == "phone")
        .collect();
    assert_eq!(
        to_phone.len(),
        2,
        "the ask and the second mention: the first mention came before the rule, the run that \
         ended on the ask raises no card of its own, and the failing subscription is backing off"
    );
    let rules = w
        .ok("notification_rules.update", json!({ "push_kinds": null }))
        .await;
    assert_eq!(rules["default"], true);
    w.test.drop().await;
}

/// A push service that fails or never answers cannot fail, slow, or roll back the operation
/// whose notification it carries, nor hold up the orchestrator's pass: the ask, the pass that
/// pushes it, and the answer all finish while the fake still holds the hanging push unanswered,
/// which the test releases only afterwards.
#[tokio::test]
async fn a_push_that_fails_or_hangs_never_blocks_what_raised_it() {
    let Some(w) = world(PushSettings {
        timeout: Duration::from_secs(60),
        allow_private: true,
        ..PushSettings::default()
    })
    .await
    else {
        return;
    };
    let push = FakePushService::start().await;
    let owner = w.org.principal.clone();
    let hanging = w
        .subscribe(&owner, &push.endpoint("hang"), &BrowserKeys::new())
        .await;
    let failing = w
        .subscribe(&owner, &push.endpoint("fail"), &BrowserKeys::new())
        .await;

    let run = w.run("Set up the database").await;
    let ask = w
        .tool(
            &run,
            "q-1",
            "ask_question",
            json!({ "prompt": "Which database?" }),
        )
        .await;
    w.orchestrate().await;
    eventually("both pushes sent", async || {
        (push.received().len() == 2).then_some(())
    })
    .await;
    assert_eq!(
        push.unanswered(),
        1,
        "the fake holds the push to the hanging subscription"
    );
    w.ok("ask.answer", json!({ "id": ask["id"], "text": "Postgres" }))
        .await;
    assert_eq!(
        push.unanswered(),
        1,
        "the ask, the pass that pushed it, and the answer finished while the fake still held \
         the hanging push"
    );
    let open = w.ok("ask.list", json!({ "issue": run.issue })).await;
    assert_eq!(open["items"][0]["state"], "answered");
    let inbox = w.inbox(&owner, "all").await;
    assert_eq!(kinds(&inbox), ["ask"]);
    assert!(inbox[0]["resolved_at"].is_string());

    push.release();
    let subscriptions = eventually("the pushes are recorded", async || {
        let subscriptions = w.subscriptions(&owner).await;
        let count = |id: &serde_json::Value| {
            subscriptions
                .iter()
                .find(|subscription| &subscription["id"] == id)
                .map(|subscription| subscription["failed_count"].clone())
        };
        ((count(&json!(failing)) == Some(json!(1))) && (count(&json!(hanging)) == Some(json!(0))))
            .then_some(subscriptions)
    })
    .await;
    assert_eq!(subscriptions.len(), 2, "neither subscription was dropped");
    w.test.drop().await;
}

/// A push service that never answers fails its send at the timeout, and the failure is
/// recorded on the subscription.
#[tokio::test]
async fn a_push_that_never_answers_is_recorded_as_failed() {
    let Some(w) = world(PushSettings {
        timeout: Duration::from_secs(2),
        allow_private: true,
        ..PushSettings::default()
    })
    .await
    else {
        return;
    };
    let push = FakePushService::start().await;
    let owner = w.org.principal.clone();
    let hanging = w
        .subscribe(&owner, &push.endpoint("hang"), &BrowserKeys::new())
        .await;
    let run = w.run("Set up the database").await;
    w.tool(
        &run,
        "q-1",
        "ask_question",
        json!({ "prompt": "Which database?" }),
    )
    .await;
    w.orchestrate().await;
    eventually("the hanging push timed out", async || {
        w.subscriptions(&owner)
            .await
            .iter()
            .find(|subscription| subscription["id"] == json!(hanging))
            .is_some_and(|subscription| subscription["failed_count"] == 1)
            .then_some(())
    })
    .await;
    w.test.drop().await;
}

/// Registering a browser checks its keys and endpoint, keeps one subscription per endpoint, and
/// never returns the keys; a member removes only their own.
#[tokio::test]
async fn a_member_registers_and_removes_their_own_browsers() {
    let Some(w) = world(PushSettings::default()).await else {
        return;
    };
    let colleague = w.member("colleague").await;
    let keys = BrowserKeys::new();
    use base64::Engine as _;
    let b64 = |bytes: &[u8]| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
    let subscription = json!({ "endpoint": "https://push.example.net/push/abc",
        "keys": { "p256dh": b64(&keys.p256dh), "auth": b64(&keys.auth) },
        "expirationTime": null, "device": "Phone" });
    let first = w.ok("push_subscription.create", subscription.clone()).await;
    assert_eq!(first["device"], "Phone");
    assert!(first.get("endpoint").is_none() && first.get("keys").is_none());
    let again = w.ok("push_subscription.create", subscription.clone()).await;
    assert_eq!(again["id"], first["id"], "one subscription per endpoint");
    for (field, value) in [
        ("endpoint", json!("http://push.example.net/push/abc")),
        (
            "keys",
            json!({ "p256dh": b64(&keys.auth), "auth": b64(&keys.auth) }),
        ),
        (
            "keys",
            json!({ "p256dh": b64(&keys.p256dh), "auth": "not base64!" }),
        ),
    ] {
        let mut bad = subscription.clone();
        bad[field] = value;
        let error = w
            .platform()
            .call(
                w.org.principal.clone(),
                Via::Api,
                "push_subscription.create",
                bad,
            )
            .await
            .expect_err("refused");
        assert_eq!(error.code, gremlet_core::ErrorCode::InvalidInput, "{error}");
    }
    let error = w
        .platform()
        .call(
            colleague.clone(),
            Via::Api,
            "push_subscription.delete",
            json!({ "id": first["id"] }),
        )
        .await
        .expect_err("not theirs");
    assert_eq!(error.code, gremlet_core::ErrorCode::NotFound);
    w.ok("push_subscription.delete", json!({ "id": first["id"] }))
        .await;
    assert!(w.subscriptions(&w.org.principal).await.is_empty());
    w.test.drop().await;
}
