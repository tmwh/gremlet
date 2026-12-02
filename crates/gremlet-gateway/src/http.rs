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

use gremlet_core::id::WorkerId;
use gremlet_core::worker::{
    Enrollment, NewPairing, Registration, StoreError, WorkerCredential,
    enrollment_token_organization,
};
use gremlet_proto::v1::{
    ChallengeRequest, ChallengeResponse, EnrollRequest, EnrollResponse, PairingState,
    PairingStatus, ServerInfo, StartPairingRequest, StartPairingResponse, TokenRequest,
    TokenResponse,
};
use gremlet_proto::{CONTENT_TYPE, PROTOCOL_VERSION, auth_message, paths};

use crate::credentials::{self, display_code, fingerprint, sha256};
use crate::{Gateway, blobs, session, sessions};

pub(crate) fn router(gateway: Gateway) -> Router {
    Router::new()
        .route(paths::PAIRINGS, post(start_pairing))
        .route("/worker/v1/pairings/{id}", get(poll_pairing))
        .route(paths::ENROLL, post(enroll))
        .route(paths::INFO, get(info))
        .route(paths::CHALLENGE, post(challenge))
        .route(paths::TOKEN, post(token))
        .route(paths::CONNECT, get(connect))
        .route(
            "/terminal/v1/sign-in/{terminal_id}",
            get(crate::terminal::open),
        )
        .route(
            "/terminal/v1/workspace/{terminal_id}",
            get(crate::terminal::open_workspace),
        )
        .merge(blobs::router())
        .merge(sessions::router())
        .merge(crate::changes::router())
        .merge(crate::drive::router())
        .with_state(gateway)
}

/// A protobuf response body.
pub(crate) struct Proto<T>(pub(crate) T);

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
pub(crate) struct Failure(pub(crate) StatusCode, pub(crate) &'static str);

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        if self.0 == StatusCode::TOO_MANY_REQUESTS {
            return busy(self.1);
        }
        (self.0, self.1).into_response()
    }
}

/// The answer to a request to try again shortly: too many uploads in progress, or a lock that
/// stayed taken.
pub(crate) fn busy(message: impl Into<String>) -> Response {
    (
        StatusCode::TOO_MANY_REQUESTS,
        [(axum::http::header::RETRY_AFTER, "1")],
        message.into(),
    )
        .into_response()
}

pub(crate) const TOO_MANY_UPLOADS: &str =
    "busy: this worker has too many uploads in progress; try again";

impl From<StoreError> for Failure {
    fn from(error: StoreError) -> Self {
        tracing::error!(%error, "worker store failed");
        Failure(StatusCode::INTERNAL_SERVER_ERROR, "storage failed")
    }
}

const UNAUTHORIZED_TOKEN: Failure = Failure(
    StatusCode::UNAUTHORIZED,
    "missing, expired, or unknown access token",
);
const UNAUTHORIZED_SIGNATURE: Failure = Failure(
    StatusCode::UNAUTHORIZED,
    "the challenge or signature is invalid",
);
const NO_PAIRING: Failure = Failure(StatusCode::NOT_FOUND, "no such pairing");

pub(crate) fn decode<T: Message + Default>(body: Bytes) -> Result<T, Failure> {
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

fn worker_id(id: &str) -> Result<WorkerId, Failure> {
    id.parse()
        .map_err(|_| Failure(StatusCode::BAD_REQUEST, "malformed worker id"))
}

/// A worker's credential, refused when it is unknown or revoked.
async fn live_credential(gateway: &Gateway, id: WorkerId) -> Result<WorkerCredential, Failure> {
    let credential = gateway
        .store()
        .credential(id)
        .await?
        .ok_or(Failure(StatusCode::NOT_FOUND, "no such worker"))?;
    if credential.revoked_at.is_some() {
        return Err(Failure(StatusCode::FORBIDDEN, "the worker was revoked"));
    }
    if credential.owner_deactivated {
        return Err(Failure(
            StatusCode::FORBIDDEN,
            "this worker belongs to a deactivated member: it takes no runs until they are \
             reactivated",
        ));
    }
    Ok(credential)
}

/// The origin members open: the configured one, or the one this request came to.
fn public_url(gateway: &Gateway, headers: &HeaderMap) -> String {
    if let Some(url) = &gateway.config().public_url {
        return url.clone();
    }
    let header = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());
    let scheme = header("x-forwarded-proto").unwrap_or("http");
    let host = header("x-forwarded-host")
        .or_else(|| header(header::HOST.as_str()))
        .unwrap_or("localhost");
    format!("{scheme}://{host}")
}

fn registration(
    public_key_bytes: &[u8],
    hostname: String,
    os: String,
    arch: String,
    worker_version: String,
) -> Result<Registration, Failure> {
    Ok(Registration {
        public_key: public_key(public_key_bytes)?,
        hostname: short(hostname)?,
        os: short(os)?,
        arch: short(arch)?,
        worker_version: short(worker_version)?,
    })
}

