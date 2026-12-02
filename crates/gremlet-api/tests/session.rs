//! First-run setup, sign-in, sessions by cookie and by bearer, the desktop CORS
//! rule, and the change stream, over HTTP.

use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use gremlet_ops::testing::TestPlatform;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

const PASSWORD: &str = "correct horse battery";

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    text: String,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap_or_else(|_| panic!("JSON body: {}", self.text))
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|value| value.to_str().ok())
    }
}

fn request(
    method: Method,
    uri: &str,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> Request<Body> {
    let mut request = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, "gremlet.test");
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    match body {
        Some(body) => request
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string())),
        None => request.body(Body::empty()),
    }
    .expect("request")
}

async fn send(
    app: &Router,
    method: Method,
    uri: &str,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> Reply {
    let response = app
        .clone()
        .oneshot(request(method, uri, headers, body))
        .await
        .expect("response");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    Reply {
        status,
        headers,
        text: String::from_utf8_lossy(&bytes).into_owned(),
    }
}

fn app(test: &TestPlatform) -> Router {
    gremlet_api::router(test.platform.clone())
}

fn setup_body(code: &str, client: &str) -> Value {
    json!({
        "setup_code": code,
        "email": "Admin@Example.com",
        "name": "Ada Admin",
        "password": PASSWORD,
        "organization": { "name": "Acme", "slug": "acme", "issue_prefix": "ACME" },
        "client": client,
    })
}

/// Sets the instance up through the API and returns the web session's cookie
/// pair and the organization's id.
async fn set_up(test: &TestPlatform, app: &Router) -> (String, String) {
    let code = test
        .platform
        .prepare_setup()
        .await
        .expect("setup code")
        .expect("setup is required");
    let reply = send(
        app,
        Method::POST,
        "/v1/setup",
        &[("Gremlet-Client", "web")],
        Some(setup_body(&code, "web")),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text);
    let cookie = reply
        .header("set-cookie")
        .expect("a session cookie")
        .to_owned();
    let pair = cookie.split(';').next().expect("cookie pair").to_owned();
    let org = reply.json()["organizations"][0]["id"]
        .as_str()
        .expect("org id")
        .to_owned();
    (pair, org)
}

async fn sign_in(app: &Router, client: &str) -> Reply {
    send(
        app,
        Method::POST,
        "/v1/sessions",
        &[("Gremlet-Client", "web")],
        Some(json!({ "email": "admin@example.com", "password": PASSWORD, "client": client, "client_name": "test" })),
    )
    .await
}

#[tokio::test]
async fn first_run_setup_needs_the_code_and_happens_once() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let app = app(&test);
    let status = send(&app, Method::GET, "/v1/setup", &[], None).await;
    assert_eq!(status.json(), json!({ "required": true }));

    let code = test
        .platform
        .prepare_setup()
        .await
        .expect("code")
        .expect("required");
    let wrong = send(
        &app,
        Method::POST,
        "/v1/setup",
        &[],
        Some(setup_body("AAAAA-AAAAA-AAAAA-AAAAA", "cli")),
    )
    .await;
    assert_eq!(
        (wrong.status, wrong.json()["code"].clone()),
        (StatusCode::FORBIDDEN, json!("forbidden"))
    );

    let web_without_header = send(
        &app,
        Method::POST,
        "/v1/setup",
        &[],
        Some(setup_body(&code, "web")),
    )
    .await;
    assert_eq!(web_without_header.status, StatusCode::FORBIDDEN);

    let done = send(
        &app,
        Method::POST,
        "/v1/setup",
        &[],
        Some(setup_body(&code.to_lowercase(), "cli")),
    )
    .await;
    assert_eq!(done.status, StatusCode::CREATED, "{}", done.text);
    let body = done.json();
    assert!(
        body["token"]
            .as_str()
            .is_some_and(|token| token.len() >= 43)
    );
    assert_eq!(body["user"]["is_instance_admin"], json!(true));
    assert_eq!(body["organizations"][0]["role"], json!("owner"));
    assert_eq!(body["organizations"][0]["issue_prefix"], json!("ACME"));
    assert_eq!(body["session"]["kind"], json!("cli"));
    assert!(
        done.header("set-cookie").is_none(),
        "a bearer client gets no cookie"
    );

    let again = send(
        &app,
        Method::POST,
        "/v1/setup",
        &[],
        Some(setup_body(&code, "cli")),
    )
    .await;
    assert_eq!(
        (again.status, again.json()["code"].clone()),
        (StatusCode::CONFLICT, json!("conflict"))
    );
    assert_eq!(
        send(&app, Method::GET, "/v1/setup", &[], None).await.json(),
        json!({ "required": false })
    );
    assert!(
        test.platform
            .prepare_setup()
            .await
            .expect("prepare")
            .is_none()
    );
    test.drop().await;
}

