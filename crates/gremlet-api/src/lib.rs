//! axum routers: REST, SSE, authentication, the OAuth server, remote MCP, and the static web app.
//!
//! The REST routes are generated from the operation registry: one route per
//! operation exposed on the API, each a thin caller of [`Platform::call`]. Sign-in,
//! first-run setup, the current session, and the change stream are written by hand.

mod cors;
mod github;
mod mcp;
mod oauth;
mod problem;
mod session;
mod stream;
mod web;

use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{RawPathParams, RawQuery, State};
use axum::http::{Extensions, HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodFilter, get, on, post};
use gremlet_core::build_info;
use gremlet_core::id::OrganizationId;
use gremlet_core::model::Via;
use gremlet_core::{Error, Result};
use gremlet_ops::credentials::{self, Audience};
use gremlet_ops::schema::ORGANIZATION_HEADER;
use gremlet_ops::{HttpMethod, OperationDef, Platform};
use serde_json::json;

use crate::problem::problem;

/// `/healthz`: 200 while the database answers, 503 otherwise. Served by every role.
pub fn health_router(platform: Arc<Platform>) -> Router {
    Router::new()
        .route("/healthz", get(health))
        .with_state(platform)
}

/// Large enough for an attachment of 10 MiB sent as base64 text in a JSON body.
const REQUEST_BODY_LIMIT: usize = 14 * 1024 * 1024;

/// The `api` role: the REST API under `/v1` and the embedded web app.
pub fn router(platform: Arc<Platform>) -> Router {
    let mut router = Router::new();
    for def in platform
        .registry()
        .definitions()
        .filter(|def| def.exposure.api)
    {
        let filter = match def.http.method {
            HttpMethod::Get => MethodFilter::GET,
            HttpMethod::Post => MethodFilter::POST,
        };
        let handler = move |State(platform): State<Arc<Platform>>,
                            headers: HeaderMap,
                            extensions: Extensions,
                            path: RawPathParams,
                            RawQuery(query): RawQuery,
                            body: Bytes| async move {
            let path: Vec<(String, String)> = path
                .iter()
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect();
            match handle(
                &platform,
                def,
                &headers,
                &extensions,
                &path,
                query.as_deref().unwrap_or_default(),
                &body,
            )
            .await
            {
                Ok(output) => {
                    let status = StatusCode::from_u16(def.http.status).unwrap_or(StatusCode::OK);
                    (status, axum::Json(output)).into_response()
                }
                Err(error) => problem(&error),
            }
        };
        router = router.route(def.http.path, on(filter, handler));
    }
    router
        .route(
            "/v1/setup",
            get(session::setup_status).post(session::complete_setup),
        )
        .route("/v1/sessions", post(session::sign_in))
        .route("/v1/invitations/preview", post(session::invitation_preview))
        .route("/v1/invitations/accept", post(session::accept_invitation))
        .route(
            "/v1/password-reset/lookup",
            post(session::password_reset_lookup),
        )
        .route("/v1/password-reset", post(session::use_password_reset))
        .route(
            "/v1/session",
            get(session::current).delete(session::sign_out),
        )
        .route("/v1/stream", get(stream::open))
        .route(
            "/oauth/device_authorization",
            post(oauth::device_authorization),
        )
        .route("/oauth/token", post(oauth::token))
        .route("/oauth/revoke", post(oauth::revoke))
        .route("/oauth/authorize", get(oauth::authorize))
        .route("/oauth/register", post(oauth::register))
        .route(
            "/.well-known/oauth-protected-resource",
            get(oauth::protected_resource),
        )
        .route(
            "/.well-known/oauth-protected-resource/mcp",
            get(oauth::protected_resource),
        )
        .route(
            "/.well-known/oauth-authorization-server",
            get(oauth::authorization_server),
        )
        .route(
            gremlet_ops::authorization::MCP_PATH,
            axum::routing::any_service(mcp::service(platform.clone())).layer(
                axum::middleware::from_fn_with_state(platform.clone(), mcp::authenticated),
            ),
        )
        .route("/v1/github/app/created", get(github::created))
        .route("/v1/github/app/installed", get(github::installed))
        .route("/v1/github/webhook", post(github::webhook))
        .route("/v1", axum::routing::any(api_not_found))
        .route("/v1/{*rest}", axum::routing::any(api_not_found))
        .fallback(web::serve)
        .layer(axum::extract::DefaultBodyLimit::max(REQUEST_BODY_LIMIT))
        .layer(axum::middleware::from_fn(cors::desktop_origins))
        .layer(axum::middleware::from_fn(web::security_headers))
        .with_state(platform)
}

async fn handle(
    platform: &Platform,
    def: OperationDef,
    headers: &HeaderMap,
    extensions: &Extensions,
    path: &[(String, String)],
    query: &str,
    body: &[u8],
) -> Result<serde_json::Value> {
    let method = match def.http.method {
        HttpMethod::Get => Method::GET,
        HttpMethod::Post => Method::POST,
    };
    let token = session::session_token(headers, &method)?;
    let org_id: Option<OrganizationId> = headers
        .get(ORGANIZATION_HEADER)
        .and_then(|value| value.to_str().ok())
        .map(|value| {
            value
                .parse()
                .map_err(|error| Error::invalid_input(format!("{ORGANIZATION_HEADER}: {error}")))
        })
        .transpose()?;
    if org_id.is_none() && !credentials::is_token(&token) {
        return Err(Error::invalid_input(format!(
            "the {ORGANIZATION_HEADER} header is required"
        )));
    }
    let caller =
        session::authenticate(platform, headers, extensions, &token, org_id, Audience::Api).await?;
    caller.grant.allows(&def)?;
    let input = platform
        .registry()
        .decode_http(def.name, path, query, body)?;
    platform.call_as(&caller, Via::Api, def.name, input).await
}

async fn api_not_found() -> Response {
    problem(&Error::not_found("there is no such API route"))
}

async fn health(State(platform): State<Arc<Platform>>) -> Response {
    let (code, status) = if platform.database_reachable().await {
        (StatusCode::OK, "ok")
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, "unavailable")
    };
    (
        code,
        axum::Json(json!({
            "status": status,
            "version": build_info::VERSION,
            "commit": build_info::COMMIT,
        })),
    )
        .into_response()
}
