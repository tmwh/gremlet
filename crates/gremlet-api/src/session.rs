//! Sign-in, first-run setup, the current session, and how a request proves its
//! session: a bearer token for native and command-line clients, the
//! `__Host-gremlet_session` cookie for the web app (architecture section 10.1).

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{ConnectInfo, State};
use axum::http::{Extensions, HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use gremlet_core::id::OrganizationId;
use gremlet_core::model::ClientKind;
use gremlet_core::{Error, ErrorCode, Result};
use gremlet_ops::credentials::{Audience, Caller};
use gremlet_ops::schema::{CLIENT_HEADER, SESSION_COOKIE};
use gremlet_ops::{Platform, SessionGrant};
use serde::de::DeserializeOwned;

use crate::problem::problem;

pub(crate) enum Credential {
    Bearer(String),
    Cookie(String),
}

/// The session token a request carries. A bearer token wins over the cookie.
pub(crate) fn credential(headers: &HeaderMap) -> Option<Credential> {
    if let Some(value) = headers.get(header::AUTHORIZATION) {
        return value
            .to_str()
            .ok()
            .and_then(|value| value.strip_prefix("Bearer "))
            .map(|token| Credential::Bearer(token.trim().to_owned()));
    }
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == SESSION_COOKIE)
        .map(|(_, token)| Credential::Cookie(token.to_owned()))
}

/// The member behind a request's credential on the surface it reached, and what the credential
/// lets them call.
pub(crate) async fn authenticate(
    platform: &Platform,
    headers: &HeaderMap,
    extensions: &Extensions,
    token: &str,
    org: Option<OrganizationId>,
    audience: Audience,
) -> Result<Caller> {
    let caller = platform.authenticate(token, org, audience).await;
    limit_failures(platform, headers, extensions, caller)
}

/// Counts a bearer credential the check refused against the client's address, and answers
/// `rate_limited` instead once the address sent too many. The credential is checked first, so a
/// valid one is never refused, and a session cookie never counts.
fn limit_failures<T>(
    platform: &Platform,
    headers: &HeaderMap,
    extensions: &Extensions,
    checked: Result<T>,
) -> Result<T> {
    if checked
        .as_ref()
        .is_err_and(|error| error.code == ErrorCode::Unauthenticated)
        && headers.contains_key(header::AUTHORIZATION)
    {
        let address = client_address(headers, extensions);
        platform.check_bearer_failures(&address)?;
        platform.bearer_failed(&address);
    }
    checked
}

/// The session token of a request that must be signed in. A state-changing
/// request authenticated by the cookie must also pass [`check_web_write`].
pub(crate) fn session_token(headers: &HeaderMap, method: &Method) -> Result<String> {
    match credential(headers) {
        Some(Credential::Bearer(token)) => Ok(token),
        Some(Credential::Cookie(token)) => {
            if !matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) {
                check_web_write(headers)?;
            }
            Ok(token)
        }
        None => Err(Error::unauthenticated(format!(
            "send a session token as Authorization: Bearer <token>, or the {SESSION_COOKIE} cookie"
        ))),
    }
}

/// A write from the web app carries `Gremlet-Client: web`, which a cross-site
/// form cannot set, and, when the browser sends one, this instance's `Origin`.
pub(crate) fn check_web_write(headers: &HeaderMap) -> Result<()> {
    let client = headers
        .get(CLIENT_HEADER)
        .and_then(|value| value.to_str().ok());
    if client != Some("web") {
        return Err(Error::forbidden(format!(
            "a request authenticated by the session cookie must send {CLIENT_HEADER}: web"
        )));
    }
    if let Some(origin) = headers.get(header::ORIGIN)
        && !same_origin(origin, headers)
    {
        return Err(Error::forbidden("the request comes from another origin"));
    }
    Ok(())
}

/// Whether `Origin` names the host the request was sent to: the `Host` header,
/// or the first `X-Forwarded-Host` when a proxy rewrote it.
fn same_origin(origin: &HeaderValue, headers: &HeaderMap) -> bool {
    let Some(authority) = origin.to_str().ok().and_then(|origin| {
        origin
            .strip_prefix("https://")
            .or_else(|| origin.strip_prefix("http://"))
    }) else {
        return false;
    };
    let forwarded = headers
        .get("x-forwarded-host")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(',').next())
        .map(str::trim);
    let host = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok());
    [forwarded, host]
        .into_iter()
        .flatten()
        .any(|host| host.eq_ignore_ascii_case(authority))
}

/// The address sign-in failures are counted against: the peer, or, when the peer
/// is a proxy on a private network, the address it appended to `X-Forwarded-For`.
pub(crate) fn client_address(headers: &HeaderMap, extensions: &Extensions) -> String {
    let peer = extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(address)| address.ip());
    let behind_proxy = peer.is_none_or(|ip| match ip {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private(),
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local(),
    });
    let forwarded = headers
        .get("x-forwarded-for")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.rsplit(',').next())
        .map(str::trim)
        .filter(|value| value.parse::<IpAddr>().is_ok());
    match (behind_proxy, forwarded, peer) {
        (true, Some(forwarded), _) => forwarded.to_owned(),
        (_, _, Some(peer)) => peer.to_string(),
        _ => "unknown".to_owned(),
    }
}

fn json_body<T: DeserializeOwned>(body: &[u8]) -> Result<T> {
    serde_json::from_slice(body)
        .map_err(|error| Error::invalid_input(format!("the request body: {error}")))
}

