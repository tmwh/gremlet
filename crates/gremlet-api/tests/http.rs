//! The REST surface generated from the registry, end to end over HTTP semantics.

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use gremlet_ops::HttpMethod;
use gremlet_ops::testing::{EXAMPLE_ORGANIZATION, TestPlatform};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

struct Reply {
    status: StatusCode,
    content_type: String,
    headers: axum::http::HeaderMap,
    text: String,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap_or_else(|_| panic!("JSON body: {}", self.text))
    }
}

async fn send(
    app: &Router,
    method: Method,
    uri: &str,
    auth: Option<(&str, &str)>,
    body: Option<Value>,
) -> Reply {
    let mut request = Request::builder().method(method).uri(uri);
    if let Some((token, org)) = auth {
        request = request
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header("Gremlet-Organization", org);
    }
    let request = match body {
        Some(body) => request
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string())),
        None => request.body(Body::empty()),
    }
    .expect("request");
    let response = app.clone().oneshot(request).await.expect("response");
    let status = response.status();
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let headers = response.headers().clone();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    Reply {
        status,
        content_type,
        headers,
        text: String::from_utf8_lossy(&bytes).into_owned(),
    }
}

#[tokio::test]
async fn health_reports_build_identity_even_when_the_database_is_unavailable() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let app = gremlet_api::health_router(test.platform.clone());
    let expected = |status| {
        json!({
            "status": status,
            "version": env!("CARGO_PKG_VERSION"),
            "commit": option_env!("GREMLET_BUILD_COMMIT").filter(|commit| !commit.is_empty()),
        })
    };

    let health = send(&app, Method::GET, "/healthz", None, None).await;
    assert_eq!(
        (health.status, health.json()),
        (StatusCode::OK, expected("ok"))
    );

    test.database().pool().close().await;
    let health = send(&app, Method::GET, "/healthz", None, None).await;
    assert_eq!(
        (health.status, health.json()),
        (StatusCode::SERVICE_UNAVAILABLE, expected("unavailable"))
    );
    test.drop().await;
}

