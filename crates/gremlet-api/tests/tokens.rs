//! Personal access tokens and the CLI's device sign-in over HTTP (architecture section 10.1,
//! ADR-0041): one check for REST, the
//! change stream, and the session read; audiences, scopes, and session-only operations; a token
//! never carrying more than its member's role at the time of the call; revocation on the next
//! request; and the limit on credentials that are not valid.

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use gremlet_core::id::{MemberId, UserId};
use gremlet_core::model::Via;
use gremlet_ops::credentials::{Audience, SCOPES, TOKENS_NEVER_CALL};
use gremlet_ops::schema::SESSION_COOKIE;
use gremlet_ops::testing::{TestOrganization, TestPlatform};
use gremlet_ops::{Platform, Registry, new_session_token};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use time::{Duration, OffsetDateTime};
use tower::ServiceExt;
use uuid::Uuid;

struct Client {
    app: Router,
    address: &'static str,
}

impl Client {
    fn new(platform: std::sync::Arc<Platform>, address: &'static str) -> Self {
        Self {
            app: gremlet_api::router(platform),
            address,
        }
    }

    fn request(
        &self,
        method: Method,
        uri: &str,
        bearer: &str,
        org: Option<&str>,
        body: Option<Value>,
    ) -> Request<Body> {
        let mut request = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {bearer}"))
            .header("x-forwarded-for", self.address);
        if let Some(org) = org {
            request = request.header("Gremlet-Organization", org);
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
        &self,
        method: Method,
        uri: &str,
        bearer: &str,
        org: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let response = self
            .app
            .clone()
            .oneshot(self.request(method, uri, bearer, org, body))
            .await
            .expect("response");
        let status = response.status();
        let bytes = response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes();
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let json = if text.is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or_else(|_| panic!("JSON body: {text}"))
        };
        (status, json)
    }

    /// The status of opening the change stream, without reading the stream.
    async fn stream(&self, bearer: &str, query: &str) -> StatusCode {
        self.app
            .clone()
            .oneshot(self.request(
                Method::GET,
                &format!("/v1/stream{query}"),
                bearer,
                None,
                None,
            ))
            .await
            .expect("response")
            .status()
    }