#[tokio::test]
async fn a_revoked_session_fails_on_the_next_request() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let app = app(&test);
    let (_, org) = set_up(&test, &app).await;

    let signed_in = sign_in(&app, "native").await;
    assert_eq!(signed_in.status, StatusCode::CREATED, "{}", signed_in.text);
    let token = signed_in.json()["token"]
        .as_str()
        .expect("bearer token")
        .to_owned();
    let bearer = format!("Bearer {token}");
    let auth = [
        ("Authorization", bearer.as_str()),
        ("Gremlet-Organization", org.as_str()),
    ];

    let session = send(&app, Method::GET, "/v1/session", &auth, None).await;
    assert_eq!(session.status, StatusCode::OK);
    assert_eq!(session.json()["user"]["email"], json!("Admin@Example.com"));
    assert_eq!(session.json()["session"]["client_name"], json!("test"));
    assert_eq!(
        send(&app, Method::GET, "/v1/organization", &auth, None)
            .await
            .status,
        StatusCode::OK
    );

    let signed_out = send(&app, Method::DELETE, "/v1/session", &auth, None).await;
    assert_eq!(signed_out.status, StatusCode::NO_CONTENT);
    for uri in ["/v1/session", "/v1/organization"] {
        let after = send(&app, Method::GET, uri, &auth, None).await;
        assert_eq!(
            (after.status, after.json()["code"].clone()),
            (StatusCode::UNAUTHORIZED, json!("unauthenticated")),
            "{uri}"
        );
    }
    assert_eq!(
        send(&app, Method::DELETE, "/v1/session", &auth, None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    test.drop().await;
}

#[tokio::test]
async fn sign_in_fails_alike_and_is_rate_limited() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let app = app(&test);
    set_up(&test, &app).await;

    let unknown = send(
        &app,
        Method::POST,
        "/v1/sessions",
        &[],
        Some(json!({ "email": "nobody@example.com", "password": PASSWORD, "client": "cli" })),
    )
    .await;
    let wrong = send(&app, Method::POST, "/v1/sessions", &[], Some(json!({ "email": "admin@example.com", "password": "not the password", "client": "cli" }))).await;
    assert_eq!(unknown.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        unknown.json(),
        wrong.json(),
        "an unknown email and a wrong password look the same"
    );

    for _ in 0..9 {
        let reply = send(&app, Method::POST, "/v1/sessions", &[], Some(json!({ "email": "admin@example.com", "password": "not the password", "client": "cli" }))).await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    }
    let limited = sign_in(&app, "cli").await;
    assert_eq!(
        (limited.status, limited.json()["code"].clone()),
        (StatusCode::TOO_MANY_REQUESTS, json!("rate_limited"))
    );
    assert!(
        limited
            .header("retry-after")
            .and_then(|value| value.parse::<u64>().ok())
            .is_some_and(|seconds| seconds > 0)
    );
    test.drop().await;
}

