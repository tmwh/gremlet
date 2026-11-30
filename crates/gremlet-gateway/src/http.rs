//! The HTTPS endpoints of section 4.2 and the WebSocket upgrade.

use std::time::{Instant, SystemTime};

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use prost::Message;
use uuid::Uuid;

use gremlet_proto::v1::{
    ChallengeRequest, ChallengeResponse, PairingState, PairingStatus, StartPairingRequest,
    StartPairingResponse, TokenRequest, TokenResponse,
};
use gremlet_proto::{CONTENT_TYPE, auth_message, paths};

use crate::credentials::{self, display_code, fingerprint, sha256};
use crate::store::{NewPairing, Registration, StoreError};
use crate::{Gateway, session};

pub(crate) fn router(gateway: Gateway) -> Router {
    Router::new()
        .route(paths::PAIRINGS, post(start_pairing))
        .route("/worker/v1/pairings/{id}", get(poll_pairing))
        .route(paths::CHALLENGE, post(challenge))
        .route(paths::TOKEN, post(token))
        .route(paths::CONNECT, get(connect))
        .with_state(gateway)
}

/// A protobuf response body.
struct Proto<T>(T);

impl<T: Message> IntoResponse for Proto<T> {
    fn into_response(self) -> Response {
        (
            [(header::CONTENT_TYPE, CONTENT_TYPE)],
            self.0.encode_to_vec(),
        )
            .into_response()
    }
}

/// An error answer: a status and a short plain-text reason.
#[derive(Debug)]
pub(crate) struct Failure(StatusCode, &'static str);

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        (self.0, self.1).into_response()
    }
}

impl From<StoreError> for Failure {
    fn from(error: StoreError) -> Self {
        tracing::error!(%error, "worker store failed");
        Failure(StatusCode::INTERNAL_SERVER_ERROR, "storage failed")
    }
}

fn decode<T: Message + Default>(body: Bytes) -> Result<T, Failure> {
    T::decode(body).map_err(|_| Failure(StatusCode::BAD_REQUEST, "malformed protobuf body"))
}

pub(crate) fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .map(str::trim)
        .filter(|token| !token.is_empty())
}

fn short(field: String) -> Result<String, Failure> {
    if field.len() > 255 {
        return Err(Failure(
            StatusCode::BAD_REQUEST,
            "a field is longer than 255 bytes",
        ));
    }
    Ok(field)
}

fn public_key(bytes: &[u8]) -> Result<[u8; 32], Failure> {
    bytes
        .try_into()
        .ok()
        .filter(credentials::is_valid_public_key)
        .ok_or(Failure(
            StatusCode::BAD_REQUEST,
            "not an Ed25519 public key",
        ))
}

fn worker_id(id: &str) -> Result<Uuid, Failure> {
    Uuid::parse_str(id).map_err(|_| Failure(StatusCode::BAD_REQUEST, "malformed worker id"))
}

async fn start_pairing(
    State(gateway): State<Gateway>,
    body: Bytes,
) -> Result<Proto<StartPairingResponse>, Failure> {
    let request: StartPairingRequest = decode(body)?;
    let registration = Registration {
        public_key: public_key(&request.public_key)?,
        hostname: short(request.hostname)?,
        os: short(request.os)?,
        arch: short(request.arch)?,
        worker_version: short(request.worker_version)?,
    };
    let config = gateway.config();
    let now = SystemTime::now();
    let expires_at = now + config.pairing_ttl;
    let poll_secret = credentials::new_secret("gwp_");
    let id = Uuid::now_v7();

    let mut attempts = 0;
    let code = loop {
        let code = credentials::new_code();
        let pairing = NewPairing {
            id,
            code: code.clone(),
            poll_secret_hash: sha256(poll_secret.as_bytes()),
            registration: registration.clone(),
            created_at: now,
            expires_at,
        };
        match gateway.store().create_pairing(pairing).await {
            Ok(()) => break code,
            Err(StoreError::CodeTaken) if attempts < 8 => attempts += 1,
            Err(error) => return Err(error.into()),
        }
    };
    let code = display_code(&code);
    tracing::info!(pairing_id = %id, hostname = %registration.hostname, "pairing started");
    Ok(Proto(StartPairingResponse {
        pairing_id: id.to_string(),
        confirm_url: format!("{}/workers/pair?code={code}", config.public_url),
        code,
        expires_at: Some(expires_at.into()),
        poll_secret,
        key_fingerprint: fingerprint(&registration.public_key),
    }))
}

