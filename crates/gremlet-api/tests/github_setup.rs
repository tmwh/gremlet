//! The browser's way back from installing the instance's GitHub App (architecture section
//! 14.2), over HTTP against the fake GitHub: the installation is connected only when the
//! browser's session cookie belongs to the member who started the flow.

#![allow(clippy::unwrap_used)]

use axum::Router;
use axum::body::Body;
use axum::http::{Request, header};
use gremlet_core::model::Via;
use gremlet_ops::testing::{TestOrganization, TestPlatform};
use serde_json::json;
use tower::ServiceExt;

/// Where `GET /v1/github/app/installed` sends the browser, sent with `cookie` if any.
async fn come_back(app: &Router, query: &str, cookie: Option<&str>) -> String {
    let mut request = Request::builder().uri(format!("/v1/github/app/installed?{query}"));
    if let Some(token) = cookie {
        request = request.header(header::COOKIE, format!("__Host-gremlet_session={token}"));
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
    let fake = test.fake_github();
    let app = gremlet_api::router(test.platform.clone());

    for (cookie, code) in [(None, "none"), (Some(bravo.token.as_str()), "elsewhere")] {
        let state = connect_state(&test, &alpha).await;
        fake.user_code(code, "carol");
        let refused = come_back(
            &app,
            &format!("installation_id=80&setup_action=install&code={code}&state={state}"),
            cookie,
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
        Some(&alpha.token),
    )
    .await;
    assert!(connected.ends_with("?github=installed"), "{connected}");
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
    test.drop().await;
}
