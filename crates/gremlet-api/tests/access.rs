//! Access grants over HTTP: a grant an owner gives a member opens the private project it names,
//! and nothing opens for a colleague the grant does not name.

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
}

impl Client {
    fn new(test: &TestPlatform) -> Self {
        Self {
            app: gremlet_api::router(test.platform.clone()),
        }
    }

    async fn send(
        &self,
        method: Method,
        uri: &str,
        bearer: &str,
        org: OrganizationId,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .header("x-forwarded-for", "198.51.100.51")
            .header(header::AUTHORIZATION, format!("Bearer {bearer}"))
            .header("Gremlet-Organization", org.to_string());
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
        self.send(Method::POST, uri, bearer, org, Some(body)).await
    }

    async fn get(&self, uri: &str, bearer: &str, org: OrganizationId) -> (StatusCode, Value) {
        self.send(Method::GET, uri, bearer, org, None).await
    }
}

/// A person with a session, who joins the organization with the role given.
async fn person(test: &TestPlatform, org: &TestOrganization, name: &str, role: &str) -> String {
    let system = test.database().system();
    let user_id = UserId::new();
    let session = new_session_token();
    system
        .create_user(
            user_id.uuid(),
            &format!("{name}@access.example"),
            name,
            None,
        )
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
        .add_member(MemberId::new().uuid(), org.id.uuid(), user_id.uuid(), role)
        .await
        .expect("a member is added");
    session.token
}

fn names(page: &Value, field: &str) -> Vec<String> {
    let mut names: Vec<String> = page["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item[field].as_str().expect(field).to_owned())
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn a_grant_opens_the_private_project_it_names_and_nothing_else() {
    let Some(test) = TestPlatform::new().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let client = Client::new(&test);
    let given = person(&test, &alpha, "dana", "member").await;
    let other = person(&test, &alpha, "evan", "member").await;

    let (status, closed) = client
        .post(
            "/v1/projects",
            &alpha.token,
            alpha.id,
            json!({ "name": "Closed", "key": "CLSD", "visibility": "private" }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{closed}");
    let project_id = closed["id"].as_str().expect("a project id").to_owned();
    let (status, issue) = client
        .post(
            "/v1/issues",
            &alpha.token,
            alpha.id,
            json!({ "title": "The closed work", "project_id": project_id }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{issue}");
    let issue_id = issue["id"].as_str().expect("an issue id").to_owned();

    // Before any grant the project is out of sight, and it answers as a missing one.
    let (status, page) = client.get("/v1/projects", &given, alpha.id).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert!(
        !names(&page, "name").contains(&"Closed".to_owned()),
        "{page}"
    );
    let (status, _) = client
        .get(&format!("/v1/projects/{project_id}"), &given, alpha.id)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = client
        .get(&format!("/v1/issues/{issue_id}"), &given, alpha.id)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let member_id = listed_member(&client, &alpha, "dana@access.example").await;
    let (status, grants) = client
        .post(
            "/v1/access-grants",
            &alpha.token,
            alpha.id,
            json!({ "project_id": project_id, "member_id": member_id }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{grants}");

    // The grant opens exactly what it names, through the ordinary reads.
    let (status, page) = client.get("/v1/projects", &given, alpha.id).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert!(
        names(&page, "name").contains(&"Closed".to_owned()),
        "a granted project is listed: {page}"
    );
    let (status, project) = client
        .get(&format!("/v1/projects/{project_id}"), &given, alpha.id)
        .await;
    assert_eq!(status, StatusCode::OK, "{project}");
    assert_eq!(project["name"], "Closed");
    let (status, read) = client
        .get(&format!("/v1/issues/{issue_id}"), &given, alpha.id)
        .await;
    assert_eq!(status, StatusCode::OK, "{read}");
    assert_eq!(read["title"], "The closed work");

    // A colleague the grant does not name sees none of it.
    let (status, page) = client.get("/v1/projects", &other, alpha.id).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert!(
        !names(&page, "name").contains(&"Closed".to_owned()),
        "{page}"
    );
    let (status, _) = client
        .get(&format!("/v1/projects/{project_id}"), &other, alpha.id)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Taking it back closes the project again, in the same request.
    let (status, left) = client
        .post(
            "/v1/access-grants/remove",
            &alpha.token,
            alpha.id,
            json!({ "project_id": project_id, "member_id": member_id }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{left}");
    let (status, page) = client.get("/v1/projects", &given, alpha.id).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert!(
        !names(&page, "name").contains(&"Closed".to_owned()),
        "{page}"
    );
    let (status, _) = client
        .get(&format!("/v1/projects/{project_id}"), &given, alpha.id)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// The member a person joined as, by the address owners see.
async fn listed_member(client: &Client, org: &TestOrganization, email: &str) -> String {
    let (status, page) = client.get("/v1/members", &org.token, org.id).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    page["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|member| member["email"] == email)
        .and_then(|member| member["id"].as_str())
        .unwrap_or_else(|| panic!("no member with {email}: {page}"))
        .to_owned()
}
