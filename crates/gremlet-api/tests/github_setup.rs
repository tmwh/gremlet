//! The browser's way back from installing the instance's GitHub App (architecture section
//! 14.2), over HTTP against the fake GitHub: the installation is connected only when the
//! session the request carries, as the cookie or a bearer token, belongs to the member who
//! started the flow.

#![allow(clippy::unwrap_used)]

use axum::Router;
use axum::body::Body;
use axum::http::{Request, header};
use gremlet_core::model::Via;
use gremlet_ops::testing::{TestOrganization, TestPlatform};
use serde_json::json;
use tower::ServiceExt;

/// How the request back from GitHub carries a session, if at all.
#[derive(Clone, Copy)]
enum Carried<'a> {
    Nothing,
    Cookie(&'a str),
    Bearer(&'a str),
}

/// Where `GET /v1/github/app/installed` sends the browser.
async fn come_back(app: &Router, query: &str, session: Carried<'_>) -> String {
    let mut request = Request::builder().uri(format!("/v1/github/app/installed?{query}"));
    match session {
        Carried::Nothing => {}
        Carried::Cookie(token) => {
            request = request.header(header::COOKIE, format!("__Host-gremlet_session={token}"));
        }
        Carried::Bearer(token) => {
            request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert!(response.status().is_redirection(), "{}", response.status());
    response.headers()[header::LOCATION]
        .to_str()
        .unwrap()
        .to_owned()
}

async fn connect_state(test: &TestPlatform, org: &TestOrganization) -> String {
    let link = test
        .platform
        .call(
            org.principal.clone(),
            Via::Api,
            "github_installation.connect",
            json!({}),
        )
        .await
        .unwrap();
    url::Url::parse(link["install_url"].as_str().unwrap())
        .unwrap()
        .query_pairs()
        .find(|(key, _)| key == "state")
        .unwrap()
        .1
        .into_owned()
}

#[tokio::test]
async fn the_installation_is_connected_only_for_the_session_that_started_it() {
    let Some(test) = TestPlatform::with_fake_github().await else {
        return;
    };
    let alpha = test.organization("alpha", "ALP").await;
    let bravo = test.organization("bravo", "BRV").await;
    test.github_fixtures(&alpha, None).await;
    test.unclaimed_installation(80, "echo-gh", "Organization", &["carol"], "carol");
    test.unclaimed_installation(81, "foxtrot-gh", "Organization", &["carol"], "carol");
    let fake = test.fake_github();
    let app = gremlet_api::router(test.platform.clone());

    for (session, code) in [
        (Carried::Nothing, "none"),
        (Carried::Cookie(&bravo.token), "elsewhere"),
        (Carried::Bearer(&bravo.token), "bearer-elsewhere"),
    ] {
        let state = connect_state(&test, &alpha).await;
        fake.user_code(code, "carol");
        let refused = come_back(
            &app,
            &format!("installation_id=80&setup_action=install&code={code}&state={state}"),
            session,
        )
        .await;
        assert!(refused.contains("github=failed"), "{refused}");
        assert!(refused.contains("browser"), "{refused}");
    }

    let state = connect_state(&test, &alpha).await;
    fake.user_code("same", "carol");
    let connected = come_back(
        &app,
        &format!("installation_id=80&setup_action=install&code=same&state={state}"),
        Carried::Cookie(&alpha.token),
    )
    .await;
    assert!(connected.ends_with("?github=installed"), "{connected}");
    let state = connect_state(&test, &alpha).await;
    fake.user_code("bearer", "carol");
    let by_bearer = come_back(
        &app,
        &format!("installation_id=81&setup_action=install&code=bearer&state={state}"),
        Carried::Bearer(&alpha.token),
    )
    .await;
    assert!(by_bearer.ends_with("?github=installed"), "{by_bearer}");
    let listed = test
        .platform
        .call(
            alpha.principal.clone(),
            Via::Api,
            "github_installation.list",
            json!({}),
        )
        .await
        .unwrap();
    let accounts: Vec<&str> = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["account_login"].as_str().unwrap())
        .collect();
    assert!(accounts.contains(&"echo-gh"), "{accounts:?}");
    assert!(accounts.contains(&"foxtrot-gh"), "{accounts:?}");
    test.drop().await;
}
