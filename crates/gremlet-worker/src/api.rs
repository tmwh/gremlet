//! The worker's HTTPS requests to /worker/v1 (section 4.2).

use std::sync::Arc;

use prost::Message;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};

use gremlet_proto::v1::{
    ChallengeRequest, ChallengeResponse, EnrollRequest, EnrollResponse, PairingStatus, ServerInfo,
    StartPairingRequest, StartPairingResponse, TokenRequest, TokenResponse,
};
use gremlet_proto::{CONTENT_TYPE as PROTOBUF, paths};

/// A failed request.
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    /// The server could not be reached, or the TLS setup failed.
    #[error("cannot reach the platform: {0}")]
    Transport(String),
    /// The platform answered with an error status.
    #[error("the platform answered {status}: {message}")]
    Status {
        /// The HTTP status.
        status: u16,
        /// The platform's reason.
        message: String,
    },
    /// The answer was not the expected protobuf message.
    #[error("the platform sent a malformed answer")]
    Malformed,
}

/// A client of one platform's worker endpoints.
#[derive(Clone, Debug)]
pub struct Api {
    http: reqwest::Client,
    origin: String,
    tls: Arc<rustls::ClientConfig>,
}

/// TLS with the operating system's trust store and the ring provider.
fn tls_config() -> Result<rustls::ClientConfig, ApiError> {
    use rustls_platform_verifier::BuilderVerifierExt as _;
    let failed = |error: rustls::Error| ApiError::Transport(error.to_string());
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let builder = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(failed)?;
    Ok(builder
        .with_platform_verifier()
        .map_err(failed)?
        .with_no_client_auth())
}

impl Api {
    /// A client for the platform at `origin`, for example
    /// `https://gremlet.example.com`.
    pub fn new(origin: &str) -> Result<Self, ApiError> {
        let tls = tls_config()?;
        let http = reqwest::Client::builder()
            .tls_backend_preconfigured(tls.clone())
            .user_agent(concat!("gremlet-worker/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(std::time::Duration::from_secs(10))
            .build()
            .map_err(|error| ApiError::Transport(error.to_string()))?;
        Ok(Self {
            http,
            origin: origin.trim_end_matches('/').to_owned(),
            tls: Arc::new(tls),
        })
    }

    /// The TLS configuration, for the WebSocket.
    pub(crate) fn tls(&self) -> Arc<rustls::ClientConfig> {
        self.tls.clone()
    }

    /// The WebSocket URL.
    pub fn connect_url(&self) -> String {
        let origin = if let Some(rest) = self.origin.strip_prefix("https://") {
            format!("wss://{rest}")
        } else if let Some(rest) = self.origin.strip_prefix("http://") {
            format!("ws://{rest}")
        } else {
            self.origin.clone()
        };
        format!("{origin}{}", paths::CONNECT)
    }

    async fn send<T: Message + Default>(
        &self,
        request: reqwest::RequestBuilder,
    ) -> Result<T, ApiError> {
        let response = request
            .header(CONTENT_TYPE, PROTOBUF)
            .send()
            .await
            .map_err(|error| ApiError::Transport(error.to_string()))?;
        let status = response.status();
        let body = response
            .bytes()
            .await
            .map_err(|error| ApiError::Transport(error.to_string()))?;
        if !status.is_success() {
            return Err(ApiError::Status {
                status: status.as_u16(),
                message: String::from_utf8_lossy(&body).chars().take(200).collect(),
            });
        }
        T::decode(body).map_err(|_| ApiError::Malformed)
    }

    fn post(&self, path: &str, body: &impl Message) -> reqwest::RequestBuilder {
        self.http
            .post(format!("{}{path}", self.origin))
            .body(body.encode_to_vec())
    }

    /// POST /worker/v1/pairings.
    pub async fn start_pairing(
        &self,
        request: &StartPairingRequest,
    ) -> Result<StartPairingResponse, ApiError> {
        self.send(self.post(paths::PAIRINGS, request)).await
    }

    /// GET /worker/v1/pairings/{id}: a long poll.
    pub async fn poll_pairing(
        &self,
        pairing_id: &str,
        poll_secret: &str,
    ) -> Result<PairingStatus, ApiError> {
        let request = self
            .http
            .get(format!(
                "{}{}{pairing_id}",
                self.origin,
                paths::PAIRING_PREFIX
            ))
            .header(AUTHORIZATION, format!("Bearer {poll_secret}"))
            .timeout(std::time::Duration::from_secs(90));
        self.send(request).await
    }

    /// POST /worker/v1/enroll.
    pub async fn enroll(&self, request: &EnrollRequest) -> Result<EnrollResponse, ApiError> {
        self.send(self.post(paths::ENROLL, request)).await
    }

    /// GET /worker/v1/info.
    pub async fn info(&self) -> Result<ServerInfo, ApiError> {
        let request = self
            .http
            .get(format!("{}{}", self.origin, paths::INFO))
            .timeout(std::time::Duration::from_secs(20));
        self.send(request).await
    }

    /// POST /worker/v1/challenge.
    pub async fn challenge(&self, worker_id: &str) -> Result<ChallengeResponse, ApiError> {
        let request = ChallengeRequest {
            worker_id: worker_id.to_owned(),
        };
        self.send(self.post(paths::CHALLENGE, &request)).await
    }

    /// POST /worker/v1/token.
    pub async fn token(&self, request: &TokenRequest) -> Result<TokenResponse, ApiError> {
        self.send(self.post(paths::TOKEN, request)).await
    }
}