#[tokio::test]
async fn cookie_writes_need_the_client_header_and_the_instance_origin() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let app = app(&test);
    let (cookie, org) = set_up(&test, &app).await;
    assert!(cookie.starts_with("__Host-gremlet_session="));

    let signed_in = sign_in(&app, "web").await;
    let set_cookie = signed_in.header("set-cookie").expect("cookie").to_owned();
    for attribute in ["Path=/", "HttpOnly", "Secure", "SameSite=Lax"] {
        assert!(
            set_cookie.contains(attribute),
            "{set_cookie} has {attribute}"
        );
    }
    let max_age: i64 = set_cookie
        .split("Max-Age=")
        .nth(1)
        .and_then(|rest| rest.split(';').next())
        .and_then(|seconds| seconds.parse().ok())
        .expect("Max-Age");
    assert!(
        (14 * 86_400 - 60..=14 * 86_400).contains(&max_age),
        "a web session lasts 14 days: {max_age}"
    );
    assert_eq!(
        signed_in.json()["token"],
        Value::Null,
        "the web token is only in the cookie"
    );

    let read = send(
        &app,
        Method::GET,
        "/v1/session",
        &[("Cookie", cookie.as_str())],
        None,
    )
    .await;
    assert_eq!(read.status, StatusCode::OK);

    let issue = Some(json!({ "title": "From the web app" }));
    let base = [
        ("Cookie", cookie.as_str()),
        ("Gremlet-Organization", org.as_str()),
    ];
    let no_header = send(&app, Method::POST, "/v1/issues", &base, issue.clone()).await;
    assert_eq!(
        no_header.status,
        StatusCode::FORBIDDEN,
        "{}",
        no_header.text
    );

    let mut foreign = base.to_vec();
    foreign.extend([
        ("Gremlet-Client", "web"),
        ("Origin", "https://evil.example"),
    ]);
    assert_eq!(
        send(&app, Method::POST, "/v1/issues", &foreign, issue.clone())
            .await
            .status,
        StatusCode::FORBIDDEN
    );

    let mut desktop = base.to_vec();
    desktop.extend([("Gremlet-Client", "web"), ("Origin", "tauri://localhost")]);
    assert_eq!(
        send(&app, Method::POST, "/v1/issues", &desktop, issue.clone())
            .await
            .status,
        StatusCode::FORBIDDEN
    );

    let mut same = base.to_vec();
    same.extend([
        ("Gremlet-Client", "web"),
        ("Origin", "https://gremlet.test"),
    ]);
    let created = send(&app, Method::POST, "/v1/issues", &same, issue.clone()).await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.text);

    let mut no_origin = base.to_vec();
    no_origin.push(("Gremlet-Client", "web"));
    assert_eq!(
        send(&app, Method::POST, "/v1/issues", &no_origin, issue)
            .await
            .status,
        StatusCode::CREATED
    );

    let signed_out = send(&app, Method::DELETE, "/v1/session", &no_origin, None).await;
    assert_eq!(signed_out.status, StatusCode::NO_CONTENT);
    assert!(
        signed_out
            .header("set-cookie")
            .is_some_and(|value| value.contains("Max-Age=0"))
    );
    assert_eq!(
        send(
            &app,
            Method::GET,
            "/v1/session",
            &[("Cookie", cookie.as_str())],
            None
        )
        .await
        .status,
        StatusCode::UNAUTHORIZED
    );
    test.drop().await;
}

