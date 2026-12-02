//! The browser's way back from GitHub while the instance's App is set up (architecture section
//! 14.2): GitHub sends it to these routes with a one-time code and the state the instance
//! issued, and they send it on to the settings page with the outcome. The state proves who
//! started the flow; the installation's way back also needs the browser's session to be that
//! person's, so a link carrying someone's state does nothing in another browser. GitHub's
//! webhook deliveries (section 14.4) are proven by their signature instead.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use gremlet_core::Error;
use gremlet_ops::Platform;
use gremlet_ops::github::GitHubService;
use gremlet_ops::pull_requests::WebhookOutcome;
use serde::Deserialize;

use crate::problem::problem;
use crate::session::{Credential, credential};

#[derive(Deserialize)]
pub(crate) struct Created {
    #[serde(default)]
    code: String,
    #[serde(default)]
    state: String,
}

#[derive(Deserialize)]
pub(crate) struct Installed {
    #[serde(default)]
    code: String,
    #[serde(default)]
    state: String,
    installation_id: Option<i64>,
    #[serde(default)]
    setup_action: String,
}

/// `GET /v1/github/app/created`: GitHub created the App from the manifest.
pub(crate) async fn created(
    State(platform): State<Arc<Platform>>,
    Query(query): Query<Created>,
) -> Response {
    let Some(github) = platform.github() else {
        return problem(&Error::not_found(
            "this instance does not serve a GitHub App",
        ));
    };
    let outcome = github.app_created(&query.state, &query.code).await;
    finish(github, outcome)
}

/// `GET /v1/github/app/installed`: GitHub installed the App, or asked an owner of the account
/// to approve the installation.
pub(crate) async fn installed(
    State(platform): State<Arc<Platform>>,
    headers: HeaderMap,
    Query(query): Query<Installed>,
) -> Response {
    let Some(github) = platform.github() else {
        return problem(&Error::not_found(
            "this instance does not serve a GitHub App",
        ));
    };
    let outcome = match query.installation_id {
        None if query.setup_action == "request" => Ok(github.settings_url("requested")),
        None => Err(Error::invalid_input("GitHub named no installation")),
        Some(id) => {
            let signed_in = match credential(&headers) {
                Some(Credential::Bearer(token) | Credential::Cookie(token)) => {
                    platform.session_user(&token).await
                }
                None => None,
            };
            github
                .installed(
                    &query.state,
                    id,
                    &query.code,
                    signed_in.map(|user| user.uuid()),
                )
                .await
        }
    };
    finish(github, outcome)
}

/// `POST /v1/github/webhook`: a delivery from GitHub. A signed delivery is recorded, a
/// redelivery does nothing, and either is answered at once; an unsigned one is refused.
pub(crate) async fn webhook(
    State(platform): State<Arc<Platform>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned()
    };
    match platform
        .github_webhook(
            &header("x-github-event"),
            &header("x-github-delivery"),
            &header("x-hub-signature-256"),
            &body,
        )
        .await
    {
        Ok(WebhookOutcome::Refused) => problem(&Error::unauthenticated(
            "the delivery's signature does not match",
        )),
        Ok(WebhookOutcome::Duplicate | WebhookOutcome::Accepted) => {
            StatusCode::NO_CONTENT.into_response()
        }
        Err(error) => problem(&error),
    }
}

fn finish(github: &GitHubService, outcome: gremlet_core::Result<String>) -> Response {
    match outcome {
        Ok(to) => Redirect::to(&to).into_response(),
        Err(error) => {
            tracing::warn!(error = %error.message, "a GitHub setup step failed");
            let reason: String =
                url::form_urlencoded::byte_serialize(error.message.as_bytes()).collect();
            Redirect::to(&format!(
                "{}&reason={reason}",
                github.settings_url("failed")
            ))
            .into_response()
        }
    }
}
