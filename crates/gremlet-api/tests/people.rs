//! People over HTTP: deactivating and reactivating a member, what deactivation ends and keeps,
//! the email owners and admins see, and the password reset link an owner or admin makes and the
//! person uses once without a session.

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use gremlet_core::id::{MemberId, OrganizationId, UserId};
use gremlet_ops::new_session_token;
use gremlet_ops::testing::{TestOrganization, TestPlatform};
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
    fn new(test: &TestPlatform, address: &'static str) -> Self {
        Self {
            app: gremlet_api::router(test.platform.clone()),
            address,
        }
    }

    async fn send(
        &self,
        method: Method,
        uri: &str,
        bearer: Option<&str>,
        org: Option<OrganizationId>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method(method)
            .uri(uri)
            .header("x-forwarded-for", self.address);
        if let Some(bearer) = bearer {
            request = request.header(header::AUTHORIZATION, format!("Bearer {bearer}"));
        }
        if let Some(org) = org {
            request = request.header("Gremlet-Organization", org.to_string());
        }
        let request = match body {
            Some(body) => request
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string())),
            None => request.body(Body::empty()),
        }
        .expect("request");
        let response = self.app.clone().oneshot(request).await.expect("response");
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

    async fn post(
        &self,
        uri: &str,
        bearer: &str,
        org: OrganizationId,
        body: Value,
    ) -> (StatusCode, Value) {
        self.send(Method::POST, uri, Some(bearer), Some(org), Some(body))
            .await
    }

    async fn get(&self, uri: &str, bearer: &str, org: OrganizationId) -> (StatusCode, Value) {
        self.send(Method::GET, uri, Some(bearer), Some(org), None)
            .await
    }

    async fn public(&self, uri: &str, body: Value) -> (StatusCode, Value) {
        self.send(Method::POST, uri, None, None, Some(body)).await
    }
}

/// A person with a session, made a member of each organization with the role given.
struct Person {
    user_id: UserId,
    session: String,
    email: String,
}

async fn person(test: &TestPlatform, name: &str) -> Person {
    let system = test.database().system();
    let user_id = UserId::new();
    let session = new_session_token();
    let email = format!("{name}@people.example");
    system
        .create_user(user_id.uuid(), &email, name, None)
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
    Person {
        user_id,
        session: session.token,
        email,
    }
}

async fn join(
    test: &TestPlatform,
    person: &Person,
    org: &TestOrganization,
    role: &str,
) -> MemberId {
    let member_id = MemberId::new();
    test.database()
        .system()
        .add_member(member_id.uuid(), org.id.uuid(), person.user_id.uuid(), role)
        .await
        .expect("a member is added");
    member_id
}