#[tokio::test]
async fn desktop_origins_get_cors_for_bearer_requests_only() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let app = app(&test);
    let (cookie, _) = set_up(&test, &app).await;
    let token = sign_in(&app, "native").await.json()["token"]
        .as_str()
        .expect("token")
        .to_owned();
    let bearer = format!("Bearer {token}");

    let preflight = send(
        &app,
        Method::OPTIONS,
        "/v1/issues",
        &[
            ("Origin", "tauri://localhost"),
            ("Access-Control-Request-Method", "POST"),
            (
                "Access-Control-Request-Headers",
                "authorization, gremlet-organization",
            ),
        ],
        None,
    )
    .await;
    assert_eq!(preflight.status, StatusCode::NO_CONTENT);
    assert_eq!(
        preflight.header("access-control-allow-origin"),
        Some("tauri://localhost")
    );
    assert!(
        preflight
            .header("access-control-allow-headers")
            .is_some_and(|value| value.contains("Gremlet-Organization"))
    );
    assert!(
        preflight
            .header("access-control-allow-credentials")
            .is_none()
    );

    for origin in [
        "tauri://localhost",
        "http://tauri.localhost",
        "https://tauri.localhost",
    ] {
        let reply = send(
            &app,
            Method::GET,
            "/v1/session",
            &[("Origin", origin), ("Authorization", bearer.as_str())],
            None,
        )
        .await;
        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.header("access-control-allow-origin"), Some(origin));
        assert!(reply.header("access-control-allow-credentials").is_none());
    }

    let sign_in_from_desktop = send(
        &app,
        Method::POST,
        "/v1/sessions",
        &[("Origin", "tauri://localhost")],
        Some(json!({ "email": "admin@example.com", "password": PASSWORD, "client": "native" })),
    )
    .await;
    assert_eq!(sign_in_from_desktop.status, StatusCode::CREATED);
    assert_eq!(
        sign_in_from_desktop.header("access-control-allow-origin"),
        Some("tauri://localhost")
    );

    let by_cookie = send(
        &app,
        Method::GET,
        "/v1/session",
        &[("Origin", "tauri://localhost"), ("Cookie", cookie.as_str())],
        None,
    )
    .await;
    assert!(
        by_cookie.header("access-control-allow-origin").is_none(),
        "never for cookie sessions"
    );

    let elsewhere = send(
        &app,
        Method::GET,
        "/v1/session",
        &[
            ("Origin", "https://evil.example"),
            ("Authorization", bearer.as_str()),
        ],
        None,
    )
    .await;
    assert!(elsewhere.header("access-control-allow-origin").is_none());
    test.drop().await;
}

/// Reads server-sent events until one named `name` arrives.
struct Events {
    body: Body,
    buffer: String,
}

impl Events {
    async fn next(&mut self) -> (String, Option<String>, Value) {
        self.next_within(Duration::from_secs(10)).await
    }

    async fn next_within(&mut self, wait: Duration) -> (String, Option<String>, Value) {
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
            let frame = tokio::time::timeout(wait, self.body.frame())
                .await
                .expect("an event in time")
                .expect("the stream is open")
                .expect("a frame");
            if let Ok(bytes) = frame.into_data() {
                self.buffer.push_str(&String::from_utf8_lossy(&bytes));
            }
        }
    }

    /// Whether the server ends the stream within `wait`, whatever it sends before.
    async fn ends_within(&mut self, wait: Duration) -> bool {
        tokio::time::timeout(wait, async {
            while let Some(frame) = self.body.frame().await {
                if frame.is_err() {
                    break;
                }
            }
        })
        .await
        .is_ok()
    }
}

async fn open_stream(app: &Router, uri: &str, headers: &[(&str, &str)]) -> Events {
    let response = app
        .clone()
        .oneshot(request(Method::GET, uri, headers, None))
        .await
        .expect("response");
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "text/event-stream");
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert_eq!(response.headers()["x-accel-buffering"], "no");
    Events {
        body: response.into_body(),
        buffer: String::new(),
    }
}