    /// A form post to an OAuth endpoint, without a credential.
    async fn form(&self, uri: &str, fields: &[(&str, &str)]) -> (StatusCode, Value) {
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(fields)
            .finish();
        let request = Request::builder()
            .method(Method::POST)
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header("x-forwarded-for", self.address)
            .body(Body::from(body))
            .expect("request");
        let response = self.app.clone().oneshot(request).await.expect("response");
        let status = response.status();
        assert_eq!(
            response
                .headers()
                .get(header::CACHE_CONTROL)
                .map(|v| v.to_str().expect("a header")),
            Some("no-store")
        );
        let bytes = response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes();
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let json = if text.is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or_else(|_| panic!("JSON body: {text}"))
        };
        (status, json)
    }

    /// Starts a device sign-in for the CLI and returns its device code and user code.
    async fn start_device(&self, scope: &str) -> (String, String) {
        let (status, started) = self
            .form(
                "/oauth/device_authorization",
                &[("client_id", "gremlet-cli"), ("scope", scope)],
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{started}");
        (
            started["device_code"]
                .as_str()
                .expect("a device code")
                .to_owned(),
            started["user_code"]
                .as_str()
                .expect("a user code")
                .to_owned(),
        )
    }

    /// Polls the token endpoint once with a device code.
    async fn poll(&self, device_code: &str) -> (StatusCode, Value) {
        self.form(
            "/oauth/token",
            &[
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ("client_id", "gremlet-cli"),
                ("device_code", device_code),
            ],
        )
        .await
    }

    /// Asks for a new token pair with a refresh token.
    async fn refresh(&self, refresh_token: &str) -> (StatusCode, Value) {
        self.form(
            "/oauth/token",
            &[
                ("grant_type", "refresh_token"),
                ("client_id", "gremlet-cli"),
                ("refresh_token", refresh_token),
            ],
        )
        .await
    }

    /// A personal access token made with a session.
    async fn token(&self, org: &TestOrganization, audiences: &[&str], scopes: &[&str]) -> String {
        let org_id = org.id.to_string();
        let (status, created) = self
            .send(
                Method::POST,
                "/v1/api-tokens",
                &org.token,
                Some(&org_id),
                Some(json!({ "name": "test", "audiences": audiences, "scopes": scopes })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{created}");
        created["token"].as_str().expect("the token").to_owned()
    }
}

/// The status and headers-free text of a stream until it ends, or until a heartbeat arrives:
/// whether it ended, and what it sent.
async fn follow_stream(client: &Client, bearer: &str) -> (bool, String) {
    let response = client
        .app
        .clone()
        .oneshot(client.request(Method::GET, "/v1/stream", bearer, None, None))
        .await
        .expect("response");
    assert_eq!(response.status(), StatusCode::OK);
    let mut body = response.into_body();
    let mut seen = String::new();
    tokio::time::timeout(std::time::Duration::from_secs(40), async {
        while let Some(frame) = body.frame().await {
            if let Ok(data) = frame.expect("a frame").into_data() {
                seen.push_str(&String::from_utf8_lossy(&data));
                if seen.contains("event: heartbeat") {
                    return (false, seen);
                }
            }
        }
        (true, seen)
    })
    .await
    .expect("the stream ends or sends a heartbeat within 40 seconds")
}

/// A path template with every parameter filled in.
fn filled(path: &str) -> String {
    path.split('/')
        .map(|segment| {
            if segment.starts_with('{') {
                "x"
            } else {
                segment
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Another person in `org` with `role`, and their session token.
async fn member(
    test: &TestPlatform,
    org: &TestOrganization,
    name: &str,
    role: &str,
) -> (MemberId, String) {
    let system = test.database().system();
    let user_id = UserId::new();
    let member_id = MemberId::new();
    let session = new_session_token();
    system
        .create_user(user_id.uuid(), &format!("{name}@example.test"), name, None)
        .await
        .expect("a user is created");
    system
        .create_session(
            Uuid::now_v7(),
            user_id.uuid(),
            &session.hash,
            "cli",
            OffsetDateTime::now_utc() + Duration::days(1),
        )
        .await
        .expect("a session is created");
    system
        .add_member(member_id.uuid(), org.id.uuid(), user_id.uuid(), role)
        .await
        .expect("a member is added");
    (member_id, session.token)
}

#[tokio::test]
async fn a_token_acts_as_its_member_within_its_audience_and_scopes() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let bravo = test.organization("bravo", "BRV").await;
    let (alpha_org, bravo_org) = (alpha.id.to_string(), bravo.id.to_string());
    let client = Client::new(test.platform.clone(), "198.51.100.10");

    let org_id = alpha.id.to_string();
    let (status, created) = client
        .send(
            Method::POST,
            "/v1/api-tokens",
            &alpha.token,
            Some(&org_id),
            Some(json!({ "name": "laptop", "audiences": ["api", "api"], "scopes": ["issues", "read"] })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let token = created["token"].as_str().unwrap().to_owned();
    assert!(token.starts_with(&format!("gremlet_pat_{}_", alpha.id.uuid().simple())));
    assert_eq!(created["api_token"]["audiences"], json!(["api"]));
    assert_eq!(created["api_token"]["scopes"], json!(["issues", "read"]));
    assert_eq!(created["api_token"]["last4"], token[token.len() - 4..]);

    let (status, issue) = client
        .send(
            Method::POST,
            "/v1/issues",
            &token,
            None,
            Some(json!({ "title": "By token" })),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "a token names its own organization: {issue}"
    );
    assert_eq!(issue["key"], "ALP-1");
    let (status, _) = client
        .send(Method::GET, "/v1/issues", &token, Some(&alpha_org), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, error) = client
        .send(Method::GET, "/v1/issues", &token, Some(&bravo_org), None)
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{error}");

    let (status, listed) = client
        .send(
            Method::GET,
            "/v1/api-tokens",
            &alpha.token,
            Some(&alpha_org),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listed["items"].as_array().unwrap().len(), 1);
    assert!(
        !listed.to_string().contains(&token),
        "the list never shows a token"
    );
    let (_, bravo_list) = client
        .send(
            Method::GET,
            "/v1/api-tokens",
            &bravo.token,
            Some(&bravo_org),
            None,
        )
        .await;
    assert_eq!(
        bravo_list["items"],
        json!([]),
        "another organization lists nothing of it"
    );

    let secret = &token["gremlet_pat_".len() + 33..];
    let swapped = format!("gremlet_pat_{}_{secret}", bravo.id.uuid().simple());
    let forged = format!("gremlet_pat_{}_forged", alpha.id.uuid().simple());
    let (swapped_status, swapped_error) = client
        .send(Method::GET, "/v1/issues", &swapped, None, None)
        .await;
    let (forged_status, forged_error) = client
        .send(Method::GET, "/v1/issues", &forged, None, None)
        .await;
    assert_eq!(swapped_status, StatusCode::UNAUTHORIZED, "{swapped_error}");
    assert_eq!(
        (swapped_status, swapped_error),
        (forged_status, forged_error),
        "a valid secret under another organization's id is refused as a bad token is"
    );

    let reader = client.token(&alpha, &["api"], &["read"]).await;
    let (status, _) = client
        .send(Method::GET, "/v1/issues", &reader, None, None)
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, error) = client
        .send(
            Method::POST,
            "/v1/issues",
            &reader,
            None,
            Some(json!({ "title": "No" })),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{error}");
    assert!(
        error["detail"].as_str().unwrap().contains("issues"),
        "{error}"
    );

    let mcp_only = client.token(&alpha, &["mcp"], &["read", "issues"]).await;
    let (status, error) = client
        .send(Method::GET, "/v1/issues", &mcp_only, None, None)
        .await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "an MCP token is no REST credential: {error}"
    );
    let (status, _) = client
        .send(Method::GET, "/v1/session", &mcp_only, None, None)
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, session) = client
        .send(Method::GET, "/v1/session", &token, None, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{session}");
    assert_eq!(session.get("session"), None);
    assert_eq!(session["token"]["scopes"], json!(["issues", "read"]));
    assert_eq!(
        session["organizations"],
        json!([{
            "id": alpha_org, "slug": "alpha", "name": "alpha", "issue_prefix": "ALP",
            "member_id": alpha.principal.member_id().to_string(), "role": "owner"
        }])
    );
    let (status, error) = client
        .send(Method::DELETE, "/v1/session", &token, None, None)
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{error}");

    assert_eq!(client.stream(&token, "").await, StatusCode::OK);
    let workers = client.token(&alpha, &["api"], &["workers"]).await;
    assert_eq!(client.stream(&workers, "").await, StatusCode::FORBIDDEN);
    test.drop().await;
}

#[tokio::test]
async fn a_token_never_makes_a_credential_or_changes_anyones_access() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let client = Client::new(test.platform.clone(), "198.51.100.11");
    let all: Vec<&str> = SCOPES.iter().map(|scope| scope.name).collect();
    let token = client.token(&alpha, &["api"], &all).await;
    let registry = Registry::standard();
    let mut refused = 0;
    for def in registry
        .definitions()
        .filter(|def| def.exposure.api && TOKENS_NEVER_CALL.contains(&def.name))
    {
        let method = if def.http.method.as_str() == "get" {
            Method::GET
        } else {
            Method::POST
        };
        let body = (method == Method::POST).then(|| json!({}));
        let (status, error) = client
            .send(method, &filled(def.http.path), &token, None, body)
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{}: {error}", def.name);
        assert_eq!(error["code"], "session_required", "{}: {error}", def.name);
        refused += 1;
    }
    assert!(refused >= 25, "{refused}");
    let (_, error) = client
        .send(
            Method::POST,
            "/v1/api-tokens",
            &token,
            None,
            Some(json!({ "name": "child", "audiences": ["api"], "scopes": ["read"] })),
        )
        .await;
    assert!(
        error["detail"]
            .as_str()
            .unwrap()
            .contains("a token cannot create a token"),
        "{error}"
    );

    let org = alpha.id.to_string();
    let (status, error) = client
        .send(
            Method::POST,
            "/v1/secrets",
            &alpha.token,
            Some(&org),
            Some(json!({ "name": "GREMLET_TOKEN", "value": token, "member_id": alpha.principal.member_id().to_string() })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{error}");
    assert!(
        !error.to_string().contains(&token[20..]),
        "the error never repeats the value"
    );
    test.drop().await;
}

#[tokio::test]
async fn revoking_demoting_or_expiring_counts_from_the_next_request() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let org = alpha.id.to_string();
    let client = Client::new(test.platform.clone(), "198.51.100.12");
    let (admin_id, admin_session) = member(&test, &alpha, "ada", "admin").await;
    let (_, plain_session) = member(&test, &alpha, "pat", "member").await;
    let admin = TestOrganization {
        id: alpha.id,
        principal: gremlet_core::principal::Principal::Member {
            org_id: alpha.id,
            member_id: admin_id,
            user_id: UserId::new(),
            role: gremlet_core::model::Role::Admin,
        },
        token: admin_session,
    };

    let token = client
        .token(&admin, &["api"], &["read", "projects.manage"])
        .await;
    let (status, created) = client
        .send(
            Method::POST,
            "/v1/projects",
            &token,
            None,
            Some(json!({ "name": "By token", "key": "BYT" })),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "an admin's token creates a project: {created}"
    );
    sqlx::query("UPDATE member SET role = 'member' WHERE id = $1")
        .bind(admin_id.uuid())
        .execute(test.database().pool())
        .await
        .unwrap();
    let (status, _) = client
        .send(
            Method::POST,
            "/v1/projects",
            &token,
            None,
            Some(json!({ "name": "Demoted", "key": "DEM" })),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "the role is the member's role now"
    );
    sqlx::query("UPDATE member SET role = 'admin' WHERE id = $1")
        .bind(admin_id.uuid())
        .execute(test.database().pool())
        .await
        .unwrap();

    let (status, error) = client
        .send(
            Method::POST,
            "/v1/members/revoke-credentials",
            &plain_session,
            Some(&org),
            Some(json!({ "member_id": admin_id.to_string() })),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "a plain member revokes nobody: {error}"
    );
    let (status, error) = client
        .send(
            Method::POST,
            "/v1/members/revoke-credentials",
            &admin.token,
            Some(&org),
            Some(json!({ "member_id": alpha.principal.member_id().to_string() })),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "an admin does not revoke an owner's: {error}"
    );
    let (status, revoked) = client
        .send(
            Method::POST,
            "/v1/members/revoke-credentials",
            &alpha.token,
            Some(&org),
            Some(json!({ "member_id": admin_id.to_string() })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{revoked}");
    assert_eq!(revoked["api_tokens"].as_array().unwrap().len(), 1);
    let (status, _) = client
        .send(Method::GET, "/v1/issues", &token, None, None)
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "revoked by an owner");

    let own = client.token(&alpha, &["api"], &["read", "issues"]).await;
    let (_, listed) = client
        .send(Method::GET, "/v1/api-tokens", &own, None, None)
        .await;
    let id = listed["items"][0]["id"].as_str().unwrap().to_owned();
    let (status, revoked) = client
        .send(
            Method::POST,
            "/v1/api-tokens/revoke",
            &own,
            None,
            Some(json!({ "id": id })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{revoked}");
    let (status, _) = client
        .send(Method::GET, "/v1/issues", &own, None, None)
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "revoked by its member");

    let expiring = client.token(&alpha, &["api"], &["read"]).await;
    sqlx::query("UPDATE api_token SET created_at = now() - interval '2 days', expires_at = now() - interval '1 second' WHERE revoked_at IS NULL")
        .execute(test.database().pool())
        .await
        .unwrap();
    let (status, _) = client
        .send(Method::GET, "/v1/issues", &expiring, None, None)
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "expired");

    let last = client.token(&alpha, &["api"], &["read"]).await;
    let (status, revoked) = client
        .send(
            Method::POST,
            "/v1/members/revoke-credentials",
            &alpha.token,
            Some(&org),
            Some(json!({ "member_id": alpha.principal.member_id().to_string() })),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "an owner revokes their own: {revoked}"
    );
    let (status, _) = client
        .send(Method::GET, "/v1/issues", &last, None, None)
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    test.drop().await;
}

#[tokio::test]
async fn the_application_role_reads_no_other_organizations_tokens() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let bravo = test.organization("bravo", "BRV").await;
    let client = Client::new(test.platform.clone(), "198.51.100.13");
    client.token(&alpha, &["api"], &["read"]).await;
    client.token(&bravo, &["mcp"], &["read"]).await;
    let mut tenant = test.database().begin_tenant(bravo.id.uuid()).await.unwrap();
    let orgs: Vec<Uuid> = sqlx::query_scalar("SELECT org_id FROM api_token")
        .fetch_all(tenant.connection())
        .await
        .unwrap();
    assert_eq!(orgs, [bravo.id.uuid()]);
    let changed = sqlx::query("UPDATE api_token SET revoked_at = now(), revoked_by_member_id = member_id WHERE org_id = $1")
        .bind(alpha.id.uuid())
        .execute(tenant.connection())
        .await
        .unwrap()
        .rows_affected();
    assert_eq!(
        changed, 0,
        "bravo's transaction changes none of alpha's tokens"
    );
    let defined: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_proc WHERE prosecdef AND pronamespace = 'public'::regnamespace AND proname ILIKE '%token%'",
    )
    .fetch_one(tenant.connection())
    .await
    .unwrap();
    assert_eq!(defined, 0, "no definer function reads the tokens");
    drop(tenant);
    test.drop().await;
}

#[tokio::test]
async fn credentials_that_are_not_valid_are_limited_per_address() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let org = alpha.id.to_string();
    let client = Client::new(test.platform.clone(), "198.51.100.14");
    let token = client.token(&alpha, &["api"], &["read"]).await;
    let forged = format!("gremlet_pat_{}_forged", alpha.id.uuid().simple());
    for _ in 0..60 {
        let (status, _) = client
            .send(Method::GET, "/v1/issues", &forged, None, None)
            .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let (status, error) = client
        .send(Method::GET, "/v1/issues", &forged, None, None)
        .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{error}");
    let (status, error) = client
        .send(Method::GET, "/v1/issues", &alpha.token, Some(&org), None)
        .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "a valid session is never refused: {error}"
    );
    let (status, error) = client
        .send(Method::GET, "/v1/issues", &token, None, None)
        .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "a valid token is never refused: {error}"
    );
    let other = Client::new(test.platform.clone(), "198.51.100.15");
    let (status, _) = other
        .send(Method::GET, "/v1/issues", &forged, None, None)
        .await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "another address is not held up"
    );

    let cookies = Client::new(test.platform.clone(), "198.51.100.16");
    for _ in 0..70 {
        let request = Request::builder()
            .method(Method::GET)
            .uri("/v1/issues")
            .header(header::COOKIE, format!("{SESSION_COOKIE}=ended"))
            .header("Gremlet-Organization", &org)
            .header("x-forwarded-for", cookies.address)
            .body(Body::empty())
            .unwrap();
        let response = cookies.app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
    let (status, error) = cookies
        .send(Method::GET, "/v1/issues", &forged, None, None)
        .await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "a session cookie that ended never counts: {error}"
    );
    test.drop().await;
}

#[tokio::test]
async fn a_token_holds_only_the_scopes_its_members_role_holds() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let org = alpha.id.to_string();
    let client = Client::new(test.platform.clone(), "198.51.100.17");
    let (member_id, session) = member(&test, &alpha, "pat", "member").await;
    let plain = TestOrganization {
        id: alpha.id,
        principal: gremlet_core::principal::Principal::Member {
            org_id: alpha.id,
            member_id,
            user_id: UserId::new(),
            role: gremlet_core::model::Role::Member,
        },
        token: session.clone(),
    };

    let (status, scopes) = client
        .send(
            Method::GET,
            "/v1/api-tokens/scopes",
            &session,
            Some(&org),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{scopes}");
    let names: Vec<&str> = scopes["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|scope| scope["name"].as_str().unwrap())
        .collect();
    let expected: Vec<&str> = SCOPES.iter().map(|scope| scope.name).collect();
    assert_eq!(names, expected);
    let allowed = |list: &Value, name: &str| {
        list["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|scope| scope["name"] == name)
            .unwrap()["allowed_by_role"]
            .clone()
    };
    assert_eq!(allowed(&scopes, "budgets.manage"), json!(false));
    assert_eq!(allowed(&scopes, "issues"), json!(true));
    let (_, owners) = client
        .send(
            Method::GET,
            "/v1/api-tokens/scopes",
            &alpha.token,
            Some(&org),
            None,
        )
        .await;
    assert_eq!(allowed(&owners, "budgets.manage"), json!(true));

    let (status, error) = client
        .send(
            Method::POST,
            "/v1/api-tokens",
            &session,
            Some(&org),
            Some(json!({ "name": "wide", "audiences": ["api"], "scopes": ["read", "budgets.manage"] })),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{error}");
    assert!(
        error["detail"].as_str().unwrap().contains("budgets.manage"),
        "{error}"
    );
    let (status, error) = client
        .send(
            Method::POST,
            "/v1/api-tokens",
            &session,
            Some(&org),
            Some(json!({ "name": "secrets", "audiences": ["api"], "scopes": ["secrets.manage"] })),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "no token writes a secret: {error}"
    );
    let token = client.token(&plain, &["api"], &["read", "issues"]).await;
    let (status, _) = client
        .send(Method::GET, "/v1/api-tokens/scopes", &token, None, None)
        .await;
    assert_eq!(status, StatusCode::OK);
    test.drop().await;
}

#[tokio::test]
async fn a_tokens_stream_ends_at_its_heartbeat_once_its_members_role_changed() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let client = Client::new(test.platform.clone(), "198.51.100.18");
    let (admin_id, admin_session) = member(&test, &alpha, "ada", "admin").await;
    let admin = TestOrganization {
        id: alpha.id,
        principal: gremlet_core::principal::Principal::Member {
            org_id: alpha.id,
            member_id: admin_id,
            user_id: UserId::new(),
            role: gremlet_core::model::Role::Admin,
        },
        token: admin_session,
    };
    let demoted = client.token(&admin, &["api"], &["read"]).await;
    let kept = client.token(&alpha, &["api"], &["read"]).await;
    let demote = async {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        sqlx::query("UPDATE member SET role = 'member' WHERE id = $1")
            .bind(admin_id.uuid())
            .execute(test.database().pool())
            .await
            .unwrap();
    };
    let ((ended, seen), (kept_ended, _), ()) = tokio::join!(
        follow_stream(&client, &demoted),
        follow_stream(&client, &kept),
        demote
    );
    assert!(ended, "the demoted member's stream ends: {seen}");
    assert!(!seen.contains("event: heartbeat"), "{seen}");
    assert!(
        !kept_ended,
        "a member whose role is unchanged keeps the stream"
    );
    test.drop().await;
}

/// US-27.1, the personal access token half, over REST until `/mcp` lands: a member's token adds
/// a project and hires a team into it, and only with the elevated scope ticked.
#[tokio::test]
async fn a_token_adds_a_project_and_hires_a_team_into_it() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let client = Client::new(test.platform.clone(), "198.51.100.19");
    let token = client
        .token(
            &alpha,
            &["api"],
            &["read", "projects.manage", "teams.manage", "staffing"],
        )
        .await;
    let (status, project) = client
        .send(
            Method::POST,
            "/v1/projects",
            &token,
            None,
            Some(json!({ "name": "From a client", "key": "FAC" })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{project}");
    let team = json!({
        "project_id": project["id"],
        "name": "Development",
        "harness": "oh_my_pi",
        "disciplines": ["engineering"],
        "repo_access": "write",
        "lead": { "name": "Pip", "role_description": "Leads the development team.", "model": "anthropic/claude-sonnet-5-5" }
    });
    let without = client
        .token(&alpha, &["api"], &["read", "issues", "projects.manage"])
        .await;
    let (status, error) = client
        .send(
            Method::POST,
            "/v1/teams",
            &without,
            None,
            Some(team.clone()),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{error}");
    assert!(
        error["detail"].as_str().unwrap().contains("teams.manage"),
        "{error}"
    );
    let (status, hired) = client
        .send(Method::POST, "/v1/teams", &token, None, Some(team))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{hired}");
    assert_eq!(hired["project_id"], project["id"]);
    test.drop().await;
}

/// A plain member's token reads the credentials as that member may: the logins of their own
/// workers and, without the notice, of the shared ones, nothing of another member's personal
/// worker, and no organization key.
#[tokio::test]
async fn a_plain_members_token_reads_only_the_logins_that_member_may_list_and_no_key() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let org = alpha.id.to_string();
    let client = Client::new(test.platform.clone(), "198.51.100.20");
    let principal = |session: String| {
        let platform = test.platform.clone();
        async move {
            platform
                .authenticate(&session, Some(alpha.id), Audience::Api)
                .await
                .expect("a member")
                .principal
        }
    };
    let call = |principal: gremlet_core::principal::Principal, name: &'static str, input: Value| {
        let platform = test.platform.clone();
        async move {
            platform
                .call(principal, Via::Api, name, input)
                .await
                .unwrap_or_else(|error| panic!("{name}: {error}"))
        }
    };
    let (_, mia_session) = member(&test, &alpha, "mia", "member").await;
    let (_, bo_session) = member(&test, &alpha, "bo", "member").await;
    let mia = principal(mia_session.clone()).await;
    let bo = principal(bo_session).await;
    let shared = test.enrolled_worker(alpha.id, "office-box", None).await.0;
    let mut personal = Vec::new();
    for (owner, code) in [(&mia, "MXAW2345"), (&bo, "BXWK2345")] {
        test.open_worker_pairing(code, &format!("{code}-laptop"))
            .await;
        let worker = call(
            owner.clone(),
            "worker_pairing.confirm",
            json!({ "code": format!("{}-{}", &code[..4], &code[4..]), "owner": "me" }),
        )
        .await;
        personal.push(worker["id"].clone());
    }
    for (who, worker) in [
        (&alpha.principal, json!(shared)),
        (&mia, personal[0].clone()),
        (&bo, personal[1].clone()),
    ] {
        let mut input = json!({ "worker_id": worker, "harness": "codex" });
        let notice = call(who.clone(), "worker_login.notice", input.clone()).await;
        input["notice_version"] = notice["version"].clone();
        input["confirmation"] = notice["confirmation"].clone();
        call(who.clone(), "worker_login.acknowledge", input).await;
    }
    call(
        alpha.principal.clone(),
        "organization_key.set",
        json!({ "harness": "codex", "api_key": "sk-test-not-a-real-key" }),
    )
    .await;

    let plain = TestOrganization {
        id: alpha.id,
        principal: mia.clone(),
        token: mia_session,
    };
    let token = client.token(&plain, &["api"], &["read"]).await;
    let (status, listed) = client
        .send(Method::GET, "/v1/workers/logins", &token, None, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    let logins = listed["items"].as_array().unwrap();
    let on = |worker: &Value| -> Vec<&Value> {
        logins
            .iter()
            .filter(|login| login["worker_id"] == *worker)
            .collect()
    };
    assert_eq!(on(&personal[0]).len(), 1, "{listed}");
    assert!(
        on(&personal[1]).is_empty(),
        "another member's worker: {listed}"
    );
    let shared_logins = on(&json!(shared));
    assert_eq!(shared_logins.len(), 1, "{listed}");
    assert!(shared_logins[0]["notice"].is_null(), "{listed}");
    assert_eq!(logins.len(), 2, "{listed}");
    let (status, error) = client
        .send(Method::GET, "/v1/organization/keys", &token, None, None)
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{error}");

    let owners = client.token(&alpha, &["api"], &["read"]).await;
    let (status, keys) = client
        .send(
            Method::GET,
            "/v1/organization/keys",
            &owners,
            Some(&org),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{keys}");
    assert_eq!(keys["items"].as_array().unwrap().len(), 1);
    test.drop().await;
}

/// Lets the next poll of a device request through its interval.
async fn poll_later(test: &TestPlatform) {
    sqlx::query("UPDATE device_request SET last_polled_at = now() - interval '1 hour'")
        .execute(test.database().pool())
        .await
        .expect("the poll time moves back");
}

#[tokio::test]
async fn the_cli_signs_in_with_a_device_code_and_refreshes_within_its_sign_in() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let org = alpha.id.to_string();
    let client = Client::new(test.platform.clone(), "198.51.100.30");

    let (status, started) = client
        .form(
            "/oauth/device_authorization",
            &[("client_id", "gremlet-cli"), ("scope", "read issues")],
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{started}");
    let device_code = started["device_code"].as_str().unwrap().to_owned();
    let user_code = started["user_code"].as_str().unwrap().to_owned();
    assert!(device_code.starts_with("gremlet_odc_"));
    assert_eq!(user_code.len(), 9);
    assert!(
        started["verification_uri"]
            .as_str()
            .unwrap()
            .ends_with("/device")
    );
    assert!(
        started["verification_uri_complete"]
            .as_str()
            .unwrap()
            .ends_with(&format!("/device?code={user_code}"))
    );
    assert_eq!(started["interval"], 5);
    assert_eq!(started["expires_in"], 600);

    let (status, pending) = client.poll(&device_code).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(pending["error"], "authorization_pending", "{pending}");
    let (_, early) = client.poll(&device_code).await;
    assert_eq!(early["error"], "slow_down", "a poll inside the interval");

    let typed = user_code.to_lowercase().replace('-', " ");
    let (status, found) = client
        .send(
            Method::POST,
            "/v1/device-requests/lookup",
            &alpha.token,
            Some(&org),
            Some(json!({ "user_code": typed })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{found}");
    assert_eq!(found["client"]["id"], "gremlet-cli");
    assert_eq!(found["client"]["kind"], "builtin");
    assert_eq!(found["requested_from"], "198.51.100.30");
    assert_eq!(found["organization"]["id"], org);
    assert_eq!(found["organization"]["role"], "owner");
    let requested: Vec<&str> = found["scopes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|scope| scope["requested"] == true)
        .map(|scope| scope["name"].as_str().unwrap())
        .collect();
    assert_eq!(requested, ["read", "issues"]);

    let (status, approved) = client
        .send(
            Method::POST,
            "/v1/device-requests/approve",
            &alpha.token,
            Some(&org),
            Some(json!({ "user_code": user_code, "organization_id": org, "scopes": ["read"] })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{approved}");
    assert_eq!(approved["decision"], "approved");

    let (status, granted) = client.poll(&device_code).await;
    assert_eq!(status, StatusCode::OK, "{granted}");
    assert_eq!(granted["token_type"], "Bearer");
    assert_eq!(granted["scope"], "read", "only what was approved");
    assert_eq!(granted["expires_in"], 3600);
    assert_eq!(granted["organization"]["id"], org);
    assert_eq!(granted["organization"]["slug"], "alpha");
    let access = granted["access_token"].as_str().unwrap().to_owned();
    let refresh = granted["refresh_token"].as_str().unwrap().to_owned();
    assert!(access.starts_with(&format!("gremlet_oat_{}_", alpha.id.uuid().simple())));
    assert!(refresh.starts_with(&format!("gremlet_ort_{}_", alpha.id.uuid().simple())));
    poll_later(&test).await;
    let (_, again) = client.poll(&device_code).await;
    assert_eq!(
        again["error"], "invalid_grant",
        "a device code gives one token"
    );

    let (status, session) = client
        .send(Method::GET, "/v1/session", &access, None, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{session}");
    assert_eq!(session["token"]["kind"], "oauth");
    assert_eq!(session["token"]["client"], "gremlet-cli");
    assert_eq!(
        session["token"]["authorization"],
        granted["authorization_id"]
    );
    assert_eq!(session["token"]["audiences"], json!(["api"]));
    assert_eq!(session["organizations"].as_array().unwrap().len(), 1);
    let (status, _) = client
        .send(Method::GET, "/v1/issues", &access, None, None)
        .await;
    assert_eq!(status, StatusCode::OK, "read is granted");
    let (status, refused) = client
        .send(
            Method::POST,
            "/v1/issues",
            &access,
            None,
            Some(json!({ "title": "By the CLI" })),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "issues was not granted: {refused}"
    );
    let (status, refused) = client
        .send(
            Method::POST,
            "/v1/api-tokens",
            &access,
            None,
            Some(json!({ "name": "x", "audiences": ["api"], "scopes": ["read"] })),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
    assert_eq!(refused["code"], "session_required");
    let (status, listed) = client
        .send(Method::GET, "/v1/oauth-authorizations", &access, None, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    assert_eq!(listed["items"][0]["id"], granted["authorization_id"]);
    assert_eq!(listed["items"][0]["client"]["name"], "Gremlet CLI");

    let (status, rotated) = client.refresh(&refresh).await;
    assert_eq!(status, StatusCode::OK, "{rotated}");
    assert_eq!(rotated["authorization_id"], granted["authorization_id"]);
    let fresh = rotated["access_token"].as_str().unwrap().to_owned();
    let (status, _) = client
        .send(Method::GET, "/v1/issues", &access, None, None)
        .await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "the rotated-out access token"
    );
    let (status, _) = client
        .send(Method::GET, "/v1/issues", &fresh, None, None)
        .await;
    assert_eq!(status, StatusCode::OK);

    let (status, reused) = client.refresh(&refresh).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(reused["error"], "invalid_grant", "{reused}");
    assert!(
        reused["error_description"]
            .as_str()
            .unwrap()
            .contains("used before")
    );
    let (status, _) = client
        .send(Method::GET, "/v1/issues", &fresh, None, None)
        .await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "a refresh token used twice ends the whole sign-in"
    );
    let newest = rotated["refresh_token"].as_str().unwrap();
    let (_, ended) = client.refresh(newest).await;
    assert_eq!(ended["error"], "invalid_grant");
    test.drop().await;
}

#[tokio::test]
async fn a_device_code_that_is_denied_expired_unknown_or_for_another_client_gives_no_token() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let org = alpha.id.to_string();
    let client = Client::new(test.platform.clone(), "198.51.100.31");

    let (status, other) = client
        .form(
            "/oauth/device_authorization",
            &[("client_id", "someone-else")],
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(other["error"], "invalid_client");
    let (_, unknown_scope) = client
        .form(
            "/oauth/device_authorization",
            &[
                ("client_id", "gremlet-cli"),
                ("scope", "read secrets.manage"),
            ],
        )
        .await;
    assert_eq!(unknown_scope["error"], "invalid_scope");

    let (denied_code, denied_user_code) = client.start_device("read").await;
    let (status, denied) = client
        .send(
            Method::POST,
            "/v1/device-requests/deny",
            &alpha.token,
            Some(&org),
            Some(json!({ "user_code": denied_user_code })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{denied}");
    let (_, polled) = client.poll(&denied_code).await;
    assert_eq!(polled["error"], "access_denied");
    let (status, _) = client
        .send(
            Method::POST,
            "/v1/device-requests/approve",
            &alpha.token,
            Some(&org),
            Some(json!({ "user_code": denied_user_code, "organization_id": org, "scopes": ["read"] })),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "a decided code waits no more"
    );

    let (expired_code, expired_user_code) = client.start_device("read").await;
    sqlx::query(
        "UPDATE device_request SET created_at = now() - interval '1 hour',
             expires_at = now() - interval '1 minute'
         WHERE state = 'pending'",
    )
    .execute(test.database().pool())
    .await
    .unwrap();
    let (_, polled) = client.poll(&expired_code).await;
    assert_eq!(polled["error"], "expired_token");
    let (status, _) = client
        .send(
            Method::POST,
            "/v1/device-requests/lookup",
            &alpha.token,
            Some(&org),
            Some(json!({ "user_code": expired_user_code })),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (_, polled) = client.poll("gremlet_odc_madeup").await;
    assert_eq!(polled["error"], "invalid_grant");
    let (code, _) = client.start_device("read").await;
    let (status, wrong_client) = client
        .form(
            "/oauth/token",
            &[
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ("client_id", "someone-else"),
                ("device_code", &code),
            ],
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{wrong_client}");
    let (_, unsupported) = client
        .form("/oauth/token", &[("grant_type", "password")])
        .await;
    assert_eq!(unsupported["error"], "unsupported_grant_type");
    test.drop().await;
}

#[tokio::test]
async fn bad_token_requests_naming_the_cli_never_stop_a_valid_refresh_or_poll() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let org = alpha.id.to_string();
    let cli = Client::new(test.platform.clone(), "198.51.100.40");
    let flood = Client::new(test.platform.clone(), "198.51.100.41");
    let mut codes = Vec::new();
    for _ in 0..2 {
        let (code, user_code) = cli.start_device("read").await;
        let (status, _) = cli
            .send(
                Method::POST,
                "/v1/device-requests/approve",
                &alpha.token,
                Some(&org),
                Some(json!({ "user_code": user_code, "organization_id": org, "scopes": ["read"] })),
            )
            .await;
        assert_eq!(status, StatusCode::OK);
        codes.push(code);
    }
    let (status, granted) = cli.poll(&codes[0]).await;
    assert_eq!(status, StatusCode::OK, "{granted}");

    let mut limited = false;
    for _ in 0..40 {
        let (status, answer) = flood.refresh("gremlet_ort_madeup").await;
        assert_ne!(status, StatusCode::OK, "{answer}");
        limited |= status == StatusCode::TOO_MANY_REQUESTS;
    }
    assert!(limited, "an address that keeps failing is limited");

    let (status, refreshed) = cli
        .refresh(granted["refresh_token"].as_str().unwrap())
        .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "a valid refresh from another address, under the CLI's client id: {refreshed}"
    );
    let (status, polled) = cli.poll(&codes[1]).await;
    assert_eq!(status, StatusCode::OK, "a valid poll: {polled}");
    let (status, again) = flood
        .refresh(refreshed["refresh_token"].as_str().unwrap())
        .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "a valid refresh token is read before the limit, even from the limited address: {again}"
    );
    test.drop().await;
}

#[tokio::test]
async fn a_member_grants_only_scopes_their_role_holds_and_wrong_codes_are_limited() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let org = alpha.id.to_string();
    let (_, mia) = member(&test, &alpha, "mia", "member").await;
    let client = Client::new(test.platform.clone(), "198.51.100.32");
    let (code, user_code) = client.start_device("").await;

    let (status, found) = client
        .send(
            Method::POST,
            "/v1/device-requests/lookup",
            &mia,
            Some(&org),
            Some(json!({ "user_code": user_code })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{found}");
    let scopes = found["scopes"].as_array().unwrap();
    assert!(
        scopes.iter().all(|scope| scope["requested"] == true),
        "no scope names every scope"
    );
    let projects = scopes
        .iter()
        .find(|scope| scope["name"] == "projects.manage")
        .unwrap();
    assert_eq!(projects["allowed_by_role"], false);
    let (status, refused) = client
        .send(
            Method::POST,
            "/v1/device-requests/approve",
            &mia,
            Some(&org),
            Some(json!({ "user_code": user_code, "organization_id": org, "scopes": ["read", "projects.manage"] })),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
    let bravo = test.organization("bravo", "BRV").await;
    let (status, elsewhere) = client
        .send(
            Method::POST,
            "/v1/device-requests/approve",
            &mia,
            Some(&org),
            Some(
                json!({ "user_code": user_code, "organization_id": bravo.id.to_string(),
                "scopes": ["read"] }),
            ),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "a sign-in is approved only in the organization the page showed: {elsewhere}"
    );
    let (status, unlisted) = client
        .send(
            Method::POST,
            "/v1/device-requests/approve",
            &mia,
            Some(&org),
            Some(json!({ "user_code": user_code, "organization_id": org })),
        )
        .await;
    assert!(
        status.is_client_error(),
        "nothing is granted without a list: {unlisted}"
    );
    let (status, approved) = client
        .send(
            Method::POST,
            "/v1/device-requests/approve",
            &mia,
            Some(&org),
            Some(json!({ "user_code": user_code, "organization_id": org, "scopes": ["read", "workers"] })),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "an elevated scope the role holds: {approved}"
    );
    let (status, granted) = client.poll(&code).await;
    assert_eq!(status, StatusCode::OK, "{granted}");
    assert_eq!(granted["scope"], "read workers");

    let (everything, everything_user_code) = client.start_device("").await;
    let (status, approved) = client
        .send(
            Method::POST,
            "/v1/device-requests/approve",
            &mia,
            Some(&org),
            Some(
                json!({ "user_code": everything_user_code, "organization_id": org,
                "scopes": ["read", "issues"] }),
            ),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{approved}");
    let (_, granted) = client.poll(&everything).await;
    assert_eq!(
        granted["scope"], "issues read",
        "the CLI asked for every scope, the elevated ones included, and got only those listed"
    );

    let (_, next_code) = client.start_device("read").await;
    for n in 0..5 {
        let (status, _) = client
            .send(
                Method::POST,
                "/v1/device-requests/lookup",
                &mia,
                Some(&org),
                Some(json!({ "user_code": format!("AAAA-AAA{}", n + 2) })),
            )
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    let (status, limited) = client
        .send(
            Method::POST,
            "/v1/device-requests/lookup",
            &mia,
            Some(&org),
            Some(json!({ "user_code": next_code })),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::TOO_MANY_REQUESTS,
        "even the right code after five wrong ones: {limited}"
    );
    let (status, _) = client
        .send(
            Method::POST,
            "/v1/device-requests/lookup",
            &alpha.token,
            Some(&org),
            Some(json!({ "user_code": next_code })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "the limit is per member");
    test.drop().await;
}

#[tokio::test]
async fn a_member_grants_no_scope_the_cli_did_not_ask_for() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let org = alpha.id.to_string();
    let client = Client::new(test.platform.clone(), "198.51.100.33");
    let (code, user_code) = client.start_device("read").await;

    let (status, refused) = client
        .send(
            Method::POST,
            "/v1/device-requests/approve",
            &alpha.token,
            Some(&org),
            Some(json!({ "user_code": user_code, "organization_id": org,
                "scopes": ["read", "issues"] })),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "the owner's role holds issues, but the CLI did not ask for it: {refused}"
    );
    let (status, approved) = client
        .send(
            Method::POST,
            "/v1/device-requests/approve",
            &alpha.token,
            Some(&org),
            Some(json!({ "user_code": user_code, "organization_id": org, "scopes": ["read"] })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{approved}");
    let (status, granted) = client.poll(&code).await;
    assert_eq!(status, StatusCode::OK, "{granted}");
    assert_eq!(granted["scope"], "read");
    test.drop().await;
}

#[tokio::test]
async fn an_approved_device_code_that_expired_gives_no_token() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let org = alpha.id.to_string();
    let client = Client::new(test.platform.clone(), "198.51.100.34");
    let (code, user_code) = client.start_device("read").await;
    let (status, approved) = client
        .send(
            Method::POST,
            "/v1/device-requests/approve",
            &alpha.token,
            Some(&org),
            Some(json!({ "user_code": user_code, "organization_id": org, "scopes": ["read"] })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{approved}");
    sqlx::query(
        "UPDATE device_request SET created_at = now() - interval '1 hour',
             expires_at = now() - interval '1 minute'",
    )
    .execute(test.database().pool())
    .await
    .unwrap();
    let (status, polled) = client.poll(&code).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{polled}");
    assert_eq!(
        polled["error"], "expired_token",
        "an approval is redeemed only within the code's ten minutes"
    );
    test.drop().await;
}

#[tokio::test]
async fn revoking_a_sign_in_ends_its_tokens_and_members_show_what_ending_access_ends() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let org = alpha.id.to_string();
    let (mia_id, mia) = member(&test, &alpha, "mia", "member").await;
    let client = Client::new(test.platform.clone(), "198.51.100.33");
    let sign_in = |session: String| {
        let (client, org) = (&client, org.clone());
        async move {
            let (code, user_code) = client.start_device("read").await;
            let (status, _) = client
                .send(
                    Method::POST,
                    "/v1/device-requests/approve",
                    &session,
                    Some(&org),
                    Some(json!({ "user_code": user_code, "organization_id": org, "scopes": ["read"] })),
                )
                .await;
            assert_eq!(status, StatusCode::OK);
            client.poll(&code).await.1
        }
    };
    let first = sign_in(mia.clone()).await;
    let second = sign_in(mia.clone()).await;
    let third = sign_in(mia.clone()).await;
    client.token(&alpha, &["api"], &["read"]).await;
    let mias_token = {
        let (status, created) = client
            .send(
                Method::POST,
                "/v1/api-tokens",
                &mia,
                Some(&org),
                Some(json!({ "name": "t", "audiences": ["api"], "scopes": ["read"] })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED);
        created["token"].as_str().unwrap().to_owned()
    };

    let (status, revoked) = client
        .send(
            Method::POST,
            "/v1/oauth-authorizations/revoke",
            &mia,
            Some(&org),
            Some(json!({ "id": first["authorization_id"] })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{revoked}");
    assert_eq!(revoked["revoked"], true);
    let access = |grant: &Value| grant["access_token"].as_str().unwrap().to_owned();
    let (status, _) = client
        .send(Method::GET, "/v1/issues", &access(&first), None, None)
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = client
        .send(
            Method::POST,
            "/v1/oauth-authorizations/revoke",
            &alpha.token,
            Some(&org),
            Some(json!({ "id": second["authorization_id"] })),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "only your own sign-ins");

    let (status, _) = client
        .form(
            "/oauth/revoke",
            &[("token", second["refresh_token"].as_str().unwrap())],
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = client
        .send(Method::GET, "/v1/issues", &access(&second), None, None)
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "the CLI signed out");
    let (status, _) = client.form("/oauth/revoke", &[("token", "nonsense")]).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "revocation says nothing about the token"
    );

    let counts = |session: String| {
        let (client, org) = (&client, org.clone());
        async move {
            let (status, members) = client
                .send(Method::GET, "/v1/members", &session, Some(&org), None)
                .await;
            assert_eq!(status, StatusCode::OK);
            members["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|member| member["id"] == mia_id.to_string())
                .map(|member| {
                    (
                        member["live_tokens"].clone(),
                        member["connected_apps"].clone(),
                    )
                })
                .unwrap()
        }
    };
    assert_eq!(counts(alpha.token.clone()).await, (json!(1), json!(1)));
    assert_eq!(
        counts(mia.clone()).await,
        (Value::Null, Value::Null),
        "only owners and admins see the counts"
    );

    let (status, ended) = client
        .send(
            Method::POST,
            "/v1/members/revoke-credentials",
            &alpha.token,
            Some(&org),
            Some(json!({ "member_id": mia_id })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{ended}");
    assert_eq!(ended["api_tokens"].as_array().unwrap().len(), 1);
    assert_eq!(ended["oauth_authorizations"], 1);
    for token in [access(&third), mias_token] {
        let (status, _) = client
            .send(Method::GET, "/v1/issues", &token, None, None)
            .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let (_, refreshed) = client
        .refresh(third["refresh_token"].as_str().unwrap())
        .await;
    assert_eq!(refreshed["error"], "invalid_grant");
    assert_eq!(counts(alpha.token.clone()).await, (json!(0), json!(0)));
    let (status, _) = client
        .send(Method::GET, "/v1/issues", &mia, Some(&org), None)
        .await;
    assert_eq!(status, StatusCode::OK, "the person's own session stays");
    test.drop().await;
}

#[tokio::test]
async fn a_token_pasted_into_a_comment_is_stored_redacted() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let org = alpha.id.to_string();
    let client = Client::new(test.platform.clone(), "198.51.100.34");
    let token = client.token(&alpha, &["api"], &["read"]).await;
    let (status, issue) = client
        .send(
            Method::POST,
            "/v1/issues",
            &alpha.token,
            Some(&org),
            Some(json!({ "title": "Leaks" })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{issue}");
    let key = issue["key"].as_str().unwrap();
    let (status, added) = client
        .send(
            Method::POST,
            &format!("/v1/issues/{key}/comments"),
            &alpha.token,
            Some(&org),
            Some(json!({ "body": format!("use {token} for the deploy") })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{added}");
    assert_eq!(
        added["comment"]["body"],
        "use gremlet_pat_[redacted] for the deploy"
    );
    let stored: String = sqlx::query_scalar("SELECT body FROM comment")
        .fetch_one(test.database().pool())
        .await
        .unwrap();
    assert!(!stored.contains(&token[12..]), "{stored}");
    test.drop().await;
}
