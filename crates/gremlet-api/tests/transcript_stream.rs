//! The issue topic of the stream (architecture section 11.5): an issue's transcript replayed
//! from Postgres, resumed from a cursor without a gap or a duplicate, then live with deltas;
//! and another organization's issue not found. The org topic carries what changes around a
//! working run: comment deliveries, attempts, and a member's own accounts.

#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use std::time::SystemTime;

use gremlet_core::id::{IssueId, MemberId, UserId, WorkerId};
use gremlet_core::model::{Harness, PresenceState, Role, Via, WorkerAvailability};
use gremlet_core::principal::Principal;
use gremlet_core::worker::{AccountReport, Connection, WorkerCredential};
use gremlet_ops::AnyOnlineWorker;
use gremlet_ops::credentials::Audience;
use gremlet_ops::feed::{FeedChange, format_cursor};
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

struct CliSession {
    origin: String,
    organization: String,
    token: String,
}

impl gremlet_cli::client::CredentialSource for CliSession {
    fn credential(
        &self,
        _: Option<&str>,
        _: Option<&str>,
    ) -> Result<Option<gremlet_cli::client::Credential>, gremlet_cli::client::ClientError> {
        Ok(Some(gremlet_cli::client::Credential::new(
            self.origin.clone(),
            self.organization.clone(),
            self.token.clone(),
        )))
    }
}

async fn member_command(
    source: &dyn gremlet_cli::client::CredentialSource,
    argv: &[&str],
) -> (u8, Value) {
    let command = gremlet_cli::client::commands(clap::Command::new("gremlet"));
    let matches = command.try_get_matches_from(argv).unwrap();
    let mut output = Vec::new();
    let mut errors = Vec::new();
    let code = gremlet_cli::client::run(
        &matches,
        source,
        &mut output,
        &mut errors,
        &tokio_util::sync::CancellationToken::new(),
    )
    .await
    .unwrap();
    let data = if code == 0 {
        assert!(errors.is_empty());
        output
    } else {
        assert!(output.is_empty());
        errors
    };
    (code, serde_json::from_slice(&data).unwrap())
}