#[tokio::test]
async fn the_stream_sends_changes_and_resumes_from_a_cursor() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let app = app(&test);
    let (cookie, org) = set_up(&test, &app).await;
    let stream_uri = format!("/v1/stream?organization={org}&topics=org");

    let mut stream = open_stream(&app, &stream_uri, &[("Cookie", cookie.as_str())]).await;
    let (name, ready_id, ready) = stream.next().await;
    assert_eq!(name, "ready");
    let ready_id = ready_id.expect("ready carries the cursor");
    assert_eq!(ready["cursors"]["org"], json!(ready_id));

    let write = [
        ("Cookie", cookie.as_str()),
        ("Gremlet-Organization", org.as_str()),
        ("Gremlet-Client", "web"),
    ];
    let created = send(
        &app,
        Method::POST,
        "/v1/issues",
        &write,
        Some(json!({ "title": "Streamed" })),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED);
    let issue = created.json();

    let (name, change_id, change) = stream.next().await;
    assert_eq!(name, "change");
    assert_eq!(change["topic"], json!("org"));
    assert_eq!(change["entity_type"], json!("issue"));
    assert_eq!(change["operation"], json!("created"));
    assert_eq!(change["entity_id"], issue["id"]);
    assert_eq!(change["data"], issue);
    let change_id = change_id.expect("the last change of a transaction carries the cursor");
    drop(stream);

    let mut replay = open_stream(
        &app,
        &format!("/v1/stream?organization={org}&cursors={ready_id}"),
        &[("Cookie", cookie.as_str())],
    )
    .await;
    assert_eq!(replay.next().await.0, "ready");
    let (name, id, replayed) = replay.next().await;
    assert_eq!(
        (name.as_str(), id.as_deref(), &replayed["entity_id"]),
        ("change", Some(change_id.as_str()), &issue["id"])
    );
    drop(replay);

    let mut resumed = open_stream(
        &app,
        &stream_uri,
        &[
            ("Cookie", cookie.as_str()),
            ("Last-Event-ID", change_id.as_str()),
        ],
    )
    .await;
    let (name, id, _) = resumed.next().await;
    assert_eq!(
        (name.as_str(), id.as_deref()),
        ("ready", Some(change_id.as_str()))
    );
    send(
        &app,
        Method::POST,
        "/v1/issues",
        &write,
        Some(json!({ "title": "Second" })),
    )
    .await;
    let (name, _, second) = resumed.next().await;
    assert_eq!(
        (name.as_str(), &second["data"]["title"]),
        ("change", &json!("Second")),
        "nothing before the cursor is replayed"
    );
    drop(resumed);

    let mut reset = open_stream(
        &app,
        &format!("/v1/stream?organization={org}&cursors=org:999999999999"),
        &[("Cookie", cookie.as_str())],
    )
    .await;
    let (name, _, data) = reset.next().await;
    assert_eq!((name.as_str(), data), ("reset", json!({ "topic": "org" })));
    assert_eq!(reset.next().await.0, "ready");
    drop(reset);

    let bad = send(
        &app,
        Method::GET,
        &format!("/v1/stream?organization={org}&topics=issue"),
        &[("Cookie", cookie.as_str())],
        None,
    )
    .await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
    let anonymous = send(&app, Method::GET, &stream_uri, &[], None).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    test.drop().await;
}

#[tokio::test]
async fn the_stream_shows_only_the_organization_it_was_opened_for() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let app = app(&test);
    let alpha = test.organization("alpha", "ALP").await;
    let bravo = test.organization("bravo", "BRV").await;
    let alpha_bearer = format!("Bearer {}", alpha.token);
    let bravo_bearer = format!("Bearer {}", bravo.token);
    let alpha_org = alpha.id.to_string();
    let bravo_org = bravo.id.to_string();

    let foreign = send(
        &app,
        Method::GET,
        &format!("/v1/stream?organization={bravo_org}"),
        &[("Authorization", alpha_bearer.as_str())],
        None,
    )
    .await;
    assert_eq!(
        foreign.status,
        StatusCode::NOT_FOUND,
        "another organization's stream does not exist"
    );

    let mut stream = open_stream(
        &app,
        "/v1/stream",
        &[
            ("Authorization", alpha_bearer.as_str()),
            ("Gremlet-Organization", alpha_org.as_str()),
        ],
    )
    .await;
    assert_eq!(stream.next().await.0, "ready");
    send(
        &app,
        Method::POST,
        "/v1/issues",
        &[
            ("Authorization", bravo_bearer.as_str()),
            ("Gremlet-Organization", bravo_org.as_str()),
        ],
        Some(json!({ "title": "Bravo's" })),
    )
    .await;
    send(
        &app,
        Method::POST,
        "/v1/issues",
        &[
            ("Authorization", alpha_bearer.as_str()),
            ("Gremlet-Organization", alpha_org.as_str()),
        ],
        Some(json!({ "title": "Alpha's" })),
    )
    .await;
    let (name, _, change) = stream.next().await;
    assert_eq!(
        (name.as_str(), &change["data"]["title"]),
        ("change", &json!("Alpha's"))
    );
    drop(stream);
    test.drop().await;
}