async fn info(State(gateway): State<Gateway>) -> Proto<ServerInfo> {
    let config = gateway.config();
    Proto(ServerInfo {
        protocol: Some(PROTOCOL_VERSION),
        min_worker_version: config.min_worker_version.clone(),
        recommended_worker_version: config.recommended_worker_version.clone(),
        server_time: Some(SystemTime::now().into()),
        instance_id: config.instance_id.clone(),
    })
}

async fn enroll(
    State(gateway): State<Gateway>,
    body: Bytes,
) -> Result<Proto<EnrollResponse>, Failure> {
    let request: EnrollRequest = decode(body)?;
    let registration = registration(
        &request.public_key,
        request.hostname,
        request.os,
        request.arch,
        request.worker_version,
    )?;
    let refused = Failure(
        StatusCode::UNAUTHORIZED,
        "the enrollment token is unknown, expired, revoked, or used up",
    );
    let Some(organization_id) = enrollment_token_organization(&request.enrollment_token) else {
        return Err(refused);
    };
    let hostname = registration.hostname.clone();
    let enrollment = gateway
        .store()
        .enroll(
            organization_id,
            sha256(request.enrollment_token.as_bytes()),
            WorkerId::new(),
            registration,
            SystemTime::now(),
        )
        .await?;
    match enrollment {
        Enrollment::Enrolled(enrolled) => {
            tracing::info!(worker_id = %enrolled.worker_id, %hostname, "worker enrolled");
            Ok(Proto(EnrollResponse {
                worker_id: enrolled.worker_id.to_string(),
                organization_id: enrolled.organization_id.to_string(),
                instance_id: gateway.config().instance_id.clone(),
            }))
        }
        Enrollment::Refused => {
            tracing::warn!(%hostname, "refused an enrollment token");
            Err(refused)
        }
        Enrollment::KeyTaken => Err(Failure(
            StatusCode::CONFLICT,
            "another worker already has this public key",
        )),
    }
}

async fn start_pairing(
    State(gateway): State<Gateway>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Proto<StartPairingResponse>, Failure> {
    let request: StartPairingRequest = decode(body)?;
    let registration = registration(
        &request.public_key,
        request.hostname,
        request.os,
        request.arch,
        request.worker_version,
    )?;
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
        confirm_url: format!(
            "{}/workers/pair?code={code}",
            public_url(&gateway, &headers)
        ),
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
    let id = Uuid::parse_str(&id).map_err(|_| NO_PAIRING)?;
    let secret =
        bearer(&headers).ok_or(Failure(StatusCode::UNAUTHORIZED, "missing poll secret"))?;
    let secret_hash = sha256(secret.as_bytes());
    let config = gateway.config();
    let deadline = Instant::now() + config.pairing_poll_timeout;
    loop {
        let pairing = gateway.store().pairing(id).await?;
        let Some(pairing) = pairing.filter(|p| p.pairing.poll_secret_hash == secret_hash) else {
            return Err(NO_PAIRING);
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
    live_credential(&gateway, id).await?;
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
    let nonce: [u8; 32] = request
        .nonce
        .as_slice()
        .try_into()
        .map_err(|_| UNAUTHORIZED_SIGNATURE)?;
    if !gateway
        .store()
        .take_challenge(id, nonce, SystemTime::now())
        .await?
    {
        return Err(UNAUTHORIZED_SIGNATURE);
    }
    let credential = live_credential(&gateway, id).await?;
    let message = auth_message(&gateway.config().instance_id, &nonce);
    if !credentials::verify(&credential.public_key, &message, &request.signature) {
        tracing::warn!(worker_id = %id, "rejected an authentication signature");
        return Err(UNAUTHORIZED_SIGNATURE);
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
    worker_id: WorkerId,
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
    let (credential, token_expires_at) = authenticated_worker(&gateway, &headers).await?;
    let max = usize::try_from(gateway.config().max_frame_bytes).unwrap_or(usize::MAX);
    Ok(upgrade
        .max_message_size(max)
        .max_frame_size(max)
        .on_upgrade(move |socket| session::run(gateway, credential, token_expires_at, socket)))
}

pub(crate) async fn authenticated_worker(
    gateway: &Gateway,
    headers: &HeaderMap,
) -> Result<(WorkerCredential, SystemTime), Failure> {
    let token = bearer(headers).ok_or(UNAUTHORIZED_TOKEN)?;
    let Some((worker_id, token_expires_at)) = gateway
        .store()
        .token(sha256(token.as_bytes()), SystemTime::now())
        .await?
    else {
        return Err(UNAUTHORIZED_TOKEN);
    };
    let credential = live_credential(gateway, worker_id).await?;
    Ok((credential, token_expires_at))
}
