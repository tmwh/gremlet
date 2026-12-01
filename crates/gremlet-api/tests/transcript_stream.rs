//! The issue topic of the stream (architecture section 11.5): an issue's transcript replayed
//! from Postgres, resumed from a cursor without a gap or a duplicate, then live with deltas;
//! and another organization's issue not found. The org topic carries what changes around a
//! working run: comment deliveries, attempts, and a member's own accounts.

#![allow(clippy::unwrap_used)]

use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use std::time::SystemTime;

use std::str::FromStr;

use gremlet_core::id::{AccountId, IssueId, MemberId, UserId, WorkerId};
use gremlet_core::model::{PresenceState, Role, Via, WorkerAvailability};
use gremlet_core::principal::Principal;
use gremlet_core::worker::{AccountReport, Connection, WorkerCredential};
use gremlet_ops::AnyOnlineWorker;
use gremlet_ops::feed::format_cursor;
use gremlet_ops::runs::{
    BatchOutcome, HeldAttempt, IncomingDelta, IncomingEvent, ReportedPhase, StatusReport,
};
use gremlet_ops::testing::{TestOrganization, TestPlatform};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

fn request(uri: &str, headers: &[(&str, &str)]) -> Request<Body> {
    let mut request = Request::builder()
        .method(Method::GET)
        .uri(uri)
        .header(header::HOST, "gremlet.test");
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    request.body(Body::empty()).expect("request")
}

/// Reads server-sent events.
struct Events {
    body: Body,
    buffer: String,
}

impl Events {
    async fn next(&mut self) -> (String, Option<String>, Value) {
        loop {
            if let Some(end) = self.buffer.find("\n\n") {
                let block: String = self.buffer.drain(..end + 2).collect();
                let mut name = String::from("message");
                let mut id = None;
                let mut data = String::new();
                for line in block.lines() {
                    if let Some(value) = line.strip_prefix("event: ") {
                        name = value.to_owned();
                    } else if let Some(value) = line.strip_prefix("id: ") {
                        id = Some(value.to_owned());
                    } else if let Some(value) = line.strip_prefix("data: ") {
                        data.push_str(value);
                    }
                }
                if data.is_empty() {
                    continue;
                }
                return (name, id, serde_json::from_str(&data).expect("JSON data"));
            }
            let frame = tokio::time::timeout(Duration::from_secs(10), self.body.frame())
                .await
                .expect("an event within 10 seconds")
                .expect("the stream is open")
                .expect("a frame");
            if let Ok(bytes) = frame.into_data() {
                self.buffer.push_str(&String::from_utf8_lossy(&bytes));
            }
        }
    }

    /// The next event that is not a heartbeat.
    async fn next_named(&mut self) -> (String, Option<String>, Value) {
        loop {
            let event = self.next().await;
            if event.0 != "heartbeat" {
                return event;
            }
        }
    }
}

async fn open(app: &Router, uri: &str, headers: &[(&str, &str)]) -> Result<Events, StatusCode> {
    let response = app
        .clone()
        .oneshot(request(uri, headers))
        .await
        .expect("response");
    if response.status() != StatusCode::OK {
        return Err(response.status());
    }
    Ok(Events {
        body: response.into_body(),
        buffer: String::new(),
    })
}