/// US-03 test 4: inviting, accepting, a role change, and a private project, through the
/// public API with each person's own token, with the same results as the operations give.
#[tokio::test]
async fn us_03_4_invitations_roles_and_visibility_work_through_the_public_api() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let app = app(&test);
    let (_, org) = set_up(&test, &app).await;
    let admin = sign_in(&app, "cli").await.json()["token"]
        .as_str()
        .expect("bearer token")
        .to_owned();
    let admin_bearer = format!("Bearer {admin}");
    let as_admin = [
        ("Authorization", admin_bearer.as_str()),
        ("Gremlet-Organization", org.as_str()),
    ];

    let created = send(
        &app,
        Method::POST,
        "/v1/invitations",
        &as_admin,
        Some(json!({ "role": "member", "email": "dana@example.com" })),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.text);
    let token = created.json()["token"].as_str().expect("token").to_owned();
    let preview = send(
        &app,
        Method::POST,
        "/v1/invitations/preview",
        &[],
        Some(json!({ "token": token })),
    )
    .await;
    assert_eq!(preview.status, StatusCode::OK, "{}", preview.text);
    assert_eq!(preview.json()["organization_name"], "Acme");
    assert_eq!(
        preview.json().get("email"),
        None,
        "the link never shows the address it is bound to: {}",
        preview.text
    );
    assert_eq!(preview.header("cache-control"), Some("no-store"));

    let accept = |token: &str| {
        json!({ "token": token, "email": "dana@example.com", "name": "Dana",
            "password": PASSWORD, "client": "cli" })
    };
    let accepted = send(
        &app,
        Method::POST,
        "/v1/invitations/accept",
        &[],
        Some(accept(&token)),
    )
    .await;
    assert_eq!(accepted.status, StatusCode::CREATED, "{}", accepted.text);
    assert_eq!(accepted.json()["organizations"][0]["role"], "member");
    let again = send(
        &app,
        Method::POST,
        "/v1/invitations/accept",
        &[],
        Some(accept(&token)),
    )
    .await;
    assert_eq!(
        again.status,
        StatusCode::NOT_FOUND,
        "the link works once: {}",
        again.text
    );
    let member_bearer = format!(
        "Bearer {}",
        accepted.json()["token"].as_str().expect("bearer token")
    );
    let member_id = accepted.json()["organizations"][0]["member_id"]
        .as_str()
        .expect("member id")
        .to_owned();
    let as_member = [
        ("Authorization", member_bearer.as_str()),
        ("Gremlet-Organization", org.as_str()),
    ];

    let private = send(
        &app,
        Method::POST,
        "/v1/projects",
        &as_admin,
        Some(json!({ "name": "Closed", "key": "SHUT", "visibility": "private" })),
    )
    .await;
    assert_eq!(private.status, StatusCode::CREATED, "{}", private.text);
    let private_id = private.json()["id"].as_str().expect("id").to_owned();
    let hidden = send(
        &app,
        Method::GET,
        &format!("/v1/projects/{private_id}"),
        &as_member,
        None,
    )
    .await;
    let missing = send(
        &app,
        Method::GET,
        "/v1/projects/prj_019ad6a0c3e47b2a9f1d5e8c4b7a6dff",
        &as_member,
        None,
    )
    .await;
    assert_eq!(hidden.status, StatusCode::NOT_FOUND);
    assert_eq!(
        hidden.text, missing.text,
        "a hidden project answers as a missing one"
    );
    let listed = send(&app, Method::GET, "/v1/projects", &as_member, None).await;
    assert!(!listed.text.contains(&private_id), "{}", listed.text);

    let refused = send(
        &app,
        Method::POST,
        "/v1/invitations",
        &as_member,
        Some(json!({ "role": "member" })),
    )
    .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.text);
    let grant = json!({ "project_id": private_id, "member_id": member_id });
    let refused = send(
        &app,
        Method::POST,
        "/v1/access-grants",
        &as_member,
        Some(grant.clone()),
    )
    .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.text);
    let granted = send(
        &app,
        Method::POST,
        "/v1/access-grants",
        &as_admin,
        Some(grant),
    )
    .await;
    assert_eq!(granted.status, StatusCode::OK, "{}", granted.text);
    let listed = send(
        &app,
        Method::GET,
        &format!("/v1/access-grants?project_id={private_id}"),
        &as_admin,
        None,
    )
    .await;
    assert_eq!(
        listed.json()["items"][0]["member_id"],
        member_id,
        "the grant is recorded: {}",
        listed.text
    );
    // A grant opens nothing by itself yet: the reads that honour it come with the run-reach
    // work, which reads a project's visibility for the granting member.
    let seen = send(
        &app,
        Method::GET,
        &format!("/v1/projects/{private_id}"),
        &as_member,
        None,
    )
    .await;
    assert_eq!(seen.status, StatusCode::NOT_FOUND, "{}", seen.text);

    let promoted = send(
        &app,
        Method::POST,
        &format!("/v1/members/{member_id}"),
        &as_admin,
        Some(json!({ "role": "admin" })),
    )
    .await;
    assert_eq!(promoted.status, StatusCode::OK, "{}", promoted.text);
    assert_eq!(promoted.json()["role"], "admin");
    let own = send(
        &app,
        Method::POST,
        &format!("/v1/members/{member_id}"),
        &as_member,
        Some(json!({ "role": "member" })),
    )
    .await;
    assert_eq!(
        own.status,
        StatusCode::FORBIDDEN,
        "nobody changes their own role: {}",
        own.text
    );
    test.drop().await;
}

