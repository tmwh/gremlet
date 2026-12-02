//! US-27.3: what the API promises about lists and errors, checked once over the published
//! documents and over the API itself. The documents are the registry's own output, so a list
//! that grows without a bound cannot ship without a cursor, and a page of any list ends where the
//! next one begins.

use std::collections::BTreeSet;
use std::fs;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use gremlet_core::id::WorkerId;
use gremlet_ops::Registry;
use gremlet_ops::testing::OneWorker;
use gremlet_ops::testing::TestPlatform;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

/// The lists that take a limit and need no cursor, with what bounds each one.
const BOUNDED: &[(&str, &str)] = &[
    (
        "hold_list",
        "one active hold per scope; released holds are history read with include_released",
    ),
    (
        "team_queue",
        "a team's waiting issues: the work outstanding for one team, not its history",
    ),
    (
        "usage_summary",
        "groups over the time range the caller chose, at most 500",
    ),
];

/// The lists that grow without a bound and page with a cursor.
const PAGED: &[&str] = &["run_list", "relocation_list", "hire_list"];

/// The names a list may use for its paging token, in the request and in the response.
const TOKENS: &[(&str, &str)] = &[
    ("cursor", "next_cursor"),
    ("after", "next_after"),
    ("before", "next_before"),
    ("before_version", "next_version"),
];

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