async fn call(test: &TestPlatform, org: &TestOrganization, name: &str, input: Value) -> Value {
    test.platform
        .call(org.principal.clone(), Via::Api, name, input)
        .await
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn event(seq: u64, text: &str) -> IncomingEvent {
    IncomingEvent {
        seq,
        agent: "lead".to_owned(),
        kind: "message".to_owned(),
        item_id: format!("item-{seq}"),
        occurred_at: None,
        payload: json!({ "text": text }),
        backfilled: false,
    }
}

async fn transcript_event(events: &mut Events) -> (Option<String>, Value) {
    let (name, id, data) = events.next_named().await;
    assert_eq!(name, "transcript", "{data}");
    (id, data)
}

/// An issue of alpha's whose run was sent to a connected worker.
struct Running {
    issue_id: IssueId,
    run_id: String,
    credential: WorkerCredential,
    connection_id: Uuid,
    account_id: String,
}

async fn running(test: &TestPlatform, alpha: &TestOrganization) -> Running {
    let project = call(
        test,
        alpha,
        "project.create",
        json!({ "name": "Runs", "key": "RUN" }),
    )
    .await;
    let team = call(
        test,
        alpha,
        "team.create",
        json!({ "project_id": project["id"], "name": "Core", "harness": "codex", "lead": { "name": "Rivet" } }),
    )
    .await;
    let issue = call(
        test,
        alpha,
        "issue.create",
        json!({ "title": "Stream", "project_id": project["id"] }),
    )
    .await;
    test.open_worker_pairing("ATLAS234", "atlas").await;
    let worker = call(
        test,
        alpha,
        "worker_pairing.confirm",
        json!({ "code": "atla-s234" }),
    )
    .await;
    let worker_id: WorkerId = worker["id"].as_str().unwrap().parse().unwrap();
    let issue_id: IssueId = issue["id"].as_str().unwrap().parse().unwrap();
    let credential = test
        .platform
        .worker_store()
        .credential(worker_id)
        .await
        .unwrap()
        .unwrap();
    let connection_id = Uuid::now_v7();
    test.platform
        .worker_store()
        .connected(
            &credential,
            Connection {
                connection_id,
                gateway_replica: "test".to_owned(),
                at: SystemTime::now(),
                worker_version: "0.0.0".to_owned(),
                availability: WorkerAvailability::Accepting,
                features: Vec::new(),
            },
        )
        .await
        .unwrap();
    let account = call(
        test,
        alpha,
        "account.create",
        json!({ "harness": team["harness"], "kind": "api_key", "label": "Runs",
            "api_key": "sk-test-not-a-real-key" }),
    )
    .await;
    call(
        test,
        alpha,
        "issue.assign",
        json!({ "issue": issue_id.to_string(), "team_id": team["id"] }),
    )
    .await;
    test.platform
        .orchestrate(alpha.id, &AnyOnlineWorker, test.platform.runs())
        .await
        .unwrap();
    let session = call(
        test,
        alpha,
        "issue.session",
        json!({ "issue": issue_id.to_string() }),
    )
    .await;
    let run_id = session["runs"][0]["id"].as_str().unwrap().to_owned();
    Running {
        issue_id,
        run_id,
        credential,
        connection_id,
        account_id: account["id"].as_str().unwrap().to_owned(),
    }
}

/// US-13.1, platform side: the issue topic replays the transcript in order, resumes from the
/// cursor in `Last-Event-ID` without a gap or a duplicate, then sends new events as they are
/// stored and deltas between them.
#[tokio::test]
async fn us_13_1_an_issue_stream_replays_resumes_from_its_cursor_and_goes_live() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let app = gremlet_api::router(test.platform.clone());
    let alpha = test.organization("alpha", "ALP").await;
    let bravo = test.organization("bravo", "BRV").await;
    let Running {
        issue_id,
        run_id,
        credential,
        ..
    } = running(&test, &alpha).await;
    let runs = test.platform.runs();
    assert_eq!(
        runs.store_events(&credential, &run_id, 1, &[event(1, "one"), event(2, "two")])
            .await
            .unwrap(),
        BatchOutcome::Stored { acked_seq: 2 }
    );

    let topic = format!("issue:{issue_id}");
    let bearer = format!("Bearer {}", alpha.token);
    let uri = format!("/v1/stream?organization={}&topics={topic}", alpha.id);
    let mut stream = open(&app, &uri, &[("Authorization", bearer.as_str())])
        .await
        .unwrap();
    let (name, _, ready) = stream.next_named().await;
    assert_eq!(name, "ready");
    assert_eq!(ready["cursors"][&topic], format!("{topic}:0"));
    let mut seen = Vec::new();
    for expected in 1..=3 {
        let (id, data) = transcript_event(&mut stream).await;
        assert_eq!(data["seq"], expected);
        assert_eq!(data["topic"], topic.as_str());
        assert_eq!(id.as_deref(), Some(format!("{topic}:{expected}").as_str()));
        seen.push(data["kind"].as_str().unwrap().to_owned());
    }
    assert_eq!(seen, ["run.started", "message", "message"]);
    drop(stream);

    let cursor = format!("{topic}:2");
    let mut resumed = open(
        &app,
        &uri,
        &[
            ("Authorization", bearer.as_str()),
            ("Last-Event-ID", cursor.as_str()),
        ],
    )
    .await
    .unwrap();
    assert_eq!(resumed.next_named().await.0, "ready");
    let (_, data) = transcript_event(&mut resumed).await;
    assert_eq!(data["seq"], 3, "resumed after the cursor, nothing repeated");
    assert_eq!(data["payload"]["text"], "two");

    runs.deltas(
        &credential,
        &run_id,
        1,
        &[IncomingDelta {
            agent: "lead".to_owned(),
            item_id: "item-3".to_owned(),
            kind: "message".to_owned(),
            text: "thr".to_owned(),
        }],
    )
    .await
    .unwrap();
    let (name, id, delta) = resumed.next_named().await;
    assert_eq!(name, "delta");
    assert_eq!(id, None, "a delta has no cursor");
    assert_eq!(delta["text"], "thr");
    assert_eq!(delta["run_id"], run_id.as_str());

    runs.store_events(&credential, &run_id, 1, &[event(3, "three")])
        .await
        .unwrap();
    let (id, data) = transcript_event(&mut resumed).await;
    assert_eq!(data["seq"], 4);
    assert_eq!(data["payload"]["text"], "three");
    assert_eq!(id.as_deref(), Some(format!("{topic}:4").as_str()));
    drop(resumed);

    let both = format!(
        "/v1/stream?organization={}&topics=org,{topic}&cursors={topic}:4",
        alpha.id
    );
    let mut both = open(&app, &both, &[("Authorization", bearer.as_str())])
        .await
        .unwrap();
    let (name, id, ready) = both.next_named().await;
    assert_eq!(name, "ready");
    let id = id.unwrap();
    assert!(
        id.starts_with("org:") && id.ends_with(&format!(",{topic}:4")),
        "{id}"
    );
    assert_eq!(ready["cursors"][&topic], format!("{topic}:4"));
    drop(both);

    let bravo_bearer = format!("Bearer {}", bravo.token);
    let foreign = open(
        &app,
        &format!("/v1/stream?organization={}&topics={topic}", bravo.id),
        &[("Authorization", bravo_bearer.as_str())],
    )
    .await;
    assert_eq!(
        foreign.err(),
        Some(StatusCode::NOT_FOUND),
        "another organization's issue does not exist"
    );
    let by_key = open(
        &app,
        &format!("/v1/stream?organization={}&topics=issue:RUN-1", alpha.id),
        &[("Authorization", bearer.as_str())],
    )
    .await;
    assert_eq!(
        by_key.err(),
        Some(StatusCode::BAD_REQUEST),
        "an issue topic names the issue by its id"
    );
    test.drop().await;
}

