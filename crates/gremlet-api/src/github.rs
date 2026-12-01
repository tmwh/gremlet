//! The browser's way back from GitHub while the instance's App is set up (architecture section
//! 14.2): GitHub sends it to these routes with a one-time code and the state the instance
//! issued, and they send it on to the settings page with the outcome. The state proves who
//! started the flow, so these routes need no session.

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::response::{IntoResponse, Redirect, Response};
use gremlet_core::Error;
use gremlet_ops::Platform;
use gremlet_ops::github::GitHubService;
use serde::Deserialize;

use crate::problem::problem;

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
        Some(id) => github.installed(&query.state, id, &query.code).await,
    };
    finish(github, outcome)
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
