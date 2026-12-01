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

use gremlet_core::id::{IssueId, MemberId, UserId, WorkerId};
use gremlet_core::model::{Harness, PresenceState, Role, Via, WorkerAvailability};
use gremlet_core::principal::Principal;
use gremlet_core::worker::{AccountReport, Connection, WorkerCredential};
use gremlet_ops::AnyOnlineWorker;
use gremlet_ops::feed::format_cursor;
use gremlet_ops::runs::{
    BatchOutcome, EndReport, HeldAttempt, IncomingDelta, IncomingEvent, ReportedPhase, StatusReport,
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
    call(
        test,
        alpha,
        "organization_key.set",
        json!({ "harness": team["harness"], "api_key": "sk-test-not-a-real-key" }),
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

/// Reads a stream until the run's ended change and says whether its `run.ended` event came
/// before it. Every event is looked at, so none is skipped on the way.
async fn run_ended_came_first(events: &mut Events, run_id: &str) -> bool {
    let mut ended_event = false;
    loop {
        let (name, _, data) = events.next_named().await;
        if name == "transcript" && data["kind"] == "run.ended" {
            ended_event = true;
        }
        if name == "change"
            && data["entity_type"] == "run"
            && data["data"]["id"] == run_id
            && !data["data"]["outcome"].is_null()
        {
            return ended_event;
        }
    }
}

/// A follower of both topics never sees a run ended before its `run.ended` event: the run's end
/// and the event are stored in one transaction, and each pass of the stream sends the
/// transcript before the changes, live and when it resumes from a cursor taken before the end.
#[tokio::test]
async fn a_run_s_end_reaches_a_follower_after_its_run_ended_event() {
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
    let topic = format!("issue:{issue_id}");
    let bearer = format!("Bearer {}", alpha.token);
    let uri = format!("/v1/stream?organization={}&topics=org,{topic}", alpha.id);
    let mut live = open(&app, &uri, &[("Authorization", bearer.as_str())])
        .await
        .unwrap();
    let (name, cursor, _) = live.next_named().await;
    assert_eq!(name, "ready");

    test.platform
        .worker_status(
            &credential,
            &StatusReport {
                run_id: run_id.clone(),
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
    assert!(
        run_ended_came_first(&mut live, &run_id).await,
        "the live stream sent the run ended before its run.ended event"
    );
    drop(live);

    let cursor = cursor.unwrap();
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
    assert!(
        run_ended_came_first(&mut resumed, &run_id).await,
        "the resumed stream sent the run ended before its run.ended event"
    );
    test.drop().await;
}

/// A colleague of alpha's owner: a plain member of alpha.
async fn colleague(test: &TestPlatform, alpha: &TestOrganization) -> Principal {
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
}

/// A worker's login changes when the worker reports it signed in, reach every member's
/// stream, and replay when a member reconnects from an earlier cursor (D67, D70).
#[tokio::test]
async fn a_worker_s_login_changes_reach_every_member_and_replay_on_reconnect() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let app = gremlet_api::router(test.platform.clone());
    let alpha = test.organization("alpha", "ALP").await;
    let Running {
        credential,
        connection_id,
        ..
    } = running(&test, &alpha).await;
    let colleague = colleague(&test, &alpha).await;
    let worker_id = credential.worker_id.to_string();
    call(
        &test,
        &alpha,
        "worker_login.acknowledge",
        json!({ "worker_id": worker_id, "harness": "codex", "notice_version": 1 }),
    )
    .await;
    let start = test
        .platform
        .feed_start(&alpha.principal, None)
        .await
        .unwrap();
    let mut stream = org_stream(&app, &alpha, None).await;
    let login_in = |state: &'static str| {
        let worker_id = worker_id.clone();
        move |data: &Value| {
            data["worker_id"] == worker_id.as_str()
                && data["harness"] == "codex"
                && data["state"] == state
        }
    };

    test.platform
        .report_accounts(
            &credential,
            connection_id,
            vec![AccountReport {
                harness: Harness::Codex,
                state: PresenceState::SignedIn,
                providers: Vec::new(),
            }],
            SystemTime::now(),
        )
        .await
        .unwrap();
    change_of(&mut stream, "harness_account", login_in("signed_in")).await;

    test.platform
        .report_accounts(&credential, connection_id, Vec::new(), SystemTime::now())
        .await
        .unwrap();
    change_of(&mut stream, "harness_account", login_in("expired")).await;
    drop(stream);

    let mut replay = org_stream(&app, &alpha, Some(&format_cursor(start.position))).await;
    change_of(&mut replay, "harness_account", login_in("signed_in")).await;
    drop(replay);

    let theirs = test
        .platform
        .feed(&colleague, start.position)
        .await
        .unwrap();
    let signed_in = login_in("signed_in");
    assert!(
        theirs
            .changes
            .iter()
            .any(|change| change.change.entity_type == "harness_account"
                && signed_in(&change.change.data)),
        "every member sees a worker's logins"
    );
    test.drop().await;
}

/// A change only one member may see, here their own secret, reaches that member's stream,
/// again when they reconnect from an earlier cursor, and never another member's.
#[tokio::test]
async fn a_member_s_own_changes_reach_only_them_and_replay_on_reconnect() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let app = gremlet_api::router(test.platform.clone());
    let alpha = test.organization("alpha", "ALP").await;
    let colleague = colleague(&test, &alpha).await;
    let start = test
        .platform
        .feed_start(&alpha.principal, None)
        .await
        .unwrap();
    let mut stream = org_stream(&app, &alpha, None).await;

    let secret = call(
        &test,
        &alpha,
        "secret.set",
        json!({ "name": "OWN_TOKEN", "value": "example-value",
            "member_id": alpha.principal.member_id().to_string() }),
    )
    .await;
    let secret_id = secret["id"].as_str().unwrap().to_owned();
    let is_it = |data: &Value| data["id"] == secret_id.as_str();
    change_of(&mut stream, "secret", is_it).await;
    drop(stream);

    let mut replay = org_stream(&app, &alpha, Some(&format_cursor(start.position))).await;
    change_of(&mut replay, "secret", is_it).await;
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
            .all(|change| change.change.entity_type != "secret"),
        "another member's secret is not in a colleague's feed"
    );
    let owners = test
        .platform
        .feed(&alpha.principal, start.position)
        .await
        .unwrap();
    assert!(
        owners
            .changes
            .iter()
            .any(|change| change.change.entity_type == "secret" && is_it(&change.change.data)),
        "the owner's feed has it"
    );
    test.drop().await;
}