async fn send(
    app: &Router,
    method: Method,
    uri: &str,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> Reply {
    let mut request = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, "gremlet.test");
    for (name, value) in headers {
        request = request.header(*name, *value);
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

fn api(test: &TestPlatform) -> Router {
    gremlet_api::router(test.platform.clone())
}

/// Sets the instance up and returns the bearer token of its owner and its organization.
async fn owner(test: &TestPlatform, app: &Router) -> (String, String) {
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
        Some(json!({
            "setup_code": code,
            "email": "Owner@Example.com",
            "name": "Ada Owner",
            "password": "correct horse battery",
            "organization": { "name": "Acme", "slug": "acme", "issue_prefix": "ACME" },
            "client": "cli",
        })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text);
    let body = reply.json();
    let token = body["token"].as_str().expect("a bearer token").to_owned();
    let org = body["organizations"][0]["id"]
        .as_str()
        .expect("the organization")
        .to_owned();
    (token, org)
}

fn schema_at<'a>(document: &'a Value, schema: &'a Value) -> &'a Value {
    match schema.get("$ref").and_then(Value::as_str) {
        Some(reference) => {
            let name = reference.rsplit('/').next().expect("a schema name");
            &document["components"]["schemas"][name]
        }
        None => schema,
    }
}

/// The names a request carries: the query parameters of a GET, the body's fields of a POST.
fn request_fields<'a>(document: &'a Value, operation: &'a Value) -> BTreeSet<String> {
    if let Some(body) = operation.get("requestBody") {
        let schema = schema_at(document, &body["content"]["application/json"]["schema"]);
        return schema["properties"]
            .as_object()
            .map(|properties| properties.keys().cloned().collect())
            .unwrap_or_default();
    }
    operation["parameters"]
        .as_array()
        .map(|parameters| {
            parameters
                .iter()
                .filter(|parameter| parameter["in"] == "query")
                .filter_map(|parameter| parameter["name"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// The names a successful response carries.
fn response_fields(document: &Value, operation: &Value) -> BTreeSet<String> {
    let Some(schema) = operation["responses"]["200"]["content"]["application/json"]
        .get("schema")
        .or_else(|| operation["responses"]["201"]["content"]["application/json"].get("schema"))
    else {
        return BTreeSet::new();
    };
    schema_at(document, schema)["properties"]
        .as_object()
        .map(|properties| properties.keys().cloned().collect())
        .unwrap_or_default()
}

/// The TypeScript type of a response schema, as the client generates it.
fn typescript_block<'a>(source: &'a str, name: &str) -> &'a str {
    let start = source
        .find(&format!("        {name}: "))
        .unwrap_or_else(|| panic!("the client has no type {name}"));
    let rest = &source[start..];
    let end = rest.find("\n        };").unwrap_or(rest.len());
    &rest[..end]
}

#[test]
fn every_list_that_grows_pages_with_a_cursor() {
    let registry = Registry::standard();
    let document = gremlet_ops::schema::openapi(&registry);
    let published: Value = serde_json::from_str(
        &fs::read_to_string("../../api/openapi.json").expect("the published document"),
    )
    .expect("openapi.json is JSON");
    assert_eq!(
        document, published,
        "api/openapi.json is what the registry makes"
    );
    let client = fs::read_to_string("../../packages/api-client/src/schema.gen.ts")
        .expect("the generated client");

    let mut paged = BTreeSet::new();
    for (path, methods) in document["paths"].as_object().expect("paths") {
        for (method, operation) in methods.as_object().expect("methods") {
            let name = operation["operationId"]
                .as_str()
                .unwrap_or_else(|| panic!("{method} {path} has an operation id"));
            let request = request_fields(&document, operation);
            let response = response_fields(&document, operation);
            if !request.contains("limit") || !response.contains("items") {
                continue;
            }
            let bounded = BOUNDED.iter().find(|(bounded, _)| *bounded == name);
            let pages = TOKENS
                .iter()
                .any(|(token, next)| request.contains(*token) && response.contains(*next));
            assert!(
                bounded.is_some() || pages,
                "{name} takes a limit and grows without a bound, so it needs a paging token and its \
                 next, or a line in BOUNDED saying what bounds it"
            );
            if bounded.is_some() {
                continue;
            }
            if !PAGED.contains(&name) {
                continue;
            }
            paged.insert(name.to_owned());
            let reference = operation["responses"]["200"]["content"]["application/json"]["schema"]
                ["$ref"]
                .as_str()
                .unwrap_or_else(|| panic!("{name} names its response schema"));
            let kind = reference.rsplit('/').next().expect("a schema name");
            assert!(
                typescript_block(&client, kind).contains("next_cursor"),
                "the TypeScript client's {kind} carries next_cursor"
            );
        }
    }
    assert_eq!(
        paged,
        PAGED.iter().map(|name| (*name).to_owned()).collect(),
        "the lists that page with a cursor are the ones this test names"
    );
}

/// Pages a list through the API and returns each page's keys and next cursor.
async fn pages(
    app: &Router,
    token: &str,
    org: &str,
    uri: &str,
    limit: u32,
    key: &str,
) -> Vec<Value> {
    let mut pages = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..10 {
        let mut target = format!(
            "{uri}{}limit={limit}",
            if uri.contains('?') { '&' } else { '?' }
        );
        if let Some(cursor) = &cursor {
            target.push_str(&format!("&cursor={cursor}"));
        }
        let reply = send(
            app,
            Method::GET,
            &target,
            &[
                ("Authorization", &format!("Bearer {token}")),
                ("Gremlet-Organization", org),
            ],
            None,
        )
        .await;
        assert_eq!(reply.status, StatusCode::OK, "{target}: {}", reply.text);
        let page = reply.json();
        assert!(
            page["items"].as_array().expect("items").len() <= limit as usize,
            "a page is never longer than the limit: {page}"
        );
        let keys: Vec<String> = page["items"]
            .as_array()
            .expect("items")
            .iter()
            .map(|item| item[key].as_str().unwrap_or_default().to_owned())
            .collect();
        cursor = page["next_cursor"].as_str().map(str::to_owned);
        pages.push(json!({ "keys": keys, "next": cursor.clone() }));
        if cursor.is_none() {
            break;
        }
    }
    pages
}

#[tokio::test]
async fn a_page_ends_where_the_next_begins() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let app = api(&test);
    let (token, org) = owner(&test, &app).await;
    let bearer = format!("Bearer {token}");
    let headers = [
        ("Authorization", bearer.as_str()),
        ("Gremlet-Organization", org.as_str()),
        ("Gremlet-Client", "web"),
    ];
    let post = |uri: &'static str, body: Value| {
        let app = &app;
        async move {
            let reply = send(app, Method::POST, uri, &headers, Some(body)).await;
            assert!(
                reply.status.is_success(),
                "POST {uri}: {} {}",
                reply.status,
                reply.text
            );
            reply.json()
        }
    };
    let project = post("/v1/projects", json!({ "name": "Runs", "key": "RSV" })).await;
    let manager = post(
        "/v1/teams",
        json!({
            "project_id": project["id"],
            "name": "Managers",
            "harness": "codex",
            "grants": [{ "capability": "staffing" }],
            "lead": { "name": "Gaffer", "role_description": "Leads the team." },
        }),
    )
    .await;
    let mut issues = Vec::new();
    for index in 0..5 {
        let worker = post(
            "/v1/teams",
            json!({
                "project_id": project["id"],
                "name": format!("Builders {index}"),
                "harness": "codex",
                "lead": { "name": "Rivet", "role_description": "Leads the team." },
            }),
        )
        .await;
        let issue = post(
            "/v1/issues",
            json!({
                "title": format!("Work {index}"),
                "project_id": project["id"],
                "assignee_team_id": worker["id"],
            }),
        )
        .await;
        issues.push(issue["id"].as_str().expect("an issue id").to_owned());
    }
    let org_id: gremlet_core::id::OrganizationId = org.parse().expect("an organization id");
    test.platform
        .orchestrate(org_id, &OneWorker(WorkerId::new()), test.platform.runs())
        .await
        .expect("a pass of the orchestrator");

    let runs = pages(&app, &token, &org, "/v1/runs", 2, "id").await;
    let keys: Vec<&str> = runs
        .iter()
        .flat_map(|page| page["keys"].as_array().expect("keys"))
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(keys.len(), 5, "every run is on exactly one page: {runs:?}");
    assert_eq!(
        keys.iter().collect::<BTreeSet<_>>().len(),
        5,
        "no run appears twice: {runs:?}"
    );
    assert_eq!(
        runs.iter().filter(|page| page["next"].is_null()).count(),
        1,
        "the last page is the only one without a next cursor: {runs:?}"
    );

    for issue in &issues {
        post(
            "/v1/hires",
            json!({ "team_id": manager["id"], "child_key": "dev", "issue": issue }),
        )
        .await;
    }
    let hires = pages(&app, &token, &org, "/v1/hires", 2, "id").await;
    let keys: Vec<&str> = hires
        .iter()
        .flat_map(|page| page["keys"].as_array().expect("keys"))
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(
        keys.len(),
        5,
        "every hire is on exactly one page: {hires:?}"
    );
    assert_eq!(
        keys.iter().collect::<BTreeSet<_>>().len(),
        5,
        "no hire appears twice: {hires:?}"
    );
    test.drop().await;
}

#[tokio::test]
async fn the_common_errors_are_problem_documents() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let app = api(&test);
    let (token, org) = owner(&test, &app).await;
    let bearer = format!("Bearer {token}");
    let organization = ("Gremlet-Organization", org.as_str());
    let cases = [
        (
            Method::GET,
            "/v1/issues/iss_019ad6a0c3e47b2a9f1d5e8c4b7a6d30".to_owned(),
            None,
            vec![organization, ("Authorization", bearer.as_str())],
            StatusCode::NOT_FOUND,
            "not_found",
        ),
        (
            Method::GET,
            "/v1/issues".to_owned(),
            None,
            vec![organization],
            StatusCode::UNAUTHORIZED,
            "unauthenticated",
        ),
        (
            Method::POST,
            "/v1/issues".to_owned(),
            Some(json!({ "title": "" })),
            vec![organization, ("Authorization", bearer.as_str())],
            StatusCode::BAD_REQUEST,
            "invalid_input",
        ),
    ];
    for (method, uri, body, headers, status, code) in cases {
        let reply = send(&app, method.clone(), &uri, &headers, body.clone()).await;
        assert_eq!(reply.status, status, "{method} {uri}: {}", reply.text);
        assert_eq!(
            reply.header("content-type"),
            Some("application/problem+json"),
            "{method} {uri}: a problem document"
        );
        let problem = reply.json();
        assert_eq!(problem["status"], status.as_u16(), "{problem}");
        assert_eq!(problem["code"], code, "{problem}");
        assert!(problem["title"].is_string(), "{problem}");
        assert!(problem["detail"].is_string(), "{problem}");
        assert_eq!(problem["type"], "about:blank", "{problem}");
    }
    test.drop().await;
}

#[tokio::test]
async fn a_rate_limited_route_says_when_to_try_again() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let app = api(&test);
    let (_, org) = owner(&test, &app).await;
    let attempt = || async {
        send(
            &app,
            Method::POST,
            "/v1/sessions",
            &[("Gremlet-Client", "web")],
            Some(json!({
                "email": "owner@example.com",
                "password": "not the password",
                "client": "cli",
            })),
        )
        .await
    };
    let mut limited = None;
    for _ in 0..12 {
        let reply = attempt().await;
        if reply.status == StatusCode::TOO_MANY_REQUESTS {
            limited = Some(reply);
            break;
        }
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{}", reply.text);
    }
    let limited = limited.expect("repeated failures are rate limited");
    assert_eq!(
        limited.header("content-type"),
        Some("application/problem+json")
    );
    assert_eq!(limited.json()["code"], "rate_limited");
    let wait = limited
        .header("retry-after")
        .and_then(|value| value.parse::<u64>().ok())
        .expect("Retry-After is a number of seconds");
    assert!(
        wait > 0,
        "the wait is a number of seconds to come back after"
    );

    let anonymous = send(
        &app,
        Method::GET,
        "/v1/issues",
        &[
            ("Authorization", "Bearer not-a-real-token"),
            ("Gremlet-Organization", org.as_str()),
        ],
        None,
    )
    .await;
    assert_eq!(
        anonymous.status,
        StatusCode::UNAUTHORIZED,
        "{}",
        anonymous.text
    );
    test.drop().await;
}