#[tokio::test]
async fn wp_32_cli_foundation_dispatches_on_the_real_api_and_recovers_follow() {
    use axum::middleware::{self, Next};
    use std::io::Write as _;
    use std::sync::{Arc, Mutex};
    use tokio::sync::Notify;
    use tokio_util::sync::CancellationToken;

    let test = TestPlatform::new()
        .await
        .expect("Postgres for the CLI integration test");
    let setup = test.platform.prepare_setup().await.unwrap().unwrap();
    let cursors = Arc::new(Mutex::new(Vec::new()));
    let live = Arc::new(Notify::new());
    let app = gremlet_api::router(test.platform.clone()).layer(middleware::from_fn({
        let cursors = cursors.clone();
        let live = live.clone();
        move |request: Request<Body>, next: Next| {
            let cursors = cursors.clone();
            let live = live.clone();
            async move {
                if request.uri().path() != "/v1/stream" {
                    return next.run(request).await;
                }
                let cursor = request
                    .headers()
                    .get("last-event-id")
                    .and_then(|value| value.to_str().ok())
                    .map(str::to_owned);
                let mut response = next.run(request).await;
                if response.status() != StatusCode::OK {
                    return response;
                }
                let index = {
                    let mut log = cursors.lock().unwrap();
                    log.push(cursor);
                    log.len()
                };
                match index {
                    1 => {
                        let mut frame = Vec::new();
                        while !frame
                            .windows(b"event: transcript".len())
                            .any(|s| s == b"event: transcript")
                        {
                            let chunk = response
                                .body_mut()
                                .frame()
                                .await
                                .unwrap()
                                .unwrap()
                                .into_data()
                                .unwrap();
                            frame.write_all(&chunk).unwrap();
                        }
                        *response.body_mut() = Body::from(frame);
                    }
                    2 => *response.body_mut() = Body::from("event: reset\ndata: {}\n\n"),
                    _ => live.notify_one(),
                }
                response
            }
        }
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let post = |path, body: Value| {
        app.clone().oneshot(
            Request::post(path)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
    };
    let password = Uuid::now_v7().to_string();
    let created = post(
        "/v1/setup",
        json!({
            "setup_code": setup, "client": "cli", "name": "CLI Fixture",
            "email": "cli@example.test", "password": password,
            "organization": { "name": "Fixture", "slug": "fixture", "issue_prefix": "CLI" }
        }),
    )
    .await
    .unwrap();
    assert_eq!(created.status(), StatusCode::CREATED);
    let session = post(
        "/v1/sessions",
        json!({
            "client": "cli", "email": "cli@example.test", "password": password,
        }),
    )
    .await
    .unwrap();
    assert_eq!(session.status(), StatusCode::CREATED);
    let session: Value =
        serde_json::from_slice(&session.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let source = CliSession {
        origin,
        organization: session["organizations"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned(),
        token: session["token"].as_str().unwrap().to_owned(),
    };
    let (code, project) = member_command(
        &source,
        &[
            "gremlet",
            "project",
            "create",
            "--name",
            "Generated command",
            "--key",
            "GEN",
            "--json",
        ],
    )
    .await;
    assert_eq!(code, 0, "{project}");
    assert_eq!(project["key"], "GEN");
    assert_eq!(
        member_command(
            &gremlet_cli::client::NoCredentials,
            &["gremlet", "issue", "list", "--json"]
        )
        .await
        .0,
        3
    );
    let invalid_session = CliSession {
        origin: source.origin.clone(),
        organization: source.organization.clone(),
        token: "not-a-session".to_owned(),
    };
    let (code, unauthorized) =
        member_command(&invalid_session, &["gremlet", "issue", "list", "--json"]).await;
    assert_eq!(code, 3);
    assert_eq!(unauthorized["status"], 401);
    let (code, problem) = member_command(
        &source,
        &[
            "gremlet",
            "deliverable",
            "review",
            "--id",
            "dlv_019ad6a0c3e47b2a9f1d5e8c4b7a6d30",
            "--decision",
            "approve",
            "--json",
        ],
    )
    .await;
    assert_eq!(code, 1, "{problem}");
    assert!(
        problem["detail"].as_str().unwrap().contains("deliverable"),
        "{problem}"
    );
    let id = source.organization.parse().unwrap();
    let alpha = TestOrganization {
        id,
        principal: test
            .platform
            .authenticate(&source.token, Some(id), Audience::Api)
            .await
            .unwrap()
            .principal,
        token: source.token.clone(),
    };
    let active = running(&test, &alpha).await;
    let issue = active.issue_id.to_string();
    let steer = [
        "gremlet",
        "issue",
        "steer",
        &issue,
        "--body",
        "Also add a regression test.",
        "--client-key",
        "same-cli-send",
        "--json",
    ];
    let (code, receipt) = member_command(&source, &steer).await;
    assert_eq!(code, 0, "{receipt}");
    assert_eq!(receipt["comment"]["delivery"], "steer");
    let (_, duplicate) = member_command(&source, &steer).await;
    assert_eq!(duplicate["duplicate"], true);
    assert_eq!(duplicate["comment"]["id"], receipt["comment"]["id"]);

    let runs = test.platform.runs();
    runs.store_events(
        &active.credential,
        &active.run_id,
        1,
        &[event(1, "cli-replayed")],
    )
    .await
    .unwrap();
    let parser = gremlet_cli::client::commands(clap::Command::new("gremlet"));
    let matches = parser
        .try_get_matches_from(["gremlet", "issue", "follow", &issue, "--json"])
        .unwrap();
    let stop = CancellationToken::new();
    struct Capture(Vec<u8>, CancellationToken);
    impl std::io::Write for Capture {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            if self
                .0
                .windows(b"cli-new-live".len())
                .any(|s| s == b"cli-new-live")
            {
                self.1.cancel();
            }
            Ok(())
        }
    }
    let mut output = Capture(Vec::new(), stop.clone());
    let mut errors = Vec::new();
    let follow = gremlet_cli::client::run(&matches, &source, &mut output, &mut errors, &stop);
    let append_live = async {
        live.notified().await;
        runs.store_events(
            &active.credential,
            &active.run_id,
            1,
            &[event(2, "cli-new-live")],
        )
        .await
        .unwrap();
    };
    let (outcome, ()) = tokio::time::timeout(Duration::from_secs(15), async {
        tokio::join!(follow, append_live)
    })
    .await
    .unwrap();
    assert_eq!(outcome, Some(130), "{}", String::from_utf8_lossy(&errors));
    let frames: Vec<Value> = String::from_utf8(output.0)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let cursor_prefix = format!("issue:{issue}:");
    assert_eq!(
        *cursors.lock().unwrap(),
        [
            None,
            Some(format!("{cursor_prefix}1")),
            Some(format!("{cursor_prefix}2"))
        ]
    );
    let transcript: Vec<_> = frames
        .iter()
        .filter(|frame| frame["event"] == "transcript")
        .map(|frame| frame["data"]["seq"].as_i64().unwrap())
        .collect();
    assert_eq!(transcript, [1, 2, 3]);
    assert!(frames.iter().any(|frame| frame["event"] == "reset"));
    server.abort();
    let _ = server.await;
    test.drop().await;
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
                protocol_minor: 1,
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

/// A token a run prints split across two streamed deltas reaches watching clients, and the
/// item's text so far, redacted, and neither delta shows any part of its secret.
#[tokio::test]
async fn a_token_split_across_two_deltas_is_streamed_redacted() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let Running {
        issue_id,
        run_id,
        credential,
        ..
    } = running(&test, &alpha).await;
    let runs = test.platform.runs();
    let mut live = runs.live();
    let secret = "s3cretS3cretS3cretS3cretS3cretS3cretS3cr";
    let token = format!("gremlet_pat_{}_{secret}", alpha.id.uuid().simple());
    let (first, second) = token.split_at(token.len() - 30);
    let delta = |text: String| IncomingDelta {
        agent: "lead".to_owned(),
        item_id: "item-9".to_owned(),
        kind: "message".to_owned(),
        text,
    };
    runs.deltas(
        &credential,
        &run_id,
        1,
        &[
            delta(format!("use {first}")),
            delta(format!("{second} now")),
        ],
    )
    .await
    .unwrap();
    let mut shown = String::new();
    while let Ok(delta) = live.try_recv() {
        assert!(!delta.text.contains(&secret[..10]), "{}", delta.text);
        shown.push_str(&delta.text);
    }
    assert_eq!(shown, "use gremlet_pat_[redacted] now");
    let items = runs.live_items(alpha.id, issue_id);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].text, "use gremlet_pat_[redacted] now");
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

/// What `principal` reads of the feed from `from` on, read until `done` holds or ten seconds
/// pass, and the position reached. One read can stop short: the feed releases nothing above a
/// transaction that may still be running, and one it cannot place in another database holds
/// it back for a moment (architecture section 11.3). A stream reads on by itself; a test that
/// reads the feed once must too.
async fn read_feed_until(
    test: &TestPlatform,
    principal: &Principal,
    from: i64,
    done: impl Fn(&[FeedChange], i64) -> bool,
) -> (Vec<FeedChange>, i64) {
    let deadline = Instant::now() + Duration::from_secs(10);
    let (mut changes, mut position) = (Vec::new(), from);
    while !done(&changes, position) && Instant::now() < deadline {
        let batch = test.platform.feed(principal, position).await.unwrap();
        changes.extend(batch.changes);
        position = batch.position;
        if !batch.more {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    (changes, position)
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

    let signed_in = login_in("signed_in");
    let seen = |changes: &[FeedChange]| {
        changes.iter().any(|change| {
            change.change.entity_type == "harness_account" && signed_in(&change.change.data)
        })
    };
    let (theirs, _) = read_feed_until(&test, &colleague, start.position, |changes, _| {
        seen(changes)
    })
    .await;
    assert!(seen(&theirs), "every member sees a worker's logins");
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

    let has_it = |changes: &[FeedChange]| {
        changes
            .iter()
            .any(|change| change.change.entity_type == "secret" && is_it(&change.change.data))
    };
    let (owners, reached) =
        read_feed_until(&test, &alpha.principal, start.position, |changes, _| {
            has_it(changes)
        })
        .await;
    assert!(has_it(&owners), "the owner's feed has it");
    let (theirs, _) = read_feed_until(&test, &colleague, start.position, |_, position| {
        position >= reached
    })
    .await;
    assert!(
        theirs
            .iter()
            .all(|change| change.change.entity_type != "secret"),
        "another member's secret is not in a colleague's feed"
    );
    test.drop().await;
}