/// Reads the org topic until a change of `entity_type` whose data `matches`, skipping the rest.
async fn change_of(
    events: &mut Events,
    entity_type: &str,
    matches: impl Fn(&Value) -> bool,
) -> (Option<String>, Value) {
    loop {
        let (name, id, data) = events.next_named().await;
        if name == "change" && data["entity_type"] == entity_type && matches(&data["data"]) {
            return (id, data["data"].clone());
        }
    }
}

async fn org_stream(app: &Router, org: &TestOrganization, cursors: Option<&str>) -> Events {
    let bearer = format!("Bearer {}", org.token);
    let uri = match cursors {
        Some(cursors) => format!("/v1/stream?organization={}&cursors={cursors}", org.id),
        None => format!("/v1/stream?organization={}&topics=org", org.id),
    };
    let mut events = open(app, &uri, &[("Authorization", bearer.as_str())])
        .await
        .unwrap();
    assert_eq!(events.next_named().await.0, "ready");
    events
}

/// A comment's way to a working run reaches whoever follows its issue: pending when written,
/// delivered when the worker has it, accepted when the run took it.
#[tokio::test]
async fn a_comment_s_delivery_reaches_the_issue_s_followers_as_it_moves() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let app = gremlet_api::router(test.platform.clone());
    let alpha = test.organization("alpha", "ALP").await;
    let Running {
        issue_id,
        run_id,
        credential,
        ..
    } = running(&test, &alpha).await;
    let mut stream = org_stream(&app, &alpha, None).await;

    let added = call(
        &test,
        &alpha,
        "comment.add",
        json!({ "issue": issue_id.to_string(), "body": "Look at the parser first", "delivery": "steer" }),
    )
    .await;
    let comment_id = added["comment"]["id"].as_str().unwrap().to_owned();
    let is_it = |data: &Value| data["id"] == comment_id.as_str();
    let (_, pending) = change_of(&mut stream, "comment", is_it).await;
    assert_eq!(pending["delivery_state"], "pending");

    let runs = test.platform.runs();
    let sent: Vec<String> = runs
        .outbox(&credential)
        .await
        .unwrap()
        .iter()
        .map(|command| command.id.to_string())
        .collect();
    runs.acknowledged(&credential, &sent).await.unwrap();
    let (_, delivered) = change_of(&mut stream, "comment", is_it).await;
    assert_eq!(delivered["delivery_state"], "delivered");
    assert_eq!(delivered["issue_id"], issue_id.to_string());

    let mut accepted = event(1, "");
    accepted.kind = "steer.accepted".to_owned();
    accepted.payload = json!({ "comment_id": comment_id });
    runs.store_events(&credential, &run_id, 1, &[accepted])
        .await
        .unwrap();
    let (_, accepted) = change_of(&mut stream, "comment", is_it).await;
    assert_eq!(accepted["delivery_state"], "accepted");
    test.drop().await;
}

