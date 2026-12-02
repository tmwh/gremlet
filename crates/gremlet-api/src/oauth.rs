//! The OAuth endpoints (architecture sections 9.4 and 10.1): the authorization server's and the
//! MCP server's metadata (RFC 8414, RFC 9728), authorization with PKCE for MCP clients, dynamic
//! client registration (RFC 7591), device authorization for the CLI (RFC 8628), the token
//! endpoint for the authorization code, device and refresh grants (RFC 6749), and revocation
//! (RFC 7009). They answer RFC 6749's error JSON, outside /v1.

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{RawQuery, State};
use axum::http::{Extensions, HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use gremlet_ops::Platform;
use gremlet_ops::authorization::{
    AuthorizeRequest, authorization_server_metadata, protected_resource_metadata,
};
use gremlet_ops::oauth::{OAuthError, TokenRequest};
use serde::Serialize;
use serde_json::json;

use crate::session::client_address;

pub(crate) async fn device_authorization(
    State(platform): State<Arc<Platform>>,
    headers: HeaderMap,
    extensions: Extensions,
    body: Bytes,
) -> Response {
    let form = form(&body);
    let started = platform
        .start_device_sign_in(
            form.get("client_id").map(String::as_str),
            form.get("scope").map(String::as_str),
            &client_address(&headers, &extensions),
            &base(&platform, &headers),
        )
        .await;
    answer(started)
}

/// The protected resource metadata of /mcp (RFC 9728), at the well-known address and at the
/// one with /mcp after it.
pub(crate) async fn protected_resource(
    State(platform): State<Arc<Platform>>,
    headers: HeaderMap,
) -> Response {
    axum::Json(protected_resource_metadata(&base(&platform, &headers))).into_response()
}

/// The authorization server metadata (RFC 8414).
pub(crate) async fn authorization_server(
    State(platform): State<Arc<Platform>>,
    headers: HeaderMap,
) -> Response {
    axum::Json(authorization_server_metadata(&base(&platform, &headers))).into_response()
}

/// Starts an MCP client's authorization: sends the person to the consent page, to its error, or
/// back to the client with an error.
pub(crate) async fn authorize(
    State(platform): State<Arc<Platform>>,
    headers: HeaderMap,
    extensions: Extensions,
    RawQuery(query): RawQuery,
) -> Response {
    let request = authorize_request(query.as_deref().unwrap_or_default());
    let location = platform
        .authorize(
            request,
            &client_address(&headers, &extensions),
            &base(&platform, &headers),
        )
        .await;
    no_store(Redirect::to(&location).into_response())
}

/// Registers a public MCP client (RFC 7591): 201 with its registration.
pub(crate) async fn register(
    State(platform): State<Arc<Platform>>,
    headers: HeaderMap,
    extensions: Extensions,
    body: Bytes,
) -> Response {
    match platform
        .register_client(&body, &client_address(&headers, &extensions))
        .await
    {
        Ok(client) => no_store((StatusCode::CREATED, axum::Json(client)).into_response()),
        Err(failed) => error(&failed),
    }
}

/// The query's fields as an authorization request; a field sent twice keeps its first value.
fn authorize_request(query: &str) -> AuthorizeRequest {
    let mut fields = form(query.as_bytes());
    AuthorizeRequest {
        response_type: fields.remove("response_type"),
        client_id: fields.remove("client_id"),
        redirect_uri: fields.remove("redirect_uri"),
        code_challenge: fields.remove("code_challenge"),
        code_challenge_method: fields.remove("code_challenge_method"),
        scope: fields.remove("scope"),
        state: fields.remove("state"),
        resource: fields.remove("resource"),
    }
}

pub(crate) async fn token(
    State(platform): State<Arc<Platform>>,
    headers: HeaderMap,
    extensions: Extensions,
    body: Bytes,
) -> Response {
    let mut form = form(&body);
    let request = TokenRequest {
        grant_type: form.remove("grant_type"),
        client_id: form.remove("client_id"),
        device_code: form.remove("device_code"),
        refresh_token: form.remove("refresh_token"),
        code: form.remove("code"),
        code_verifier: form.remove("code_verifier"),
        redirect_uri: form.remove("redirect_uri"),
        resource: form.remove("resource"),
    };
    answer(
        platform
            .grant_token(request, &client_address(&headers, &extensions))
            .await,
    )
}

pub(crate) async fn revoke(State(platform): State<Arc<Platform>>, body: Bytes) -> Response {
    let form = form(&body);
    let Some(token) = form.get("token") else {
        return error(&OAuthError {
            error: "invalid_request",
            description: "token is missing".to_owned(),
            status: 400,
            retry_after: None,
        });
    };
    match platform.revoke_oauth_token(token).await {
        Ok(()) => no_store(StatusCode::OK.into_response()),
        Err(failed) => error(&failed),
    }
}

/// A form body's fields; a field sent twice keeps its first value.
fn form(body: &[u8]) -> HashMap<String, String> {
    let mut fields = HashMap::new();
    for (name, value) in url::form_urlencoded::parse(body) {
        fields
            .entry(name.into_owned())
            .or_insert_with(|| value.into_owned());
    }
    fields
}

/// The instance's address: the configured public address, or the one the request was sent to.
pub(crate) fn base(platform: &Platform, headers: &HeaderMap) -> String {
    if let Some(url) = platform.public_url() {
        return url.as_str().trim_end_matches('/').to_owned();
    }
    let first = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(',').next())
            .map(str::trim)
            .filter(|value| !value.is_empty())
    };
    let scheme = first("x-forwarded-proto").unwrap_or("http");
    let host = first("x-forwarded-host")
        .or_else(|| first(header::HOST.as_str()))
        .unwrap_or("localhost");
    format!("{scheme}://{host}")
}

fn answer<T: Serialize>(result: Result<T, OAuthError>) -> Response {
    match result {
        Ok(value) => no_store(axum::Json(value).into_response()),
        Err(failed) => error(&failed),
    }
}

fn error(failed: &OAuthError) -> Response {
    let status = StatusCode::from_u16(failed.status).unwrap_or(StatusCode::BAD_REQUEST);
    let mut response = (
        status,
        axum::Json(json!({
            "error": failed.error,
            "error_description": failed.description,
        })),
    )
        .into_response();
    if let Some(seconds) = failed.retry_after {
        response
            .headers_mut()
            .insert(header::RETRY_AFTER, HeaderValue::from(seconds));
    }
    no_store(response)
}

/// Token answers are never cached (RFC 6749 section 5.1).
fn no_store(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
        .headers_mut()
        .insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
    response
}