#[tokio::test]
async fn the_generated_routes_serve_the_operations() {
    let Some(test) = TestPlatform::with_fake_github().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let bravo = test.organization("bravo", "BRV").await;
    let alpha_org = alpha.id.to_string();
    let auth = Some((alpha.token.as_str(), alpha_org.as_str()));
    let app = gremlet_api::router(test.platform.clone());

    let created = send(
        &app,
        Method::POST,
        "/v1/issues",
        auth,
        Some(json!({ "title": "From HTTP" })),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.text);
    assert_eq!(created.json()["key"], "ALP-1");

    let listed = send(
        &app,
        Method::GET,
        "/v1/issues?status=todo&limit=10",
        auth,
        None,
    )
    .await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.text);
    assert_eq!(listed.json()["items"][0]["title"], "From HTTP");

    let organization = send(&app, Method::GET, "/v1/organization", auth, None).await;
    assert_eq!(organization.json()["slug"], "alpha");

    // The machine whose code worker_pairing.confirm's example confirms.
    test.open_worker_pairing("K7Q4MXAB", "example-host").await;
    // The machine whose code worker_pairing.lookup's example looks at.
    test.open_worker_pairing("P4RX7KQM", "lookup-host").await;
    // The token whose id enrollment_token.revoke's example revokes.
    test.enrollment_token_fixture(alpha.id, "enr_019ad6a0c3e47b2a9f1d5e8c4b7a6d30")
        .await;
    // The token whose id api_token.revoke's example revokes.
    test.api_token_fixture(&alpha, "tok_019ad6a0c3e47b2a9f1d5e8c4b7a6d30")
        .await;
    // The projects, teams, and agents the structure operations' examples name.
    test.structure_fixtures(&alpha).await;
    test.context_fixtures(&alpha).await;
    // The files the Drive operations' examples name.
    test.drive_fixtures(&alpha).await;
    test.secret_fixtures(&alpha).await;
    test.guardrail_fixtures(&alpha).await;
    // The notification and push subscription the notification operations' examples name.
    test.notification_fixtures(&alpha).await;
    // The worker and accounts the account operations' examples name.
    test.account_fixtures(&alpha).await;
    // The teams, worker, and move the relocation operations' examples name.
    test.relocation_fixtures(&alpha).await;
    // The terminal the workspace terminal operations' examples name, in the workspace of the
    // structure fixtures' first issue on the login fixtures' worker.
    test.terminal_fixtures(&alpha).await;
    // The leftovers the leftover operations' examples take and discard, in that workspace.
    test.leftover_fixtures(&alpha).await;
    // The change report the issue change operations' examples read.
    test.change_fixtures(&alpha).await;
    // The worker worker.remove's example removes.
    test.worker_remove_fixture(&alpha).await;
    // The instance's GitHub App and the installation the GitHub operations' examples name.
    test.github_fixtures(&alpha, None).await;
    test.pull_request_fixture(&alpha).await;
    // The template and member the template operations' examples name.
    test.template_fixtures(&alpha).await;
    // The member member.password_reset's example names.
    test.people_fixtures(&alpha).await;
    // The CLI sign-ins the device request operations' examples name, the MCP client's requests
    // the oauth_request operations' examples name, and the sign-in oauth_authorization.revoke's
    // example ends.
    test.device_request_fixtures().await;
    test.authorization_request_fixtures().await;
    test.oauth_authorization_fixture(&alpha, "oau_019ad6a0c3e47b2a9f1d5e8c4b7a6d30")
        .await;
    // The member and invitation the member, invitation, and access grant examples name.
    test.access_fixtures(&alpha).await;
    let registry = gremlet_ops::Registry::standard();
    for def in registry.definitions().filter(|def| def.exposure.api) {
        let mut example: Value = serde_json::from_str(
            &def.example
                .replace(EXAMPLE_ORGANIZATION, &alpha.id.to_string()),
        )
        .expect("example");
        let mut path = def.http.path.to_owned();
        for name in def.http.path_parameters() {
            let value = example
                .as_object_mut()
                .and_then(|object| object.remove(name))
                .expect("the example names its path parameters");
            path = path.replace(
                &format!("{{{name}}}"),
                value.as_str().expect("an identifier"),
            );
        }
        let reply = match def.http.method {
            HttpMethod::Get => {
                let query: Vec<String> = example
                    .as_object()
                    .expect("object")
                    .iter()
                    .map(|(k, v)| {
                        format!(
                            "{k}={}",
                            v.as_str().map_or_else(|| v.to_string(), str::to_owned)
                        )
                    })
                    .collect();
                send(
                    &app,
                    Method::GET,
                    &format!("{path}?{}", query.join("&")),
                    auth,
                    None,
                )
                .await
            }
            HttpMethod::Post => send(&app, Method::POST, &path, auth, Some(example)).await,
        };
        assert_eq!(
            reply.status.as_u16(),
            def.http.status,
            "{} over HTTP: {}",
            def.name,
            reply.text
        );
        assert_eq!(reply.content_type, "application/json");
    }

    let cases = [
        (
            Method::GET,
            "/v1/issues",
            None,
            None,
            StatusCode::UNAUTHORIZED,
            "unauthenticated",
        ),
        (
            Method::GET,
            "/v1/issues",
            Some(("nope", alpha_org.as_str())),
            None,
            StatusCode::UNAUTHORIZED,
            "unauthenticated",
        ),
        (
            Method::GET,
            "/v1/issues",
            Some((alpha.token.as_str(), "org_1")),
            None,
            StatusCode::BAD_REQUEST,
            "invalid_input",
        ),
        (
            Method::GET,
            "/v1/issues?limit=500",
            auth,
            None,
            StatusCode::BAD_REQUEST,
            "invalid_input",
        ),
        (
            Method::GET,
            "/v1/issues?colour=red",
            auth,
            None,
            StatusCode::BAD_REQUEST,
            "invalid_input",
        ),
        (
            Method::POST,
            "/v1/issues",
            auth,
            Some(json!([1])),
            StatusCode::BAD_REQUEST,
            "invalid_input",
        ),
        (
            Method::POST,
            "/v1/issues",
            auth,
            Some(json!({ "title": "" })),
            StatusCode::BAD_REQUEST,
            "invalid_input",
        ),
        (
            Method::GET,
            "/v1/nothing-here",
            auth,
            None,
            StatusCode::NOT_FOUND,
            "not_found",
        ),
        (
            Method::DELETE,
            "/v1/issues",
            auth,
            None,
            StatusCode::METHOD_NOT_ALLOWED,
            "",
        ),
    ];
    for (method, uri, auth, body, status, code) in cases {
        let reply = send(&app, method.clone(), uri, auth, body).await;
        assert_eq!(reply.status, status, "{method} {uri}: {}", reply.text);
        if !code.is_empty() {
            assert_eq!(reply.content_type, "application/problem+json");
            assert_eq!(reply.json()["code"], code, "{method} {uri}");
        }
    }

    let bravo_org = bravo.id.to_string();
    let switched = send(
        &app,
        Method::GET,
        "/v1/issues",
        Some((alpha.token.as_str(), bravo_org.as_str())),
        None,
    )
    .await;
    assert_eq!(
        switched.status,
        StatusCode::NOT_FOUND,
        "alpha's token cannot act in bravo"
    );

    let page = send(&app, Method::GET, "/", None, None).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(
        page.content_type.starts_with("text/html"),
        "{}",
        page.content_type
    );
    for (what, reply) in [
        ("the index page", &page),
        ("an API reply", &created),
        (
            "a refusal",
            &send(&app, Method::GET, "/v1/issues", None, None).await,
        ),
    ] {
        assert_eq!(
            reply
                .headers
                .get(header::X_CONTENT_TYPE_OPTIONS)
                .map(|v| v.as_bytes()),
            Some(&b"nosniff"[..]),
            "{what}"
        );
        let policy = reply
            .headers
            .get(header::CONTENT_SECURITY_POLICY)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default();
        for directive in [
            "script-src 'self'",
            "object-src 'none'",
            "base-uri 'self'",
            "frame-ancestors 'none'",
            "img-src 'self' blob: data:",
            "connect-src 'self'",
        ] {
            assert!(
                policy.contains(directive),
                "{what}: {directive} in {policy}"
            );
        }
        assert!(
            !policy.contains("unsafe-inline'; img")
                || policy.contains("style-src 'self' 'unsafe-inline'")
        );
        assert!(
            !policy
                .split(';')
                .any(|part| part.trim().starts_with("script-src") && part.contains("unsafe")),
            "{what}: no unsafe script source in {policy}"
        );
    }
    let deep_link = send(&app, Method::GET, "/issues/ALP-1", None, None).await;
    assert_eq!(
        deep_link.text, page.text,
        "the app's own routes get index.html"
    );

    test.drop().await;
}