fn session_cookie(token: &str, max_age: i64) -> HeaderValue {
    HeaderValue::from_str(&format!(
        "{SESSION_COOKIE}={token}; Path=/; HttpOnly; Secure; SameSite=Lax; Max-Age={max_age}"
    ))
    .expect("a session token is a valid header value")
}

fn signed_in(grant: SessionGrant, kind: ClientKind) -> Response {
    let max_age =
        (grant.signed_in.session.expires_at.0 - time::OffsetDateTime::now_utc()).whole_seconds();
    let mut response = (StatusCode::CREATED, axum::Json(grant.signed_in)).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if kind == ClientKind::Web {
        headers.insert(header::SET_COOKIE, session_cookie(&grant.token, max_age));
    }
    response
}

fn respond(result: Result<Response>) -> Response {
    result.unwrap_or_else(|error| problem(&error))
}

pub(crate) async fn setup_status(State(platform): State<Arc<Platform>>) -> Response {
    respond(
        platform
            .setup_status()
            .await
            .map(|status| axum::Json(status).into_response()),
    )
}

pub(crate) async fn complete_setup(
    State(platform): State<Arc<Platform>>,
    headers: HeaderMap,
    extensions: Extensions,
    body: Bytes,
) -> Response {
    respond(
        async {
            let input: gremlet_ops::SetupInput = json_body(&body)?;
            let kind = input.client;
            if kind == ClientKind::Web {
                check_web_write(&headers)?;
            }
            let grant = platform
                .complete_setup(input, &client_address(&headers, &extensions))
                .await?;
            Ok(signed_in(grant, kind))
        }
        .await,
    )
}

pub(crate) async fn sign_in(
    State(platform): State<Arc<Platform>>,
    headers: HeaderMap,
    extensions: Extensions,
    body: Bytes,
) -> Response {
    respond(
        async {
            let input: gremlet_ops::SignInInput = json_body(&body)?;
            let kind = input.client;
            if kind == ClientKind::Web {
                check_web_write(&headers)?;
            }
            let grant = platform
                .sign_in(input, &client_address(&headers, &extensions))
                .await?;
            Ok(signed_in(grant, kind))
        }
        .await,
    )
}

/// What an invitation link offers before anyone accepts it. The token is in the body, never
/// the URL, and the answer is never cached.
pub(crate) async fn invitation_preview(
    State(platform): State<Arc<Platform>>,
    body: Bytes,
) -> Response {
    respond(
        async {
            let input: gremlet_ops::InvitationTokenInput = json_body(&body)?;
            let preview = platform.invitation_preview(input).await?;
            Ok(no_store(axum::Json(preview).into_response()))
        }
        .await,
    )
}

/// Accepts an invitation link: the person joins the organization with the role the link carries
/// and is signed in, unless the organization invites by email only.
pub(crate) async fn accept_invitation(
    State(platform): State<Arc<Platform>>,
    headers: HeaderMap,
    extensions: Extensions,
    body: Bytes,
) -> Response {
    respond(
        async {
            let input: gremlet_ops::AcceptInvitationInput = json_body(&body)?;
            let kind = input.client;
            if kind == ClientKind::Web {
                check_web_write(&headers)?;
            }
            let grant = platform
                .accept_invitation(input, &client_address(&headers, &extensions))
                .await?;
            Ok(signed_in(grant, kind))
        }
        .await,
    )
}

/// Who a password reset link is for, while it works. The token is in the body, never the URL.
pub(crate) async fn password_reset_lookup(
    State(platform): State<Arc<Platform>>,
    headers: HeaderMap,
    extensions: Extensions,
    body: Bytes,
) -> Response {
    respond(
        async {
            let input: gremlet_ops::PasswordResetLookupInput = json_body(&body)?;
            let view = platform
                .password_reset_lookup(input, &client_address(&headers, &extensions))
                .await?;
            Ok(no_store(axum::Json(view).into_response()))
        }
        .await,
    )
}

/// Sets a new password with a reset link. Every session and token of the person ends; the
/// person then signs in.
pub(crate) async fn use_password_reset(
    State(platform): State<Arc<Platform>>,
    headers: HeaderMap,
    extensions: Extensions,
    body: Bytes,
) -> Response {
    respond(
        async {
            let input: gremlet_ops::PasswordResetInput = json_body(&body)?;
            platform
                .use_password_reset(input, &client_address(&headers, &extensions))
                .await?;
            Ok(no_store(StatusCode::NO_CONTENT.into_response()))
        }
        .await,
    )
}

fn no_store(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

pub(crate) async fn current(
    State(platform): State<Arc<Platform>>,
    headers: HeaderMap,
    extensions: Extensions,
) -> Response {
    respond(
        async {
            let token = session_token(&headers, &Method::GET)?;
            let info = platform.current_session(&token).await;
            let info = limit_failures(&platform, &headers, &extensions, info)?;
            Ok(axum::Json(info).into_response())
        }
        .await,
    )
}

pub(crate) async fn sign_out(
    State(platform): State<Arc<Platform>>,
    headers: HeaderMap,
) -> Response {
    respond(
        async {
            let token = session_token(&headers, &Method::DELETE)?;
            platform.sign_out(&token).await?;
            let mut response = StatusCode::NO_CONTENT.into_response();
            if matches!(credential(&headers), Some(Credential::Cookie(_))) {
                response
                    .headers_mut()
                    .insert(header::SET_COOKIE, session_cookie("", 0));
            }
            Ok(response)
        }
        .await,
    )
}