async fn poll_pairing(
    State(gateway): State<Gateway>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Proto<PairingStatus>, Failure> {
    let not_found = Failure(StatusCode::NOT_FOUND, "no such pairing");
    let id = Uuid::parse_str(&id).map_err(|_| Failure(StatusCode::NOT_FOUND, "no such pairing"))?;
    let secret =
        bearer(&headers).ok_or(Failure(StatusCode::UNAUTHORIZED, "missing poll secret"))?;
    let secret_hash = sha256(secret.as_bytes());
    let config = gateway.config();
    let deadline = Instant::now() + config.pairing_poll_timeout;
    loop {
        let pairing = gateway.store().pairing(id).await?;
        let Some(pairing) = pairing.filter(|p| p.pairing.poll_secret_hash == secret_hash) else {
            return Err(not_found);
        };
        let status = |state: PairingState| PairingStatus {
            state: state.into(),
            ..PairingStatus::default()
        };
        if let Some(confirmed) = pairing.confirmed {
            return Ok(Proto(PairingStatus {
                state: PairingState::Confirmed.into(),
                worker_id: confirmed.worker_id.to_string(),
                organization_id: confirmed.organization_id.to_string(),
                instance_id: config.instance_id.clone(),
            }));
        }
        if SystemTime::now() >= pairing.pairing.expires_at {
            return Ok(Proto(status(PairingState::Expired)));
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(Proto(status(PairingState::Pending)));
        }
        tokio::time::sleep(remaining.min(config.pairing_poll_interval)).await;
    }
}

async fn challenge(
    State(gateway): State<Gateway>,
    body: Bytes,
) -> Result<Proto<ChallengeResponse>, Failure> {
    let request: ChallengeRequest = decode(body)?;
    let id = worker_id(&request.worker_id)?;
    let worker = gateway
        .store()
        .worker(id)
        .await?
        .ok_or(Failure(StatusCode::NOT_FOUND, "no such worker"))?;
    if worker.revoked_at.is_some() {
        return Err(Failure(StatusCode::FORBIDDEN, "the worker was revoked"));
    }
    let nonce = credentials::random::<32>();
    let expires_at = SystemTime::now() + gateway.config().challenge_ttl;
    gateway
        .store()
        .create_challenge(id, nonce, expires_at)
        .await?;
    Ok(Proto(ChallengeResponse {
        nonce: nonce.to_vec(),
        expires_at: Some(expires_at.into()),
    }))
}

async fn token(
    State(gateway): State<Gateway>,
    body: Bytes,
) -> Result<Proto<TokenResponse>, Failure> {
    let request: TokenRequest = decode(body)?;
    let id = worker_id(&request.worker_id)?;
    let unauthorized = Failure(
        StatusCode::UNAUTHORIZED,
        "the challenge or signature is invalid",
    );
    let nonce: [u8; 32] = request.nonce.as_slice().try_into().map_err(|_| {
        Failure(
            StatusCode::UNAUTHORIZED,
            "the challenge or signature is invalid",
        )
    })?;
    let now = SystemTime::now();
    if !gateway.store().take_challenge(id, nonce, now).await? {
        return Err(unauthorized);
    }
    let worker = gateway
        .store()
        .worker(id)
        .await?
        .ok_or(Failure(StatusCode::NOT_FOUND, "no such worker"))?;
    if worker.revoked_at.is_some() {
        return Err(Failure(StatusCode::FORBIDDEN, "the worker was revoked"));
    }
    let message = auth_message(&gateway.config().instance_id, &nonce);
    if !credentials::verify(
        &worker.registration.public_key,
        &message,
        &request.signature,
    ) {
        tracing::warn!(worker_id = %id, "rejected an authentication signature");
        return Err(unauthorized);
    }
    let (access_token, expires_at) = mint_token(&gateway, id).await?;
    Ok(Proto(TokenResponse {
        access_token,
        expires_at: Some(expires_at.into()),
    }))
}

/// A new access token for a worker, stored by its hash.
pub(crate) async fn mint_token(
    gateway: &Gateway,
    worker_id: Uuid,
) -> Result<(String, SystemTime), StoreError> {
    let token = credentials::new_secret("gwt_");
    let expires_at = SystemTime::now() + gateway.config().token_ttl;
    gateway
        .store()
        .create_token(sha256(token.as_bytes()), worker_id, expires_at)
        .await?;
    Ok((token, expires_at))
}

async fn connect(
    State(gateway): State<Gateway>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Result<Response, Failure> {
    if gateway.shutting_down() {
        return Err(Failure(
            StatusCode::SERVICE_UNAVAILABLE,
            "this gateway is shutting down",
        ));
    }
    let unauthorized = Failure(
        StatusCode::UNAUTHORIZED,
        "missing, expired, or unknown access token",
    );
    let token = bearer(&headers).ok_or(Failure(
        StatusCode::UNAUTHORIZED,
        "missing, expired, or unknown access token",
    ))?;
    let Some((worker_id, token_expires_at)) = gateway
        .store()
        .token(sha256(token.as_bytes()), SystemTime::now())
        .await?
    else {
        return Err(unauthorized);
    };
    let revoked = gateway
        .store()
        .worker(worker_id)
        .await?
        .is_none_or(|worker| worker.revoked_at.is_some());
    if revoked {
        return Err(Failure(StatusCode::FORBIDDEN, "the worker was revoked"));
    }
    let max = usize::try_from(gateway.config().max_frame_bytes).unwrap_or(usize::MAX);
    Ok(upgrade
        .max_message_size(max)
        .max_frame_size(max)
        .on_upgrade(move |socket| session::run(gateway, worker_id, token_expires_at, socket)))
}