/// An open stream ends at its next heartbeat once its member's role changed, so a demoted admin
/// stops receiving what only admins may read; the client reconnects with the new role. A
/// stream whose member is unchanged carries on.
#[tokio::test]
async fn a_stream_ends_at_its_heartbeat_once_its_members_role_changed() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let app = app(&test);
    let (cookie, org) = set_up(&test, &app).await;
    let owner = sign_in(&app, "cli").await.json()["token"]
        .as_str()
        .expect("bearer token")
        .to_owned();
    let owner_bearer = format!("Bearer {owner}");
    let as_owner = [
        ("Authorization", owner_bearer.as_str()),
        ("Gremlet-Organization", org.as_str()),
    ];
    let created = send(
        &app,
        Method::POST,
        "/v1/invitations",
        &as_owner,
        Some(json!({ "role": "admin" })),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.text);
    let accepted = send(
        &app,
        Method::POST,
        "/v1/invitations/accept",
        &[],
        Some(
            json!({ "token": created.json()["token"], "email": "ada@example.com",
            "name": "Ada", "password": PASSWORD, "client": "cli" }),
        ),
    )
    .await;
    assert_eq!(accepted.status, StatusCode::CREATED, "{}", accepted.text);
    let ada_bearer = format!(
        "Bearer {}",
        accepted.json()["token"].as_str().expect("bearer token")
    );
    let ada = accepted.json()["organizations"][0]["member_id"]
        .as_str()
        .expect("member id")
        .to_owned();
    let stream_uri = format!("/v1/stream?organization={org}&topics=org");
    let mut admins =
        open_stream(&app, &stream_uri, &[("Authorization", ada_bearer.as_str())]).await;
    let mut owners = open_stream(&app, &stream_uri, &[("Cookie", cookie.as_str())]).await;
    assert_eq!(admins.next().await.0, "ready");
    assert_eq!(owners.next().await.0, "ready");

    let demoted = send(
        &app,
        Method::POST,
        &format!("/v1/members/{ada}"),
        &as_owner,
        Some(json!({ "role": "member" })),
    )
    .await;
    assert_eq!(demoted.status, StatusCode::OK, "{}", demoted.text);
    assert!(
        admins.ends_within(Duration::from_secs(20)).await,
        "the demoted admin's stream ends at its next heartbeat"
    );
    loop {
        let (name, _, _) = owners.next_within(Duration::from_secs(20)).await;
        if name == "heartbeat" {
            break;
        }
    }
    test.drop().await;
}