/// An attempt's changes reach whoever follows its issue as the run the issue's session shows:
/// its phase as the worker reports it, and its worker going offline and coming back.
#[tokio::test]
async fn an_attempt_s_phase_and_its_worker_going_offline_reach_the_issue_s_followers() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let app = gremlet_api::router(test.platform.clone());
    let alpha = test.organization("alpha", "ALP").await;
    let Running {
        issue_id,
        run_id,
        credential,
        ..
    } = running(&test, &alpha).await;
    let mut stream = org_stream(&app, &alpha, None).await;
    let attempt_where = |field: &'static str, value: &'static str| {
        let run_id = run_id.clone();
        move |data: &Value| data["id"] == run_id.as_str() && data["attempts"][0][field] == value
    };

    test.platform
        .worker_status(
            &credential,
            &StatusReport {
                run_id: run_id.clone(),
                attempt: 1,
                phase: ReportedPhase::Running,
                end: None,
                reason: String::new(),
                blocked_reason: None,
                disk: Value::Null,
            },
        )
        .await
        .unwrap();
    let (_, run) = change_of(
        &mut stream,
        "session_run",
        attempt_where("phase", "running"),
    )
    .await;
    assert_eq!(run["issue_id"], issue_id.to_string());
    assert_eq!(run["attempts"][0]["worker_link"], "online");

    test.platform
        .runs()
        .disconnected(&credential)
        .await
        .unwrap();
    let (_, run) = change_of(
        &mut stream,
        "session_run",
        attempt_where("worker_link", "offline"),
    )
    .await;
    assert!(run["attempts"][0]["worker_offline_since"].is_string());

    test.platform
        .reconcile_worker(
            &credential,
            &[HeldAttempt {
                run_id: run_id.clone(),
                attempt: 1,
                last_seq: 0,
            }],
        )
        .await
        .unwrap();
    let (_, run) = change_of(
        &mut stream,
        "session_run",
        attempt_where("worker_link", "online"),
    )
    .await;
    assert_eq!(run["attempts"][0]["worker_offline_since"], Value::Null);
    test.drop().await;
}

/// A change only one member may see, here where their account is signed in, reaches that
/// member's stream when a worker reports it, again when they reconnect from an earlier
/// cursor, and never another member's.
#[tokio::test]
async fn a_member_s_own_changes_reach_only_them_and_replay_on_reconnect() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let app = gremlet_api::router(test.platform.clone());
    let alpha = test.organization("alpha", "ALP").await;
    let Running {
        credential,
        connection_id,
        account_id,
        ..
    } = running(&test, &alpha).await;
    let colleague = {
        let system = test.database().system();
        let user_id = UserId::new();
        let member_id = MemberId::new();
        system
            .create_user(user_id.uuid(), "colleague@alpha.example", "Colleague", None)
            .await
            .unwrap();
        system
            .add_member(
                member_id.uuid(),
                alpha.id.uuid(),
                user_id.uuid(),
                Role::Member.as_str(),
            )
            .await
            .unwrap();
        Principal::Member {
            org_id: alpha.id,
            member_id,
            user_id,
            role: Role::Member,
        }
    };
    let start = test
        .platform
        .feed_start(&alpha.principal, None)
        .await
        .unwrap();
    let mut stream = org_stream(&app, &alpha, None).await;
    let is_it = |data: &Value| data["id"] == account_id.as_str();

    let account = AccountId::from_str(&account_id).unwrap();
    test.platform
        .report_accounts(
            &credential,
            connection_id,
            vec![AccountReport {
                account_id: account,
                state: PresenceState::SignedIn,
            }],
            SystemTime::now(),
        )
        .await
        .unwrap();
    let (_, signed_in) = change_of(&mut stream, "harness_account", is_it).await;
    assert_eq!(signed_in["presence"][0]["state"], "signed_in");
    assert_eq!(
        signed_in["presence"][0]["worker_id"],
        credential.worker_id.to_string()
    );

    test.platform
        .report_accounts(&credential, connection_id, Vec::new(), SystemTime::now())
        .await
        .unwrap();
    let (_, gone) = change_of(&mut stream, "harness_account", is_it).await;
    assert_eq!(
        gone["presence"],
        json!([]),
        "an account the worker stopped reporting changed too"
    );
    drop(stream);

    let mut replay = org_stream(&app, &alpha, Some(&format_cursor(start.position))).await;
    let (_, replayed) = change_of(&mut replay, "harness_account", is_it).await;
    assert_eq!(replayed["presence"][0]["state"], "signed_in");
    drop(replay);

    let theirs = test
        .platform
        .feed(&colleague, start.position)
        .await
        .unwrap();
    assert!(
        theirs
            .changes
            .iter()
            .all(|change| change.change.entity_type != "harness_account"),
        "another member's account is not in a colleague's feed"
    );
    let owners = test
        .platform
        .feed(&alpha.principal, start.position)
        .await
        .unwrap();
    assert_eq!(
        owners
            .changes
            .iter()
            .filter(|change| change.change.entity_type == "harness_account")
            .count(),
        2
    );
    test.drop().await;
}
