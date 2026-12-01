//! The issue topic of the stream (architecture section 11.5): an issue's transcript replayed
//! from Postgres, resumed from a cursor without a gap or a duplicate, then live with deltas;
//! and another organization's issue not found.

use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use std::time::SystemTime;

use gremlet_core::id::{IssueId, WorkerId};
use gremlet_core::model::{Via, WorkerAvailability};
use gremlet_core::worker::Connection;
use gremlet_ops::AnyOnlineWorker;
use gremlet_ops::runs::{BatchOutcome, IncomingDelta, IncomingEvent};
use gremlet_ops::testing::{TestOrganization, TestPlatform};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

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
    let project = call(
        &test,
        &alpha,
        "project.create",
        json!({ "name": "Runs", "key": "RUN" }),
    )
    .await;
    let team = call(
        &test,
        &alpha,
        "team.create",
        json!({ "project_id": project["id"], "name": "Core", "harness": "codex", "lead": { "name": "Rivet" } }),
    )
    .await;
    let issue = call(
        &test,
        &alpha,
        "issue.create",
        json!({ "title": "Stream", "project_id": project["id"] }),
    )
    .await;
    test.open_worker_pairing("ATLAS234", "atlas").await;
    let worker = call(
        &test,
        &alpha,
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
    test.platform
        .worker_store()
        .connected(
            &credential,
            Connection {
                connection_id: uuid::Uuid::now_v7(),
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
        &test,
        &alpha,
        "account.create",
        json!({ "harness": team["harness"], "kind": "api_key", "label": "Runs",
            "api_key": "sk-test-not-a-real-key" }),
    )
    .await;
    call(
        &test,
        &alpha,
        "issue.assign",
        json!({ "issue": issue_id.to_string(), "team_id": team["id"] }),
    )
    .await;
    test.platform
        .orchestrate(alpha.id, &AnyOnlineWorker, test.platform.runs())
        .await
        .unwrap();
    let session = call(
        &test,
        &alpha,
        "issue.session",
        json!({ "issue": issue_id.to_string() }),
    )
    .await;
    let run_id = session["runs"][0]["id"].as_str().unwrap().to_owned();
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