fn listed(members: &Value, id: MemberId) -> Option<Value> {
    members["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|member| member["id"] == id.to_string())
        .cloned()
}

#[tokio::test]
async fn a_deactivated_member_is_refused_here_keeps_their_history_and_comes_back_without_tokens() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let bravo = test.organization("bravo", "BRV").await;
    let client = Client::new(&test, "198.51.100.40");
    let bob = person(&test, "bob").await;
    let bob_id = join(&test, &bob, &alpha, "member").await;
    join(&test, &bob, &bravo, "member").await;
    let ada = person(&test, "ada").await;
    let ada_id = join(&test, &ada, &alpha, "admin").await;

    let (status, created) = client
        .post(
            "/v1/api-tokens",
            &bob.session,
            alpha.id,
            json!({ "name": "laptop", "audiences": ["api"], "scopes": ["read"] }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let bob_token = created["token"].as_str().expect("a token").to_owned();
    let (status, issue) = client
        .post(
            "/v1/issues",
            &alpha.token,
            alpha.id,
            json!({ "title": "Bob's issue" }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{issue}");
    let issue_id = issue["id"].as_str().expect("an issue id").to_owned();
    let (status, updated) = client
        .post(
            &format!("/v1/issues/{issue_id}/update"),
            &alpha.token,
            alpha.id,
            json!({ "responsible_member_id": bob_id }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{updated}");

    let (status, refused) = client
        .post(
            "/v1/members/deactivate",
            &bob.session,
            alpha.id,
            json!({ "member_id": ada_id }),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "a plain member deactivates nobody: {refused}"
    );
    let (status, refused) = client
        .post(
            "/v1/members/deactivate",
            &ada.session,
            alpha.id,
            json!({ "member_id": alpha.principal.member_id() }),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "an admin does not deactivate an owner: {refused}"
    );
    let (status, refused) = client
        .post(
            "/v1/members/deactivate",
            &ada.session,
            alpha.id,
            json!({ "member_id": ada_id }),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "nobody deactivates themselves: {refused}"
    );

    let (status, deactivated) = client
        .post(
            "/v1/members/deactivate",
            &ada.session,
            alpha.id,
            json!({ "member_id": bob_id }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{deactivated}");
    assert!(
        deactivated["member"]["deactivated_at"].is_string(),
        "{deactivated}"
    );
    assert_eq!(deactivated["api_tokens_revoked"], 1);
    assert_eq!(
        deactivated["sessions_ended"], false,
        "bob is still active in bravo, so his session lives on there"
    );
    assert_eq!(
        deactivated["responsibilities"]["issues"][0]["id"], issue_id,
        "the issue bob is responsible for is listed to be given to someone else"
    );
    let (status, again) = client
        .post(
            "/v1/members/deactivate",
            &ada.session,
            alpha.id,
            json!({ "member_id": bob_id }),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{again}");

    let (status, _) = client.get("/v1/members", &bob.session, alpha.id).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "alpha refuses bob's session");
    let (status, _) = client.get("/v1/members", &bob.session, bravo.id).await;
    assert_eq!(status, StatusCode::OK, "bravo keeps it");
    let (status, _) = client.get("/v1/members", &bob_token, alpha.id).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "his token is revoked");

    let (_, members) = client.get("/v1/members", &alpha.token, alpha.id).await;
    assert_eq!(listed(&members, bob_id), None, "the list leaves him out");
    let (_, members) = client
        .get(
            "/v1/members?include_deactivated=true",
            &alpha.token,
            alpha.id,
        )
        .await;
    let shown = listed(&members, bob_id).expect("listed when asked for");
    assert!(shown["deactivated_at"].is_string(), "{shown}");
    assert_eq!(
        shown["email"], "bob@people.example",
        "an owner sees the email"
    );
    let (status, _) = client
        .get(
            "/v1/members?include_deactivated=true",
            &bob.session,
            bravo.id,
        )
        .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "a plain member does not ask for them"
    );
    let (_, colleagues) = client.get("/v1/members", &bob.session, bravo.id).await;
    let owner = listed(&colleagues, bravo.principal.member_id()).expect("bravo's owner");
    assert_eq!(
        owner["email"],
        Value::Null,
        "a plain member sees no email: {owner}"
    );

    let (status, issue) = client
        .get(&format!("/v1/issues/{issue_id}"), &alpha.token, alpha.id)
        .await;
    assert_eq!(status, StatusCode::OK, "{issue}");
    assert_eq!(
        issue["responsible_member_id"],
        bob_id.to_string(),
        "his history stays as it was"
    );
    let (status, refused) = client
        .post(
            "/v1/issues",
            &alpha.token,
            alpha.id,
            json!({ "title": "For bob", "assignee_member_id": bob_id }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    let (status, refused) = client
        .post(
            &format!("/v1/issues/{issue_id}/update"),
            &alpha.token,
            alpha.id,
            json!({ "responsible_member_id": bob_id }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");

    let (status, reactivated) = client
        .post(
            "/v1/members/reactivate",
            &ada.session,
            alpha.id,
            json!({ "member_id": bob_id }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{reactivated}");
    assert_eq!(reactivated["deactivated_at"], Value::Null);
    let (status, _) = client.get("/v1/members", &bob.session, alpha.id).await;
    assert_eq!(status, StatusCode::OK, "his session works in alpha again");
    let (status, _) = client.get("/v1/members", &bob_token, alpha.id).await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "the revoked token stays revoked"
    );
    test.drop().await;
}

#[tokio::test]
async fn deactivation_in_a_persons_last_organization_ends_their_sessions() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let client = Client::new(&test, "198.51.100.41");
    let dee = person(&test, "dee").await;
    let dee_id = join(&test, &dee, &alpha, "member").await;

    let (status, deactivated) = client
        .post(
            "/v1/members/deactivate",
            &alpha.token,
            alpha.id,
            json!({ "member_id": dee_id }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{deactivated}");
    assert_eq!(deactivated["sessions_ended"], true);
    let (status, _) = client
        .send(Method::GET, "/v1/session", Some(&dee.session), None, None)
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "her session is over");
    test.drop().await;
}

#[tokio::test]
async fn a_reset_link_sets_a_new_password_once_and_ends_every_session_and_token() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let client = Client::new(&test, "198.51.100.42");
    let cara = person(&test, "cara").await;
    let cara_id = join(&test, &cara, &alpha, "admin").await;
    let ada = person(&test, "ada").await;
    join(&test, &ada, &alpha, "admin").await;
    let (status, created) = client
        .post(
            "/v1/api-tokens",
            &cara.session,
            alpha.id,
            json!({ "name": "laptop", "audiences": ["api"], "scopes": ["read"] }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let cara_token = created["token"].as_str().expect("a token").to_owned();

    let (status, refused) = client
        .post(
            "/v1/members/password-reset",
            &ada.session,
            alpha.id,
            json!({ "member_id": alpha.principal.member_id() }),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "an admin makes no link for an owner: {refused}"
    );
    let (status, link) = client
        .post(
            "/v1/members/password-reset",
            &ada.session,
            alpha.id,
            json!({ "member_id": cara_id }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{link}");
    let path = link["path"].as_str().expect("a path");
    let token = path
        .strip_prefix("/password-reset#")
        .expect("the token follows the page's address after #")
        .to_owned();
    assert!(token.starts_with("gremlet_reset_"), "{token}");

    let (status, found) = client
        .public("/v1/password-reset/lookup", json!({ "token": token }))
        .await;
    assert_eq!(status, StatusCode::OK, "{found}");
    assert_eq!(found["email"], cara.email);
    let (status, short) = client
        .public(
            "/v1/password-reset",
            json!({ "token": token, "password": "short" }),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "sign-up's rules hold: {short}"
    );
    let (status, used) = client
        .public(
            "/v1/password-reset",
            json!({ "token": token, "password": "a long new password" }),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{used}");

    let (status, _) = client
        .send(Method::GET, "/v1/session", Some(&cara.session), None, None)
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "her old session is over");
    let (status, _) = client.get("/v1/members", &cara_token, alpha.id).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "and so is her token");
    let (status, signed_in) = client
        .public(
            "/v1/sessions",
            json!({ "email": cara.email, "password": "a long new password", "client": "cli" }),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "the new password signs her in: {signed_in}"
    );

    let (status, reused) = client
        .public(
            "/v1/password-reset",
            json!({ "token": token, "password": "another long password" }),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{reused}");
    let (status, unknown) = client
        .public(
            "/v1/password-reset/lookup",
            json!({ "token": "gremlet_reset_nothing-like-a-real-token-at-all" }),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        reused["detail"], unknown["detail"],
        "used and unknown read the same"
    );

    let (_, link) = client
        .post(
            "/v1/members/password-reset",
            &ada.session,
            alpha.id,
            json!({ "member_id": cara_id }),
        )
        .await;
    let first = link["path"]
        .as_str()
        .expect("a path")
        .replace("/password-reset#", "");
    let (_, link) = client
        .post(
            "/v1/members/password-reset",
            &ada.session,
            alpha.id,
            json!({ "member_id": cara_id }),
        )
        .await;
    let second = link["path"]
        .as_str()
        .expect("a path")
        .replace("/password-reset#", "");
    let (status, replaced) = client
        .public("/v1/password-reset/lookup", json!({ "token": first }))
        .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "a newer link ends the older one"
    );
    assert_eq!(replaced["detail"], unknown["detail"]);
    sqlx::query("UPDATE password_reset SET created_at = now() - interval '2 hours', expires_at = now() - interval '1 hour' WHERE used_at IS NULL AND revoked_at IS NULL")
        .execute(test.database().pool())
        .await
        .expect("the link is made to expire");
    let (status, expired) = client
        .public("/v1/password-reset/lookup", json!({ "token": second }))
        .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "an expired link does not work"
    );
    assert_eq!(expired["detail"], unknown["detail"]);

    let leaked: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM audit_event WHERE summary LIKE '%gremlet_reset_%')
              + (SELECT count(*) FROM change_event WHERE data::text LIKE '%gremlet_reset_%')",
    )
    .fetch_one(test.database().pool())
    .await
    .expect("the logs are read");
    assert_eq!(
        leaked, 0,
        "no token reaches the audit log or the change feed"
    );
    let used: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_event WHERE operation = 'password_reset.used' AND org_id = $1",
    )
    .bind(alpha.id.uuid())
    .fetch_one(test.database().pool())
    .await
    .expect("the audit log is read");
    assert_eq!(used, 1, "using the link is in the audit log");
    test.drop().await;
}

#[tokio::test]
async fn a_reset_link_needs_its_maker_to_manage_every_organization_of_the_person() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let bravo = test.organization("bravo", "BRV").await;
    let client = Client::new(&test, "198.51.100.43");
    let eve = person(&test, "eve").await;
    let eve_id = join(&test, &eve, &alpha, "member").await;
    let eve_in_bravo = join(&test, &eve, &bravo, "owner").await;

    let (status, refused) = client
        .post(
            "/v1/members/password-reset",
            &alpha.token,
            alpha.id,
            json!({ "member_id": eve_id }),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
    let reason = refused.to_string();
    assert!(
        !reason.contains("bravo") && !reason.contains(&bravo.id.to_string()),
        "{reason}"
    );

    let gremlet_core::principal::Principal::Member {
        user_id: alpha_owner,
        ..
    } = alpha.principal
    else {
        panic!("alpha's owner is a member");
    };
    test.database()
        .system()
        .add_member(
            MemberId::new().uuid(),
            bravo.id.uuid(),
            alpha_owner.uuid(),
            "admin",
        )
        .await
        .expect("alpha's owner becomes an admin of bravo");
    let (status, refused) = client
        .post(
            "/v1/members/password-reset",
            &alpha.token,
            alpha.id,
            json!({ "member_id": eve_id }),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "an admin of bravo still does not reach eve, an owner there: {refused}"
    );
    sqlx::query("UPDATE member SET role = 'admin' WHERE id = $1")
        .bind(eve_in_bravo.uuid())
        .execute(test.database().pool())
        .await
        .expect("eve becomes an admin of bravo");
    let (status, link) = client
        .post(
            "/v1/members/password-reset",
            &alpha.token,
            alpha.id,
            json!({ "member_id": eve_id }),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "an admin of every organization of hers may: {link}"
    );

    for _ in 1..5 {
        let (status, link) = client
            .post(
                "/v1/members/password-reset",
                &alpha.token,
                alpha.id,
                json!({ "member_id": eve_id }),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{link}");
    }
    let (status, limited) = client
        .post(
            "/v1/members/password-reset",
            &alpha.token,
            alpha.id,
            json!({ "member_id": eve_id }),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::TOO_MANY_REQUESTS,
        "five links an hour per person: {limited}"
    );

    for _ in 0..10 {
        client
            .public(
                "/v1/password-reset/lookup",
                json!({ "token": "gremlet_reset_guess" }),
            )
            .await;
    }
    let (status, _) = client
        .public(
            "/v1/password-reset/lookup",
            json!({ "token": "gremlet_reset_guess" }),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::TOO_MANY_REQUESTS,
        "guesses are limited per address"
    );
    test.drop().await;
}
